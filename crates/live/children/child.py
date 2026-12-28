"""faster-whisper in a program of its own, for `live replay --child` (see src/child.rs).

usage: child.py fw MODEL_DIR     faster-whisper; replay with --rule pause
       child.py echo             no engine, to try the connection

It needs a Python with faster-whisper's packages.
"""
import ctypes
import os
import struct
import sys

import numpy as np

RATE = 16000
REPOSITORY = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..")
LEGACY = os.path.join(REPOSITORY, "legacy", "faster-whisper")


def above_normal():
    """What `live` asks of Windows for itself, no slower cores, and a priority that is not below
    that of its engine, whose thread is raised once more for each phrase."""
    kernel = ctypes.windll.kernel32
    kernel.GetCurrentProcess.restype = ctypes.c_void_p
    me = ctypes.c_void_p(kernel.GetCurrentProcess())
    never = (ctypes.c_uint32 * 3)(1, 1 | 4, 0)
    kernel.SetProcessInformation(me, 4, never, ctypes.sizeof(never))
    if not kernel.SetPriorityClass(me, 0x80):
        print("the other engine could not be raised", file=sys.stderr)


class Echo:
    def begin(self):
        pass

    def write(self, sound):
        if not len(sound):
            raise ValueError("nothing to hear")
        return f"heard {len(sound)}"

    ahead = first = settle = write


class FasterWhisper:
    """One phrase at a time, with the settings of the benchmark (lab/baseline.py)."""

    def __init__(self, model):
        nvidia = os.path.join(sys.prefix, "Lib", "site-packages", "nvidia")
        for part in ("cublas", "cudnn"):
            folder = os.path.join(nvidia, part, "bin")
            os.environ["PATH"] = folder + os.pathsep + os.environ["PATH"]
        sys.path.insert(0, LEGACY)
        from faster_whisper import WhisperModel

        self.model = WhisperModel(
            model, device="cuda", compute_type="float16", cpu_threads=8
        )
        warm = np.random.default_rng(0).standard_normal(3 * RATE) * 0.01
        self.settle(warm.astype(np.float32))

    def begin(self):
        pass

    def settle(self, sound):
        segments, _ = self.model.transcribe(
            sound,
            language="en",
            beam_size=1,
            without_timestamps=True,
            condition_on_previous_text=False,
        )
        return " ".join(s.text.strip() for s in segments)

    ahead = first = settle


def main():
    out = os.fdopen(os.dup(sys.stdout.fileno()), "wb")  # libraries may print to stdout
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    if os.name == "nt" and os.environ.get("MURMUR_RAISE") == "1":
        above_normal()
    kinds = dict(fw=FasterWhisper, echo=Echo)
    engine = kinds[sys.argv[1]](*sys.argv[2:])
    out.write(b"ready")
    out.flush()
    read = sys.stdin.buffer.read
    while len(head := read(5)) == 5:
        what, count = struct.unpack("<cI", head)
        sound = np.frombuffer(read(4 * count), np.float32).copy()
        if what == b"b":
            engine.begin()
            continue
        try:
            failed = 0
            if what == b"w":
                text = ""  # faster-whisper is not kept awake
            else:
                names = {b"a": "ahead", b"f": "first", b"s": "settle"}
                text = getattr(engine, names[what])(sound)
        except Exception as error:
            failed, text = 1, f"{type(error).__name__}: {error}"
        data = text.encode()
        out.write(struct.pack("<BI", failed, len(data)) + data)
        out.flush()


if __name__ == "__main__":
    main()
