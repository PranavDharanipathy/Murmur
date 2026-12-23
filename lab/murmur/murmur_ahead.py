"""Murmur 0.6: keep a running draft while the person talks, then only finish it.

Cutting a phrase into pieces lost accuracy, because short leftovers have too little context
(rounds 2 and 3). Nothing is cut here. While the person talks, everything said so far is
transcribed about every STEP seconds. The last HOLD words of each draft are thrown away,
since they may be cut off mid-word. When the phrase ends, the whole phrase goes through the
encoder, the decoder is given the words already settled, and it writes only the rest.

CTranslate2 replays given words one at a time, so this saves nothing there (143 ms with or
without 39 of 43 words given). It needs the PyTorch decoder, which takes them in one step.

So the slow part, writing word after word, is mostly done before the person stops talking,
and the final pass still hears the whole phrase. Drafts use only audio heard so far.

The benchmark replays recordings, so timing is simulated: drafts are skipped while an
earlier one is still running, the final pass waits for a running draft, and every pass takes
the time measured for it. `delay` is what is left after the phrase ends.
"""
import time

import torch

from murmur_torch import MurmurTorch

RATE = 16000


class MurmurAhead(MurmurTorch):
    def __init__(self, *args, step_s=1.0, hold=2, first_s=1.5, **kw):
        super().__init__(*args, group=0, **kw)
        self.step_s, self.hold, self.first_s = step_s, hold, first_s
        self.delay = 0.0

    def _pass(self, audio, settled):
        """Continue `settled` tokens for this audio. Returns (all tokens, looks wrong)."""
        cap = max(8, int(16 + 8 * len(audio) / RATE) - len(settled))
        _, bad = self._decode(*self._memory(audio, False), cap, settled)
        return self.tokens, bad

    def _settle(self, tokens):
        """Drop the last HOLD words, which may be wrong because the audio stopped there."""
        _, groups = self.tok.split_to_word_tokens(tokens + [self.tok.eot])
        groups = groups[:-1]  # the end marker
        kept = groups[: max(0, len(groups) - self.hold)]
        return [t for group in kept for t in group]

    @torch.inference_mode()
    def clip(self, audio, full=False):
        end = len(audio) / RATE
        settled, clock, heard = [], 0.0, self.first_s
        while heard < end:
            if clock <= heard:  # otherwise still busy with the previous draft
                t = time.perf_counter()
                draft, bad = self._pass(audio[: int(heard * RATE)], settled)
                clock = heard + time.perf_counter() - t
                if not bad:
                    settled = self._settle(draft)
            heard += self.step_s
        t = time.perf_counter()
        tokens, bad = self._pass(audio, settled)
        text = self.tok.decode(tokens).strip()
        if bad:
            text = super().clip(audio, True)[0]
        self.delay = max(clock, end) + time.perf_counter() - t - end
        return text, bad
