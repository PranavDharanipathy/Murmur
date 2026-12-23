"""Murmur 0.7: overlapping windows, joined where their texts agree.

Cutting a phrase loses words at the cuts (rounds 2 and 3). Here nothing is cut in a place
that matters: while the person talks, the last WINDOW seconds are transcribed every STEP
seconds. Neighbouring windows overlap, so each word is heard whole in at least one of them,
and the texts are joined in the middle of the longest run of words they share. When the
phrase ends, only the last window is left to do, however long the phrase was.

If two texts share no run of at least two words, the whole phrase is decoded again.

The benchmark replays recordings, so timing is simulated as in murmur_eager.py: windows use
only audio heard so far, and the last one waits for a window that is still running.
"""
import difflib
import time

import numpy as np

from murmur import Murmur

RATE = 16000


def key(word):
    return "".join(c for c in word.lower() if c.isalnum())


def join(before, after, min_run=2):
    """Join two word lists that overlap, or return None if they do not agree."""
    offset = max(0, len(before) - len(after) - 5)
    a, b = [key(w) for w in before[offset:]], [key(w) for w in after]
    m = difflib.SequenceMatcher(None, a, b, autojunk=False).find_longest_match()
    if m.size < min_run:
        return None
    middle = m.size // 2
    return before[: offset + m.a + middle] + after[m.b + middle :]


class MurmurStitch(Murmur):
    def __init__(self, *args, window_s=6.0, step_s=3.0, **kw):
        super().__init__(*args, **kw)
        self.window_s, self.step_s = window_s, step_s
        self.delay = 0.0

    def _start(self, audio, end):
        """Start of the window ending at `end`: its quietest moment in the first 0.8 s."""
        a = max(0, end - int(self.window_s * RATE))
        if a == 0:
            return 0
        power = audio[a : a + int(0.8 * RATE)].astype(np.float64) ** 2
        smooth = np.convolve(power, np.ones(1600), "valid")[::160]
        return a + int(np.argmin(smooth)) * 160 + 800

    def clip(self, audio, language="en", beam_size=1, full=False):
        total = len(audio)
        if full or total <= self.window_s * RATE:
            t = time.perf_counter()
            result = super().clip(audio, language, beam_size, full)
            self.delay = time.perf_counter() - t
            return result
        ends, heard = [], int(self.window_s * RATE)
        while heard < total:
            ends.append(heard)
            heard += int(self.step_s * RATE)
        words, clock, retried = None, 0.0, False
        for end in ends + [total]:
            t = time.perf_counter()
            a = self._start(audio, end)
            text, again = super().clip(audio[a:end], language, beam_size)
            retried |= again
            joined = text.split() if words is None else join(words, text.split())
            if joined is None:  # no agreement: start over from the beginning
                whole, _ = super().clip(audio[:end], language, beam_size)
                joined, retried = whole.split(), True
            words = joined
            clock = max(clock, end / RATE) + time.perf_counter() - t
        self.delay = clock - total / RATE
        return " ".join(words), retried
