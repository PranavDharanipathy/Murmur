"""Murmur live path: a draft kept up to date while you talk, and checked, never trusted.

Design and code by another Claude session; reviewed, reformatted and fitted to this repo.

Every pass hears the sound again. The last draft goes to the decoder as a guess, all words
in one step. Where the decoder would have written the same word, that word is done; where
not, its own word is used and the check goes on from there. The sound per pass never exceeds
WINDOW. Needs the PyTorch decoder: CTranslate2 replays given words one at a time.
"""
import difflib
import math

import numpy as np
import torch
import torch.nn.functional as F

from joining import key
from murmur_torch import MurmurTorch

RATE = 16000


class Checked(MurmurTorch):
    """MurmurTorch whose decoder can check a guess. fill=False is for ACFT weights."""

    def __init__(self, *args, fill=True, ahead=24, tail_s=0.2, **kw):
        super().__init__(*args, **kw)
        self.fill, self.ahead, self.tail = fill, ahead, int(tail_s * RATE)
        self.steps = self.checked = 0

    def hear(self, audio):
        # sound that stops dead at the last sample loses words; a little silence prevents it
        audio = np.pad(audio, (0, self.tail))
        n = len(audio) // 160
        frames = min(3000, (n + int(self.margin_s * 100) + 1) // 2 * 2)
        x = self._encode(self._mel(audio, frames))
        return self._squeeze(x) if self.fill else (x, None)

    def _squeeze(self, x):
        """The missing part of the 30 s stock weights expect, as averaged silent positions."""
        rest = self.silence[:, x.shape[1] :]
        if rest.shape[1] == 0:
            return x, None
        parts = rest.split(self.group, 1)
        bias = [0.0] * x.shape[1] + [math.log(p.shape[1]) for p in parts]
        x = torch.cat([x] + [p.mean(1, keepdim=True) for p in parts], 1)
        bias = torch.tensor(bias, device=self.device, dtype=self.dtype)
        return x, bias[None, None, None]

    @torch.inference_mode()
    def write(self, memory, bias, cap, guess=(), stop=None):
        """Greedy text. `guess` changes how many steps it takes, not the text.

        stop() is asked between steps; if it says so, the unchecked rest of the guess is
        returned as it is. Returns (tokens, log probability); self.checked is how many were
        checked.
        """
        d, heads = self.m.decoder, self.m.dims.n_text_head

        def split(z):
            return z.view(1, z.shape[1], heads, -1).transpose(1, 2)

        def join(z):
            return z.transpose(1, 2).flatten(2)

        cross = [
            (split(b.cross_attn.key(memory)), split(b.cross_attn.value(memory)))
            for b in d.blocks
        ]
        past = [None] * len(d.blocks)
        table = d.token_embedding.weight.t()
        guess, out, total, self.steps = list(guess), [], 0.0, 0
        feed, pos, trial = list(self.prompt), 0, guess[:cap]
        at = len(trial)  # where in the guess the words not yet tried start
        while True:
            ids = torch.tensor([feed + trial], device=self.device)
            n = ids.shape[1]
            x = d.token_embedding(ids) + d.positional_embedding[pos : pos + n]
            x = x.to(self.dtype)
            see = None
            if n > 1:
                see = torch.ones(n, pos + n, dtype=torch.bool, device=self.device)
                see = see.tril(pos)
            for i, b in enumerate(d.blocks):
                h = b.attn_ln(x)
                k, v = split(b.attn.key(h)), split(b.attn.value(h))
                if past[i] is not None:
                    k = torch.cat([past[i][0], k], 2)
                    v = torch.cat([past[i][1], v], 2)
                past[i] = (k, v)
                q = split(b.attn.query(h))
                x = x + b.attn.out(
                    join(F.scaled_dot_product_attention(q, k, v, attn_mask=see))
                )
                q = split(b.cross_attn.query(b.cross_attn_ln(x)))
                a = F.scaled_dot_product_attention(q, *cross[i], attn_mask=bias)
                x = x + b.cross_attn.out(join(a))
                x = x + b.mlp(b.mlp_ln(x))
            self.steps += 1
            logits = (d.ln(x[:, len(feed) - 1 :]) @ table.to(x.dtype)).float()[0]
            logits[:, self.block] = -torch.inf
            if not out:
                logits[0, self.first] = -torch.inf
            score, best = logits.log_softmax(-1).max(-1)
            # one trip from the GPU
            best, score = torch.stack([best.double(), score.double()]).tolist()
            best, good = [int(t) for t in best], 0
            while good < len(trial) and best[good] == trial[good]:
                good += 1
            end = self.tok.eot in best[: good + 1]
            if end:
                good = best.index(self.tok.eot)
            out += best[:good]
            total += sum(score[: good + 1])
            if end:
                break
            tried = at - len(trial)  # guess[tried:] was the trial
            out.append(best[good])
            pos += len(feed) + good
            if len(out) >= cap or pos + 1 >= self.m.dims.n_text_ctx - 1:
                break
            past = [(k[:, :, :pos], v[:, :, :pos]) for k, v in past]
            feed = [out[-1]]
            at = self._meet(guess, tried + good, out)
            if stop is not None and stop():
                self.checked = len(out)
                return out + guess[at:], total
            trial = guess[at : at + min(self.ahead, cap - len(out))]
            at += len(trial)
        self.checked = len(out)
        return out, total

    @staticmethod
    def _meet(guess, near, out):
        """Where the guess goes on after what was just written: the closest place whose last
        token, better two, match the end of the text."""
        best, found = None, len(guess)
        for j in range(max(0, near - 6), min(len(guess), near + 12)):
            if guess[j] != out[-1]:
                continue
            two = j > 0 and len(out) > 1 and guess[j - 1] == out[-2]
            rank = (not two, abs(j - near))
            if best is None or rank < best:
                best, found = rank, j + 1
        return found


class Draft:
    """The text of one phrase, brought up to date by run(audio so far)."""

    def __init__(self, engine, window_s=7.0, back_s=4.0):
        self.e = engine
        self.window, self.back = int(window_s * RATE), int(back_s * RATE)
        self.start, self.head, self.tokens = 0, [], []
        self.skip = self.heard = 0

    def words(self, tokens):
        groups = self.e.tok.split_to_word_tokens(tokens + [self.e.tok.eot])[1][:-1]
        return groups, [self.e.tok.decode(g) for g in groups]  # with their spaces

    def _quiet(self, audio):
        """The quietest 0.1 s in the first 0.8 s of the shorter window."""
        a = len(audio) - self.back
        power = audio[a : a + int(0.8 * RATE)].astype(np.float64) ** 2
        smooth = np.convolve(power, np.ones(1600), "valid")[::160]
        return a + int(np.argmin(smooth)) * 160 + 800

    def run(self, audio, may_move=True, stop=None):
        """Returns (text, seconds heard, decoder steps)."""
        e, moving = self.e, may_move and len(audio) - self.start > self.window
        start, guess = self.start, self.tokens
        if moving:
            start = self._quiet(audio)
            groups, _ = self.words(self.tokens)
            part = (start - self.start) / max(1, self.heard - self.start)
            guess = [t for g in groups[int(len(groups) * part) :] for t in g]
        clip = audio[start:]
        seconds = len(clip) / RATE
        tokens, _ = e.write(*e.hear(clip), int(16 + 8 * seconds), guess, stop)
        if moving:
            old, new = self.words(self.tokens)[1], self.words(tokens)[1]
            a, b = [key(w) for w in old], [key(w) for w in new]
            m = difflib.SequenceMatcher(None, a, b, autojunk=False).find_longest_match()
            if m.size >= 2:
                self.head = self.head + old[self.skip : m.a + m.size // 2]
                self.skip, self.start = m.b + m.size // 2, start
                self.tokens, self.heard = tokens, len(audio)
            return self.text(), seconds, e.steps
        self.tokens, self.heard = tokens, len(audio)
        return self.text(), seconds, e.steps

    def state(self):
        """What run() changes, to go back to if a pass is dropped."""
        keep = ("start", "head", "tokens", "skip", "heard")
        return {k: getattr(self, k) for k in keep}

    def text(self):
        return "".join(self.head + self.words(self.tokens)[1][self.skip :]).strip()
