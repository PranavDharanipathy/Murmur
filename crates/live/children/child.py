"""The engines that Murmur is compared with, for `live replay --child` (see src/child.rs).

usage: child.py fw MODEL_DIR        faster-whisper; replay with --rule pause
       child.py murmur MODEL.pt     the old Python Murmur; replay with --rule python
       child.py echo                no engine, for tests

"murmur" needs the PyTorch environment, "fw" the one with faster-whisper.
"""
import ctypes
import io
import os
import struct
import subprocess
import sys
import tarfile
import tempfile

import numpy as np

RATE = 16000
LENGTHS = (1, 2, 3, 4, 5, 6, 7, 10, 15)  # seconds, to warm up with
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
    """One phrase at a time, with the settings of all earlier comparisons (early.py)."""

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


def old_murmur():
    """The folder of the Python Murmur; it was deleted, so it comes from git history."""

    def git(*args):
        run = subprocess.run(["git", *args], cwd=REPOSITORY, capture_output=True)
        if run.returncode:
            raise OSError(run.stderr.decode())
        return run.stdout

    marker = "lab/murmur/draft.py"
    commit = "HEAD"
    if not git("ls-tree", "HEAD", marker):
        commit = git("rev-list", "-1", "HEAD", "--", marker).decode().strip() + "^"
    folder = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
    with tarfile.open(
        fileobj=io.BytesIO(git("archive", commit, "lab/murmur"))
    ) as files:
        files.extractall(folder.name, filter="data")
    return folder


class Murmur:
    """The checked draft of murmur_live.py."""

    def __init__(self, model):
        self.folder = old_murmur()
        sys.path.insert(0, os.path.join(self.folder.name, "lab", "murmur"))
        import torch

        from draft import Draft
        from murmur_checked import Checked

        self.make = Draft
        self.engine = Checked(
            model, device="cuda", dtype=torch.float16, margin_s=1.0, fill=False
        )
        warm = np.random.default_rng(0).standard_normal(max(LENGTHS) * RATE) * 0.01
        for s in LENGTHS:
            sound = warm[: s * RATE].astype(np.float32)
            self.engine.write(*self.engine.hear(sound), 40)
        self.begin()

    def begin(self):
        self.draft = self.make(self.engine)

    def ahead(self, sound):
        return self.draft.run(sound)[0]

    def first(self, sound):
        return self.draft.run(sound, may_move=False)[0]

    def settle(self, sound):
        return self.draft.whole(sound)


def main():
    out = os.fdopen(os.dup(sys.stdout.fileno()), "wb")  # libraries may print to stdout
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    if os.name == "nt" and os.environ.get("MURMUR_RAISE") == "1":
        above_normal()
    kinds = dict(fw=FasterWhisper, murmur=Murmur, echo=Echo)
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
                text = ""  # neither of them was kept awake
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
