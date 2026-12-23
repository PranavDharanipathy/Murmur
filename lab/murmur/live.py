"""Murmur live: speak, and see the text a moment after you stop. Runs only on this PC.

The microphone is opened only while the window shows "Listening", after you press Start.
Audio stays in memory until its phrase is written, then it is dropped. No audio or text is
saved, and nothing is sent anywhere.

usage (from the repo root):
  ../venv-fw/Scripts/python lab/murmur/live.py                      the app
  ../venv-fw/Scripts/python lab/murmur/live.py --replay SET.pkl N   measure on N recordings
                                                    played at normal speed, no microphone

Names go in the box on the left, one per line. Add how a name is said after "=", for
example:  Caoimhe = kweeva
"""
import json
import os
import pickle
import queue
import sys
import threading
import time

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
LAB = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
NVIDIA = os.path.join(LAB, "venv-fw", "Lib", "site-packages", "nvidia")
for part in ("cublas", "cudnn"):
    os.environ["PATH"] = (
        os.path.join(NVIDIA, part, "bin") + os.pathsep + os.environ["PATH"]
    )
MODEL = os.path.join(LAB, "models", "acft-turbo")
RATE, BLOCK = 16000, 512  # the speech detector works on 32 ms blocks
PAUSE_S = 0.3  # silence that ends a phrase, as in the benchmarks
LONGEST_S = 15.0


class SpeechDetector:
    """Silero VAD, one block at a time."""

    def __init__(self):
        from faster_whisper.vad import get_vad_model

        self.session = get_vad_model().session
        self.reset()

    def reset(self):
        self.h = np.zeros((1, 1, 128), np.float32)
        self.c = np.zeros((1, 1, 128), np.float32)
        self.before = np.zeros(64, np.float32)

    def __call__(self, block):
        x = np.concatenate([self.before, block])[None]
        self.before = block[-64:]
        out, self.h, self.c = self.session.run(
            None, {"input": x, "h": self.h, "c": self.c}
        )
        return float(np.ravel(out)[-1])


class Phrase:
    """One phrase, transcribed in overlapping windows while it is still being said."""

    def __init__(self, engine):
        self.engine, self.words, self.done_s = engine, None, 0.0

    def listen(self, audio, last=False):
        """Work on the audio so far. Returns the text when `last` is set."""
        from murmur import Murmur
        from murmur_stitch import join

        mm, seconds = self.engine, len(audio) / RATE
        due = self.done_s + mm.step_s if self.done_s else mm.window_s
        if not last and seconds < due:
            return None
        start = mm._start(audio, len(audio))
        text = Murmur.clip(mm, audio[start:])[0].split()
        if self.words is None:
            self.words = (
                text if start == 0 else Murmur.clip(mm, audio[: 30 * RATE])[0].split()
            )
        else:
            joined = join(self.words, text)
            if joined is None:
                joined = Murmur.clip(mm, audio)[0].split()
            self.words = joined
        self.done_s = seconds
        return " ".join(self.words) if last else None


class Live:
    """Takes blocks of sound, calls `show(text, wait_ms, work_ms, seconds)` per phrase."""

    def __init__(self, names, said, show):
        from murmur_recheck import MurmurRecheck
        from sound_names import SoundNames

        self.show = show
        self.engine = MurmurRecheck(
            MODEL,
            device="cuda",
            compute_type="float16",
            margin_s=1.0,
            fill=False,
            window_s=5.0,
            step_s=1.5,
            listed=names,
            said=said,
            cpu_threads=8,
        )
        self.fix = SoundNames(names, said=said) if names else (lambda text: text)
        self.engine.clip(np.zeros(RATE * 2, np.float32))
        self.detect = SpeechDetector()
        self.blocks = queue.Queue()

    def run(self, running):
        lead = []  # a little sound from before speech was noticed
        spoken, quiet, phrase = [], 0, None
        while running():
            try:
                block, heard_at = self.blocks.get(timeout=0.1)
            except queue.Empty:
                continue
            speech = self.detect(block)
            if phrase is None:
                lead = (lead + [block])[-7:]
                if speech > 0.5:
                    spoken, quiet, phrase = list(lead), 0, Phrase(self.engine)
                continue
            spoken.append(block)
            quiet = quiet + 1 if speech < 0.35 else 0
            ended = quiet * BLOCK / RATE >= PAUSE_S
            seconds = len(spoken) * BLOCK / RATE
            if not ended and seconds < LONGEST_S:
                if self.blocks.qsize() < 3:  # never fall behind the speaker
                    phrase.listen(np.concatenate(spoken))
                continue
            keep = len(spoken) - max(0, quiet - 6) if ended else len(spoken)
            text = self.fix(phrase.listen(np.concatenate(spoken[:keep]), last=True))
            now = time.perf_counter()
            stopped = heard_at - (quiet * BLOCK / RATE if ended else 0)
            if text:
                wait, work = 1e3 * (now - stopped), 1e3 * (now - heard_at)
                self.show(text, wait, work, seconds)
            spoken, quiet, phrase, lead = [], 0, None, []


def read_names(text):
    names, said = [], {}
    for line in text.splitlines():
        name, _, way = line.partition("=")
        if name.strip():
            names.append(name.strip())
            if way.strip():
                said[name.strip()] = [w.strip() for w in way.split(",") if w.strip()]
    return names, said


def replay(path, count):
    """Play recordings at normal speed through the live code and report the real delay."""
    sys.path.insert(0, HERE)
    with open(path, "rb") as f:
        items = pickle.load(f)[:count]
    rows, texts = [], []

    def show(text, wait, work, seconds):
        texts.append(text)
        rows.append((wait, work, seconds))
        print(f"{seconds:5.1f} s  work {work:5.0f} ms  {text[:90]}", flush=True)

    live, on, hyps = Live([], {}, show), [True], []
    worker = threading.Thread(target=live.run, args=(lambda: on[0],))
    worker.start()
    for item in items:
        texts.clear()
        x = np.concatenate([item["audio"], np.zeros(RATE, np.float32)])
        start = time.perf_counter()
        for i in range(len(x) // BLOCK):
            due = start + (i + 1) * BLOCK / RATE
            time.sleep(max(0, due - time.perf_counter()))
            live.blocks.put((x[i * BLOCK : (i + 1) * BLOCK], time.perf_counter()))
        time.sleep(0.8)
        hyps.append(" ".join(texts))
    on[0] = False
    worker.join()
    work = [r[1] for r in rows]
    result = dict(
        phrases=len(rows),
        work_median_ms=round(float(np.median(work)), 1),
        work_p95_ms=round(float(np.percentile(work, 95)), 1),
        wait_median_ms=round(float(np.median([r[0] for r in rows])), 1),
        refs=[i["ref"] for i in items],
        hyps=hyps,
    )
    print("JSON" + json.dumps(result))


def app():
    import tkinter as tk

    from tkinter import scrolledtext

    import sounddevice

    sys.path.insert(0, HERE)
    root = tk.Tk()
    root.title("Murmur live")
    root.geometry("900x520")
    top = tk.Frame(root)
    top.pack(fill="x", padx=10, pady=8)
    status = tk.StringVar(value="Microphone off")
    button = tk.Button(top, text="Start", width=10, font=("Segoe UI", 11))
    button.pack(side="left")
    tk.Label(top, textvariable=status, font=("Segoe UI", 11)).pack(side="left", padx=12)
    left = tk.Frame(root)
    left.pack(side="left", fill="y", padx=(10, 5), pady=(0, 10))
    tk.Label(left, text="Expected names, one per line\nCaoimhe = kweeva").pack()
    names_box = tk.Text(left, width=28, font=("Segoe UI", 10))
    names_box.pack(fill="y", expand=True)
    out = scrolledtext.ScrolledText(root, wrap="word", font=("Segoe UI", 12))
    out.pack(side="right", fill="both", expand=True, padx=(5, 10), pady=(0, 10))
    out.tag_config("small", foreground="gray", font=("Segoe UI", 9))
    state, messages = dict(on=False, stream=None, worker=None), queue.Queue()

    def show(text, wait, work, seconds):
        messages.put(("text", text, wait, work))

    def work(names, said):
        try:
            live = Live(names, said, show)

            def hear(data, frames, when, flags):
                live.blocks.put((data[:, 0].copy(), time.perf_counter()))

            if not state["on"]:
                return
            with sounddevice.InputStream(
                samplerate=RATE,
                channels=1,
                blocksize=BLOCK,
                dtype="float32",
                callback=hear,
            ):
                messages.put(("status", "Listening. Audio is not saved."))
                live.run(lambda: state["on"])
        except Exception as error:
            messages.put(("status", f"Stopped: {error}"))
        finally:
            state["on"] = False
            messages.put(("off",))

    def toggle():
        if state["on"]:
            state["on"] = False
            status.set("Stopping")
            return
        state["on"] = True
        button.config(text="Stop")
        status.set("Loading the model, microphone still off")
        names, said = read_names(names_box.get("1.0", "end"))
        threading.Thread(target=work, args=(names, said), daemon=True).start()

    def poll():
        while not messages.empty():
            m = messages.get()
            if m[0] == "status":
                status.set(m[1])
            elif m[0] == "off":
                button.config(text="Start")
                if not status.get().startswith("Stopped"):
                    status.set("Microphone off")
            else:
                out.insert("end", m[1] + "\n")
                note = (
                    f"{m[2]:.0f} ms after you stopped, {m[3]:.0f} ms of it Murmur\n\n"
                )
                out.insert("end", note, "small")
                out.see("end")
        root.after(30, poll)

    def close():
        state["on"] = False
        root.after(200, root.destroy)

    button.config(command=toggle)
    root.protocol("WM_DELETE_WINDOW", close)
    poll()
    root.mainloop()


if __name__ == "__main__":
    if len(sys.argv) > 2 and sys.argv[1] == "--replay":
        replay(sys.argv[2], int(sys.argv[3]) if len(sys.argv) > 3 else 3)
    else:
        app()
