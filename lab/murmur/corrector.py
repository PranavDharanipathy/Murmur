"""Murmur writes the first text, Cohere Nano the settled text. Needs no speech packages.

After EARLY quiet blocks of 32 ms the whole phrase goes to Nano, which runs in its own
process. Its text is used once the pause is certain (300 ms). If the person talks on before
that, the work is thrown away. Drafts never wait for Nano; the two only share the graphics
card. If Nano returns
nothing or repeats itself, Murmur's own whole-phrase text settles the phrase instead.
"""
import os
import queue
import struct
import subprocess
import sys
import threading
import time

import numpy as np

from draft import RATE, stuck
from murmur_live import LivePath

HERE = os.path.dirname(os.path.abspath(__file__))


class NanoProcess:
    def __init__(self, model):
        worker = os.path.join(HERE, "nano_worker.py")
        self.p = subprocess.Popen(
            [sys.executable, worker, model],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
        if self.p.stdout.read(5) != b"ready":
            raise RuntimeError("Nano did not start; the graphics card may be full")

    def __call__(self, sound):
        """Returns (text, milliseconds of work)."""
        x = np.ascontiguousarray(sound, np.float32)
        self.p.stdin.write(struct.pack("<i", len(x)) + x.tobytes())
        self.p.stdin.flush()
        size, spent = struct.unpack("<if", self.p.stdout.read(8))
        return self.p.stdout.read(size).decode(), spent

    def close(self):
        self.p.stdin.close()
        self.p.wait(30)


class CorrectedPath(LivePath):
    """Every phrase is kept in `done`, with what was shown for it and when.

    A phrase has events, a list of (kind, text, ms since the last sound, info), and the
    sound that was settled, so other models can be scored on the same cuts later.
    """

    def __init__(self, engine, nano, early=0, **kw):
        self.nano, self.done, self.waiting = nano, [], queue.Queue()
        self.early, self.asked, self.wasted = early, 0, 0  # early 0: wait for the pause
        self.which = threading.local()  # the phrase the current thread is showing
        super().__init__(engine, self._event, **kw)
        self.second = threading.Thread(target=self._settle, daemon=True)
        self.second.start()

    def _event(self, kind, text, ms, info):
        self.which.phrase["events"].append((kind, text, ms, info))

    def _first(self, p, last, text, asked, spent, late=False):
        p.setdefault("events", [])
        self.which.phrase = p
        super()._first(p, last, text, asked, spent, late)

    def feed(self, block, speech, at):
        super().feed(block, speech, at)
        p = self.phrase
        if p is None:
            return
        job = p.get("job")
        if p["quiet"] == 0 and job:  # they talked on
            job["dropped"] = True
            job["decided"].set()
            p["job"], self.wasted = None, self.wasted + 1
        elif self.early and p["quiet"] == self.early and not job:
            self._ask(p, len(p["sound"]))

    def _ask(self, p, keep):
        p["job"] = dict(
            phrase=p,
            last=p["last"],
            sound=np.concatenate(p["sound"][:keep]),
            decided=threading.Event(),
            dropped=False,
        )
        self.asked += 1
        self.waiting.put(p["job"])

    def _end(self, p, at):
        p.setdefault("events", [])
        if not p.get("job"):
            self._ask(p, len(p["sound"]) - max(0, p["quiet"] - 6))
        p["cut_sound"] = p["job"]["sound"]
        self.done.append(p)
        p["job"]["decided"].set()
        self.phrase, self.lead = None, []

    def _settle(self):
        while (job := self.waiting.get()) is not None:
            if job["dropped"]:
                continue
            p, last = job["phrase"], job["last"]
            began = time.perf_counter()
            text, spent = self.nano(job["sound"])
            job["decided"].wait()  # is the phrase really over?
            if job["dropped"]:
                continue
            p["nano"], source = text, "nano"
            if not text.strip() or stuck(text.split()):
                text, source = p["draft"].whole(job["sound"]), "murmur"
            now = time.perf_counter()
            info = dict(
                source=source,
                waited_ms=1e3 * (began - last),
                nano_ms=spent,
                seconds=len(job["sound"]) / RATE,
            )
            p["settled"] = ("settled", text, 1e3 * (now - last), info)

    def close(self):
        self.waiting.put(None)
        self.second.join()
        super().close()
