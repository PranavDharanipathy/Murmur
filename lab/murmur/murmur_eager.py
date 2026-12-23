"""Murmur 0.5: transcribe while the person is still talking.

The delay that matters in live use is from the end of a phrase to its text. So whenever
there is a quiet moment and at least MIN_PIECE seconds have been said, that piece is
transcribed at once, while the person goes on talking. At the end of the phrase only the
last piece is left. Each piece gets the text so far as context.

Cuts use only audio heard so far, as a live system must. The benchmark replays recordings,
so timing is simulated: each piece starts when its quiet moment has been heard, or when the
previous piece is finished, and takes the time measured for it. `delay` is what is left
after the phrase ends. Total compute is reported separately and is not reduced by this.
"""
import time

import numpy as np

from murmur import Murmur

RATE, HOP = 16000, 160


def live_cuts(audio, min_piece_s, quiet=0.05, win_s=0.12):
    """(cut position, moment it is known) in samples, decided from past audio only."""
    win = int(win_s * RATE)
    power = np.concatenate([[0.0], np.cumsum(audio.astype(np.float64) ** 2)])
    ends = np.arange(win, len(audio), HOP)
    loud = (power[ends] - power[ends - win]) / win
    cuts, start = [], 0
    for i, end in enumerate(ends):
        if end - start < min_piece_s * RATE:
            continue
        first = np.searchsorted(ends, start + win)
        typical = np.percentile(loud[first : i + 1], 75)
        if loud[i] < quiet * typical:
            start = int(end - win // 2)
            cuts.append((start, int(end)))
    return cuts


def is_quiet(audio, a, b, quiet=0.05, win_s=0.12):
    """True if audio[a:b] has no moment as loud as speech heard before it."""
    win = int(win_s * RATE)

    def loudness(x):
        power = np.concatenate([[0.0], np.cumsum(x.astype(np.float64) ** 2)])
        ends = np.arange(win, len(x) + 1, HOP)
        return (power[ends] - power[ends - win]) / win

    tail = loudness(audio[a:b])
    typical = np.percentile(loudness(audio[:a]), 75)
    return len(tail) == 0 or tail.max() < quiet * typical


class MurmurEager(Murmur):
    def __init__(self, *args, min_piece_s=3.0, context=True, **kw):
        super().__init__(*args, **kw)
        self.min_piece_s, self.context = min_piece_s, context
        self.delay = 0.0

    def _tokenizer(self, language):
        tok, suppress, prompt = super()._tokenizer(language)
        if self.context and self.said:
            before = tok.encode(" " + self.said)[-60:]
            if self.names:
                listed = tok.encode(" " + self.names)[:150]
                before = listed + tok.encode(".") + before
            start = list(tok.sot_sequence) + [tok.no_timestamps]
            prompt = [tok.sot_prev] + before + start
        return tok, suppress, prompt

    def clip(self, audio, language="en", beam_size=1, full=False):
        self.said = ""
        cuts = live_cuts(audio, self.min_piece_s)
        starts = [0] + [c for c, _ in cuts]
        stops = [c for c, _ in cuts] + [len(audio)]
        known = [k for _, k in cuts] + [len(audio)]
        clock, retried = 0.0, False
        for a, b, ready in zip(starts, stops, known):
            if a and is_quiet(audio, a, b):
                clock = max(clock, ready / RATE)
                continue  # only silence is left; Whisper would invent words for it
            t = time.perf_counter()
            text, again = super().clip(audio[a:b], language, beam_size, full)
            spent = time.perf_counter() - t
            clock = max(clock, ready / RATE) + spent
            self.said = (self.said + " " + text).strip()
            retried |= again
        self.delay = clock - len(audio) / RATE
        return self.said, retried
