"""Murmur 0.4: split long phrases and transcribe the pieces side by side.

Measured on the RTX 5070 Laptop: the encoder is no longer the slow part once the window is
short. Writing the text costs about 2.1 ms per token, one after another, so a 12 second
phrase waits for about 40 steps in a row. Here a phrase longer than MAX_PIECE seconds is cut
at its quietest moments, and all pieces go through the model as one batch, so the wait is
set by the longest piece instead of the whole phrase.

The risk is a word cut in half, or a piece that lacks the context it needed. If any piece
looks wrong, the whole phrase is decoded again in one go with the full window.
"""
import math
import zlib

import ctranslate2
import numpy as np

from murmur import FULL, Murmur

HOP = 160  # samples per mel frame


def quiet_cuts(audio, max_piece_s, search_s=1.0):
    """Sample positions that cut AUDIO into pieces, each at a quiet moment."""
    pieces = math.ceil(len(audio) / 16000 / max_piece_s)
    if pieces < 2:
        return []
    win = 1600  # loudness over 100 ms, every 10 ms
    power = np.concatenate([[0.0], np.cumsum(audio.astype(np.float64) ** 2)])
    starts = np.arange(0, len(audio) - win, HOP)
    loud = power[starts + win] - power[starts]
    cuts = []
    for k in range(1, pieces):
        middle = k * len(audio) / pieces
        near = np.abs(starts + win / 2 - middle) < search_s * 16000
        best = starts[near][np.argmin(loud[near])] + win // 2
        cuts.append(int(best))
    return sorted(set(cuts))


class MurmurSplit(Murmur):
    def __init__(self, *args, max_piece_s=4.0, search_s=1.0, **kw):
        super().__init__(*args, **kw)
        self.max_piece_s, self.search_s = max_piece_s, search_s

    def clip(self, audio, language="en", beam_size=1, full=False):
        cuts = quiet_cuts(audio, self.max_piece_s, self.search_s)
        if full or not cuts:
            return super().clip(audio, language, beam_size, full)
        tok, suppress, prompt = self._tokenizer(language)
        # One mel for the whole phrase, so every piece keeps the same loudness scaling
        mel = self.w.feature_extractor(audio)[:, : max(len(audio) // HOP, 1)]
        edges = [0] + [c // HOP for c in cuts] + [mel.shape[1]]
        spans = list(zip(edges[:-1], edges[1:]))
        longest = max(b - a for a, b in spans)
        frames = min(FULL, (longest + int(self.margin_s * 100) + 1) // 2 * 2)
        x = np.full((len(spans), mel.shape[0], frames), mel.min(), np.float32)
        for i, (a, b) in enumerate(spans):
            x[i, :, : b - a] = mel[:, a:b]
        cap = int(16 + 8 * longest / 100)
        results = self.w.model.generate(
            ctranslate2.StorageView.from_array(x),
            [prompt] * len(spans),
            beam_size=beam_size,
            max_length=min(448, max(2 * (cap + 4), len(prompt) + cap + 4)),
            suppress_tokens=suppress,
            return_scores=True,
        )
        texts = []
        for r in results:
            text = tok.decode(r.sequences_ids[0]).strip()
            raw = text.encode()
            ratio = len(raw) / len(zlib.compress(raw)) if raw else 0.0
            if (
                len(r.sequences_ids[0]) >= cap
                or r.scores[0] < self.min_logprob
                or ratio > self.max_compression
            ):
                return super().clip(audio, language, beam_size, True)[0], True
            texts.append(text)
        return " ".join(t for t in texts if t), False
