"""faster-whisper, as the benchmark compares it with Murmur.

Started by the benchmark (crates/bench), which speaks to all engines in the same way: one line
of JSON per message on stdin, followed by the samples of a phrase as raw floats, and one line of
JSON per answer on stdout. The messages are described in crates/bench/src/engines.rs.
"""
import ctypes
import json
import os
import sys
import time

import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
# The faster-whisper that is measured is the one in this repository, whatever is installed.
LEGACY = os.path.join(ROOT, "legacy", "faster-whisper")


class FasterWhisper:
    def __init__(self, o):
        nvidia = os.path.join(sys.prefix, "Lib", "site-packages", "nvidia")
        for part in ("cublas", "cudnn"):
            folder = os.path.join(nvidia, part, "bin")
            os.environ["PATH"] = folder + os.pathsep + os.environ["PATH"]
        sys.path.insert(0, LEGACY)
        from faster_whisper import WhisperModel

        self.m = WhisperModel(
            o["model"],
            device=o["device"],
            compute_type=o["precision"],
            cpu_threads=12,
        )
        self.beam, self.lists, self.retries = o["beam"], {}, 0
        once = self.m.generate_with_fallback

        def counted(*args, **kwargs):
            result = once(*args, **kwargs)
            self.retries += round(result[2] / 0.2)  # it goes up by 0.2 per retry
            return result

        self.m.generate_with_fallback = counted

    def names(self, slot, names):
        self.lists[slot] = ", ".join(names) or None
        if not names:
            return {}
        # faster-whisper cuts a list that is too long without a word
        coder, most = self.m.hf_tokenizer, self.m.max_length // 2
        tokens = coder.encode(" " + ", ".join(names), add_special_tokens=False).ids
        kept = tokens if len(tokens) < most else tokens[: most - 1]
        left = coder.decode(kept).strip().split(", ")
        whole = sum(a == b for a, b in zip(left, names))
        return dict(tokens=len(tokens), tokens_kept=len(kept), names_kept=whole)

    def clip(self, slot, sound):
        segments, _ = self.m.transcribe(
            sound,
            language="en",
            beam_size=self.beam,
            hotwords=self.lists[slot],
            condition_on_previous_text=False,
            without_timestamps=True,
        )
        return " ".join(s.text for s in segments)


def answer(engine, message, sound):
    if message["cmd"] == "names":
        return engine.names(message["slot"], message["names"])
    engine.retries = 0
    began = time.perf_counter()
    text = engine.clip(message["slot"], sound)
    ms = 1e3 * (time.perf_counter() - began)
    return dict(text=text, ms=ms, retries=engine.retries)


def raised():
    """Murmur raises its thread for each phrase, to the same standing among all threads that a
    program above normal has. faster-whisper gets that for all its threads, all the time.
    """
    if os.name == "nt":
        kernel = ctypes.windll.kernel32
        kernel.GetCurrentProcess.restype = ctypes.c_void_p
        if not kernel.SetPriorityClass(
            ctypes.c_void_p(kernel.GetCurrentProcess()), 0x8000
        ):
            raise OSError(
                "this engine could not be raised, so the comparison is not fair"
            )
        # Murmur's thread also asks Windows not to save power with it
        fast = (ctypes.c_uint32 * 3)(
            1, 1, 0
        )  # version, what is decided here, what is saved
        if not kernel.SetProcessInformation(
            ctypes.c_void_p(kernel.GetCurrentProcess()), 4, fast, ctypes.sizeof(fast)
        ):
            raise OSError("this engine saves power, so the comparison is not fair")


def main():
    raised()
    out = os.fdopen(os.dup(sys.stdout.fileno()), "wb")  # libraries may print to stdout
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    engine = None
    while line := sys.stdin.buffer.readline():
        message = json.loads(line)
        sound = sys.stdin.buffer.read(4 * message.get("samples", 0))
        sound = np.frombuffer(sound, np.float32).copy()
        try:
            if message["cmd"] == "open":
                began = time.perf_counter()
                engine = FasterWhisper(message)
                result = dict(load_s=time.perf_counter() - began)
            else:
                result = answer(engine, message, sound)
        except Exception as error:
            result = dict(error=f"{type(error).__name__}: {error}")
        out.write(json.dumps(result).encode() + b"\n")
        out.flush()


if __name__ == "__main__":
    main()
