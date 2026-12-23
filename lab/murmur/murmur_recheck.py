"""Murmur 0.8: check again only where a listed name might have been said.

Giving the whole names list as context slows every phrase and disturbs ordinary words. Here
Murmur first writes the phrase without the list. If a word sounds roughly like a listed
name, the phrase is written once more with only those few names as context. The encoder
result is kept from the first pass, so only the text is written again.

The second text is used only if it really contains one of those names, and only if the model
is not much less sure of it, so a loose match cannot push a name in.
"""
import difflib
import re
import time

import ctranslate2
import numpy as np

from murmur import FULL
from murmur_stitch import MurmurStitch
from sound_names import plain, sound


class Shortlist:
    """Listed names that sound roughly like a word, or two words in a row, of a text."""

    def __init__(self, names, said, is_rare, near=0.62, most=4):
        self.near, self.most, self.is_rare = near, most, is_rare
        self.names = {n.lower() for n in names}
        self.ways = []
        for n in names:
            ways = said.get(n, [])
            for way in [n] + ([ways] if isinstance(ways, str) else list(ways)):
                self.ways.append((plain(way), sound(plain(way)), n))

    def __call__(self, text):
        words = re.findall(r"[A-Za-z]+(?:'[a-z]+)?", text)
        found = {}
        for i, word in enumerate(words):
            base = re.sub(r"'s$", "", word)
            if base.lower() in self.names:
                continue
            odd = (base[0].isupper() and i > 0) or self.is_rare(base)
            if not odd or len(base) < 3:
                continue
            tries = [base]
            if i + 1 < len(words) and words[i + 1].lower() not in self.names:
                tries.append(base + words[i + 1])
            for heard in tries:
                letters, sounds = plain(heard), sound(plain(heard))
                for way, way_sounds, name in self.ways:
                    a = difflib.SequenceMatcher(None, letters, way).ratio()
                    b = difflib.SequenceMatcher(None, sounds, way_sounds).ratio()
                    score = 0.5 * a + 0.5 * b
                    if score >= self.near and score > found.get(name, 0):
                        found[name] = score
        return sorted(found, key=found.get, reverse=True)[: self.most]


class MurmurRecheck(MurmurStitch):
    def __init__(self, *args, listed=(), said=None, near=0.62, drop=0.15, **kw):
        super().__init__(*args, **kw)
        self.drop = drop
        self.checked = self.changed = 0
        self.second_s = 0.0  # time spent on second passes so far
        self.parts = dict(encoder_ms=0.0, decoder_ms=0.0, tokens=0)  # running totals
        tok = self._tokenizer("en")[0]

        def is_rare(word):
            return len(tok.encode(" " + word)) > 1

        self.shortlist = Shortlist(listed, said or {}, is_rare, near)

    def _write(self, features, prompt, suppress, cap, beam_size):
        return self.w.model.generate(
            features,
            [prompt],
            beam_size=beam_size,
            max_length=min(448, max(2 * (cap + 4), len(prompt) + cap + 4)),
            suppress_tokens=suppress,
            return_scores=True,
        )[0]

    def _decode(self, mel, frames, language, seconds, beam_size):
        if frames == FULL:
            return super()._decode(mel, frames, language, seconds, beam_size)
        tok, suppress, prompt = self._tokenizer(language)
        x = np.full((1, mel.shape[0], frames), mel.min(), np.float32)
        n = min(frames, mel.shape[1])
        x[0, :, :n] = mel[:, :n]
        began = time.perf_counter()
        features = self.w.model.encode(ctranslate2.StorageView.from_array(x))
        encoded = time.perf_counter()
        cap = int(16 + 8 * seconds)
        r = self._write(features, prompt, suppress, cap, beam_size)
        self.parts["encoder_ms"] += 1e3 * (encoded - began)
        self.parts["decoder_ms"] += 1e3 * (time.perf_counter() - encoded)
        self.parts["tokens"] += len(r.sequences_ids[0])
        text = tok.decode(r.sequences_ids[0]).strip()
        self.score = r.scores[0]
        bad = len(r.sequences_ids[0]) >= cap or r.scores[0] < self.min_logprob
        if bad:
            return text, True
        likely = self.shortlist(text)
        if likely:
            self.checked += 1
            began = time.perf_counter()
            hint = [tok.sot_prev] + tok.encode(" " + ", ".join(likely))
            again = self._write(features, hint + prompt, suppress, cap, beam_size)
            second = tok.decode(again.sequences_ids[0]).strip()
            self.second_s += time.perf_counter() - began
            has_name = any(
                re.search(rf"\b{re.escape(n)}\b", second, re.I) for n in likely
            )
            sure = again.scores[0] >= r.scores[0] - self.drop
            if has_name and sure and len(again.sequences_ids[0]) < cap:
                self.changed += 1
                return second, False
        return text, False
