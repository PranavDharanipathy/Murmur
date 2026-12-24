"""Early start, measured live: how soon after the last sound does text appear?

Recordings are played at normal speed through a live loop, so delays are measured. A phrase
is over after 300 ms of silence. With an early start, the text is written after one or two
quiet blocks of 32 ms and shown at once. If the person goes on talking it is dropped, and the phrase
continues. With a careful pass, full turbo with a 30 s window then rewrites the phrase on a
second thread, and its text replaces the first.

usage: early.py SET.pkl COUNT MODE BLOCKS OUT.jsonl [awake] [nolist]
MODE: murmur | murmur-careful | fw
BLOCKS: quiet blocks before an early start, 0 to wait out the full pause
awake: keep the graphics card awake during speech (see live.py)
Every engine gets the same expected-names list, or none with "nolist".
"""
import json
import os
import pickle
import queue
import sys
import threading
import time

import numpy as np

from live import (
    BLOCK,
    LONGEST_S,
    PAUSE_S,
    RATE,
    Awake,
    Phrase,
    SpeechDetector,
    poker,
    watch_card,
)

HERE = os.path.dirname(os.path.abspath(__file__))
MODELS = os.path.abspath(os.path.join(HERE, "..", "..", "..", "models"))


class FullTurbo:
    """faster-whisper with stock turbo, one phrase at a time."""

    def __init__(self, names):
        from faster_whisper import WhisperModel

        self.m = WhisperModel(
            os.path.join(MODELS, "fw-turbo"),
            device="cuda",
            compute_type="float16",
            cpu_threads=8,
        )
        self.names = ", ".join(names)

    def __call__(self, audio):
        segments, _ = self.m.transcribe(
            audio,
            language="en",
            beam_size=1,
            hotwords=self.names or None,
            without_timestamps=True,
            condition_on_previous_text=False,
        )
        return " ".join(s.text.strip() for s in segments)


class Careful(threading.Thread):
    """Runs full turbo on the newest phrase; older unfinished requests are skipped."""

    def __init__(self, engine):
        super().__init__(daemon=True)
        self.engine, self.jobs, self.busy = engine, queue.Queue(), False
        self.start()

    def run(self):
        while (job := self.jobs.get()) is not None:
            if job["dropped"]:
                continue
            self.busy = True
            job["settled"] = self.engine(job["audio"])
            job["settled_at"] = time.perf_counter()
            self.busy = False
            job["ready"].set()


def quiet_after(speech, quiet):
    """Quiet blocks in a row. 0.35 to 0.5 continues a pause but does not start one."""
    if speech >= 0.5:
        return 0
    return quiet + 1 if speech < 0.35 or quiet else 0


class Loop:
    def __init__(self, names, said, mode, blocks, awake):
        from murmur_recheck import MurmurRecheck
        from sound_names import SoundNames

        self.early = blocks
        self.is_fw = mode.startswith("fw")
        self.full = FullTurbo(names) if self.is_fw or "careful" in mode else None
        self.careful = None
        warm = np.random.default_rng(0).standard_normal(3 * RATE).astype(np.float32)
        if not self.is_fw:
            self.engine = MurmurRecheck(
                os.path.join(MODELS, "acft-turbo"),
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
            self.fix = SoundNames(names, said=said)
            self.engine.clip(warm * 0.01)
        if self.full:
            self.full(warm * 0.01)
        if mode == "murmur-careful":
            self.careful = Careful(self.full)
        model = self.full.m.model if self.is_fw else self.engine.w.model
        self.awake = Awake(poker(model, model.n_mels)) if awake else None
        self.pokes = 0
        self.detect, self.blocks = SpeechDetector(), queue.Queue()
        self.done, self.dropped = [], 0

    def write(self, phrase, audio):
        if self.is_fw:
            return self.full(audio)
        before = phrase.words, phrase.done_s
        text = self.fix(phrase.listen(audio, last=True))
        phrase.words, phrase.done_s = before  # the phrase may still go on
        return text

    def first_text(self, phrase, spoken, last_sound):
        audio = np.concatenate(spoken)
        waiting = self.careful is not None and self.careful.busy
        second = 0.0 if self.is_fw else self.engine.second_s
        parts = {} if self.is_fw else dict(self.engine.parts)
        began = time.perf_counter()
        text = self.write(phrase, audio)
        if self.awake:
            self.awake.worked(time.perf_counter())
        job = dict(
            first=text,
            first_ms=1e3 * (time.perf_counter() - last_sound),
            noticed_ms=1e3 * (self.heard_at - last_sound),
            stuck_ms=1e3 * (began - self.heard_at),
            writing_ms=1e3 * (time.perf_counter() - began),
            second_pass_ms=0.0 if self.is_fw else 1e3 * (self.engine.second_s - second),
            parts={}
            if self.is_fw
            else {k: round(v - parts[k], 1) for k, v in self.engine.parts.items()},
            careful_was_busy=waiting,
            last_sound=last_sound,
            dropped=False,
            seconds=len(audio) / RATE,
        )
        if self.careful:
            job.update(audio=audio, ready=threading.Event())
            self.careful.jobs.put(job)
        return job

    def run(self, running):
        lead, spoken, quiet, phrase, draft = [], [], 0, None, None
        last_sound = 0.0
        while running():
            try:
                block, heard_at = self.blocks.get(timeout=0.1)
            except queue.Empty:
                continue
            speech, self.heard_at = self.detect(block), heard_at
            if self.awake:
                self.pokes += self.awake.heard(speech >= 0.5, time.perf_counter())
            if phrase is None:
                lead = (lead + [block])[-7:]
                if speech >= 0.5:
                    engine = None if self.is_fw else self.engine
                    spoken, quiet, phrase = list(lead), 0, Phrase(engine)
                    last_sound = heard_at
                continue
            spoken.append(block)
            quiet = quiet_after(speech, quiet)
            if quiet == 0:
                last_sound = heard_at
                if draft:  # they went on talking
                    draft["dropped"] = True
                    self.dropped += 1
                    draft = None
            over = quiet * BLOCK / RATE >= PAUSE_S
            too_long = len(spoken) * BLOCK / RATE >= LONGEST_S
            if self.early and quiet >= self.early and draft is None:
                draft = self.first_text(phrase, spoken, last_sound)
            if over or too_long:
                if draft is None:
                    draft = self.first_text(phrase, spoken, last_sound)
                draft["committed_at"] = time.perf_counter()
                self.done.append(draft)
                lead, spoken, quiet, phrase, draft = [], [], 0, None, None
            elif quiet == 0 and not self.is_fw and self.blocks.qsize() < 3:
                before = phrase.done_s
                phrase.listen(np.concatenate(spoken))
                if self.awake and phrase.done_s != before:
                    self.awake.worked(time.perf_counter())


def main():
    from names import expected_names, pronunciations

    path, count, mode, blocks, out = sys.argv[1:6]
    awake = "awake" in sys.argv[6:]
    dataset = os.path.basename(path)[:-4]
    with open(path, "rb") as f:
        items = pickle.load(f)[: int(count)]
    listed = "nolist" not in sys.argv[6:]
    names = expected_names(dataset) if listed else []
    said = pronunciations(dataset) if listed else {}
    loop = Loop(names, said, mode, int(blocks), awake)
    card, stop = [], threading.Event()
    watcher = threading.Thread(target=watch_card, args=(stop, card))
    watcher.start()
    on, hyps, firsts, jobs = [True], [], [], []
    worker = threading.Thread(target=loop.run, args=(lambda: on[0],))
    worker.start()
    for item in items:
        loop.done = []
        x = np.concatenate([item["audio"], np.zeros(RATE, np.float32)])
        start = time.perf_counter()
        for i in range(len(x) // BLOCK):
            due = start + (i + 1) * BLOCK / RATE
            time.sleep(max(0, due - time.perf_counter()))
            loop.blocks.put((x[i * BLOCK : (i + 1) * BLOCK], time.perf_counter()))
        time.sleep(1.5)
        for job in loop.done:
            if loop.careful:
                job["ready"].wait(5)
                seen = max(job["settled_at"], job["committed_at"])
            else:
                job["settled"], seen = job["first"], job["committed_at"]
            job["settled_ms"] = 1e3 * (seen - job["last_sound"])
        jobs += loop.done
        hyps.append(" ".join(j["settled"] for j in loop.done))
        firsts.append(" ".join(j["first"] for j in loop.done))
    on[0] = False
    worker.join()
    stop.set()
    watcher.join()

    def stats(key, pick=lambda j: True):
        """Typical, slowest 5% and the single slowest."""
        v = [j[key] for j in jobs if pick(j)]
        return (
            [round(float(np.percentile(v, p)), 1) for p in (50, 95, 100)] if v else None
        )

    at = np.array([c[0] for c in card])

    def detail(j):
        """One phrase: every part of its delay, and the card's clock as writing began."""
        began = j["last_sound"] + (j["noticed_ms"] + j["stuck_ms"]) / 1e3
        now = card[max(0, int(np.searchsorted(at, began)) - 1)]
        keys = "seconds first_ms noticed_ms stuck_ms writing_ms second_pass_ms".split()
        row = {k: round(j[k], 1) for k in keys}
        return dict(row, **j["parts"], clock_mhz=now[1], state=now[2])

    row = dict(
        mode=mode,
        blocks=int(blocks),
        awake=awake,
        names_list=listed,
        cpu_mean=round(float(np.mean([c[4] for c in card]))),
        pokes=loop.pokes,
        power_mean_w=round(float(np.mean([c[3] for c in card])), 1),
        set=dataset,
        phrases=len(jobs),
        early_starts_dropped=loop.dropped,
        first_ms=stats("first_ms"),
        settled_ms=stats("settled_ms"),
        noticed_ms=stats("noticed_ms"),
        stuck_ms=stats("stuck_ms"),
        writing_ms=stats("writing_ms"),
        second_pass_ms=stats("second_pass_ms", lambda j: j["second_pass_ms"] > 0),
        second_passes=sum(j["second_pass_ms"] > 0 for j in jobs),
        first_ms_while_careful_ran=stats("first_ms", lambda j: j["careful_was_busy"]),
        phrases_while_careful_ran=sum(j["careful_was_busy"] for j in jobs),
        detail=[detail(j) for j in jobs],
        refs=[i["ref"] for i in items],
        first_texts=firsts,
        hyps=hyps,
    )
    with open(out, "a", encoding="utf-8") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")
    print(
        {
            k: v
            for k, v in row.items()
            if k not in ("refs", "hyps", "first_texts", "detail")
        }
    )


if __name__ == "__main__":
    main()
