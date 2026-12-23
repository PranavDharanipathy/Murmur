"""Murmur with a second opinion: doubtful phrases are transcribed again by Parakeet.

Murmur answers first. If its confidence is below LIMIT, the whole phrase goes to Parakeet
on the same GPU and Parakeet's text is used, so those phrases pay for both models.
"""
import os
import struct
import subprocess
import time

import numpy as np

from murmur import Murmur
from murmur_stitch import MurmurStitch

HERE = os.path.dirname(os.path.abspath(__file__))
LAB = os.path.abspath(os.path.join(HERE, "..", "..", ".."))


class Parakeet:
    def __init__(self, model, threads=12):
        env = dict(os.environ)
        cuda = os.path.join(LAB, "venv-oa", "Lib", "site-packages", "torch", "lib")
        env["PATH"] = cuda + os.pathsep + env["PATH"]
        python = os.path.join(LAB, "venv-sherpa", "Scripts", "python.exe")
        worker = os.path.join(HERE, "parakeet_worker.py")
        self.p = subprocess.Popen(
            [python, worker, model, str(threads)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            env=env,
        )
        if self.p.stdout.read(5) != b"ready":
            raise RuntimeError("Parakeet did not start")

    def __call__(self, audio):
        x = np.ascontiguousarray(audio, np.float32)
        self.p.stdin.write(struct.pack("<i", len(x)) + x.tobytes())
        self.p.stdin.flush()
        size = struct.unpack("<i", self.p.stdout.read(4))[0]
        return self.p.stdout.read(size).decode()

    def close(self):
        self.p.stdin.close()
        self.p.wait(20)


class MurmurSecond:
    """`windows=True` uses the overlapping windows of murmur_stitch.py."""

    def __init__(self, model, second, limit, windows=False, **kw):
        self.windows = windows
        self.mm = MurmurStitch(model, window_s=4, step_s=2, **kw)
        self.second, self.limit = Parakeet(second), limit
        self.delay, self.asked = 0.0, 0

    def clip(self, audio, beam_size=1):
        mm = self.mm
        if self.windows:
            text, _ = mm.clip(audio, beam_size=beam_size)
            self.delay = mm.delay
        else:
            t = time.perf_counter()
            text, _ = Murmur.clip(mm, audio, beam_size=beam_size)
            self.delay = time.perf_counter() - t
        doubtful = mm.score < self.limit
        if doubtful:
            t = time.perf_counter()
            text = self.second(audio)
            self.delay += time.perf_counter() - t
            self.asked += 1
        return text, doubtful

    def close(self):
        self.second.close()
