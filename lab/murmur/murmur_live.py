"""Murmur's rebuilt live path in real time: murmur_checked.Draft run by one worker thread.

Design by another Claude session; reviewed and fitted to this repo, with timings added.

While someone talks, a pass runs about every EVERY_S on at most 7 s of sound, using at most
SHARE of the time. A pass also starts as the voice fades. DEADLINE_MS after the last sound
the newest draft is shown, finished or not. When the pause is certain (300 ms), a settled
pass corrects the text.

show(kind, text, ms, info): kind is "first" (written after the pause began), "late" (shown by
the deadline, perhaps unfinished), "fixed" (a newer pass changed the late text) or
"settled" (the whole phrase written in one go); ms counts from the last sound.
"""
import os
import queue
import threading
import time

import numpy as np

from draft import RATE, Draft

BLOCK = 512


def above_normal():
    """One step above other programs, for this process only. False if the system says no."""
    if os.name != "nt":
        return False
    import ctypes

    k = ctypes.windll.kernel32
    k.GetCurrentProcess.restype = ctypes.c_void_p
    return bool(k.SetPriorityClass(ctypes.c_void_p(k.GetCurrentProcess()), 0x8000))


class LivePath:
    def __init__(
        self,
        engine,
        show,
        every_s=0.2,
        first_s=0.35,
        fade=0.7,
        accept=2,
        share=0.25,
        window_s=7.0,
        back_s=4.0,
        deadline_ms=95.0,
        longest_s=15.0,
    ):
        self.engine, self.show = engine, show
        self.every, self.first, self.fade, self.accept = every_s, first_s, fade, accept
        self.share, self.sizes = share, (window_s, back_s)
        self.deadline, self.longest = deadline_ms, longest_s
        self.jobs, self.lock = queue.Queue(), threading.Lock()
        self.lead, self.phrase, self.busy = [], None, False
        self.passes, self.work_s, self.resumed = 0, 0.0, 0
        self.worker = threading.Thread(target=self._work, daemon=True)
        self.worker.start()

    # the sound thread

    def feed(self, block, speech, at):
        p = self.phrase
        if p is None:
            self.lead = (self.lead + [block])[-7:]
            if speech >= 0.5:
                began = at - len(self.lead) * BLOCK / RATE
                self.phrase = dict(
                    sound=list(self.lead),
                    quiet=0,
                    high=True,
                    last=at,
                    due=began + self.first,
                    draft=Draft(self.engine, *self.sizes),
                    faded=-99,
                    shown=False,
                    cut=False,
                    late=None,
                    text="",
                )
            return
        p["sound"].append(block)
        n, was = len(p["sound"]), p["quiet"]
        p["quiet"] = was + 1 if speech < 0.35 or (was and speech < 0.5) else 0
        faded, p["high"] = p["high"] and speech < self.fade, speech >= self.fade
        if not p["quiet"]:
            if was and p["shown"]:
                self.resumed += 1  # text was shown, but the person talked on
            p["last"], p["shown"], p["cut"], p["late"] = at, False, False, None
            if n * BLOCK / RATE >= self.longest:
                self._end(p, at)
            elif not self.busy and (at >= p["due"] or faded):
                if faded:
                    p["faded"] = n
                self._pass(p, n, "draft", at)
        elif p["quiet"] == 1:
            p["cut"] = True
            wait = p["last"] + self.deadline / 1e3 - time.perf_counter()
            threading.Timer(max(0, wait), self._late, [p, p["last"]]).start()
            if (
                n - p["faded"] <= self.accept
            ):  # a pass that heard the fade heard the end
                self.jobs.put(("accept", p, n, p["last"], at))
            else:
                self._pass(p, n, "last", at)
        elif p["quiet"] * BLOCK / RATE >= 0.3:
            self._end(p, at)

    def _pass(self, p, n, kind, at):
        self.busy = True
        self.jobs.put((kind, p, n, p["last"], at))

    def _end(self, p, at):
        keep = len(p["sound"]) - max(0, p["quiet"] - 6)
        self.jobs.put(("settle", p, keep, p["last"], at))
        self.phrase, self.lead = None, []

    # the worker

    def _work(self):
        while True:
            kind, p, n, last, asked = self.jobs.get()
            if kind == "stop":
                return
            if kind == "accept":
                self._first(p, last, p["text"], asked, 0.0)
                continue
            sound = np.concatenate(p["sound"][:n])
            t0 = time.perf_counter()
            draft = p["draft"]
            if kind == "settle":
                text = draft.whole(sound)
                spent = time.perf_counter() - t0
                self.work_s += spent
                info = dict(seconds=len(sound) / RATE, work_ms=1e3 * spent)
                self.show("settled", text, 1e3 * (time.perf_counter() - last), info)
                continue
            before, gone = draft.state(), [False]

            def stop():  # give way to the last pass, unless this one heard the end
                gone[0] = kind == "draft" and p["cut"] and n != p["faded"]
                return gone[0]

            text = draft.run(sound, may_move=kind == "draft", stop=stop)[0]
            spent = time.perf_counter() - t0
            self.passes, self.work_s = self.passes + 1, self.work_s + spent
            if gone[0]:
                vars(draft).update(before)
            else:
                p["text"] = text
            if kind == "last":
                self._first(p, last, text, asked, spent)
            now = time.perf_counter()
            p["due"] = max(t0 + self.every, now + spent * (1 / self.share - 1))
            self.busy = False

    def _first(self, p, last, text, asked, spent, late=False):
        with self.lock:
            if p["last"] != last or not text:
                return
            kind = "late" if late else "first"
            if p["shown"]:  # only a late text can still be put right before it settles
                if late or p["late"] is None or p["late"] == text:
                    return
                kind = "fixed"
            p["shown"], p["late"] = True, text if late else None
        now = time.perf_counter()
        info = dict(after_noticed_ms=1e3 * (now - asked), work_ms=1e3 * spent)
        self.show(kind, text, 1e3 * (now - last), info)

    def _late(self, p, last):
        self._first(p, last, p["text"], last + BLOCK / RATE, 0.0, True)

    def close(self):
        self.jobs.put(("stop", None, 0, 0, 0))
        self.worker.join()
