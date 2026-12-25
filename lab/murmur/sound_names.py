"""Correct the spelling of expected names after transcription, by how they sound.

Whisper often hears a name correctly but spells it another way (Calico for Kaliko, Randall
for Randal). Giving it the list as context costs time and can disturb other words. Here the
finished text is left alone, except that a capitalized word is replaced by a listed name
when both have the same consonant sounds and similar letters. A name that shares its sounds
with another listed name is skipped, because there is no way to choose.

A name whose spelling is far from its sound (Cholmondeley, said "chumley") needs a
pronunciation: SAID maps such a name to how it is said, in plain letters. Then the text is
compared with the pronunciation instead of the spelling. Pronunciations may be two words
("fan shaw"), so pairs of capitalized or following words are tried as well.
"""
import difflib
import re

import numpy as np

RULES = [
    (r"^(kn|gn|pn)", "n"),
    (r"^wr", "r"),
    (r"ph", "f"),
    (r"gh", ""),
    (r"tch|ch", "X"),
    (r"sch|sh", "S"),
    (r"ck|q|c(?![eiy])", "k"),
    (r"c", "s"),
    (r"x", "ks"),
    (r"z", "s"),
    (r"th", "0"),
]


def plain(word):
    """Letters with common ways of writing one sound made equal, to compare by ear."""
    w = re.sub(r"[^a-z]", "", word.lower())
    for pattern, new in (
        (r"qu", "kw"),
        (r"ck|c(?![eiyh])", "k"),
        (r"ph", "f"),
        (r"ee|ea|ie|ey$|y$", "i"),
        (r"oo|ou", "u"),
        (r"aw|au", "o"),
    ):
        w = re.sub(pattern, new, w)
    return re.sub(r"(.)\1+", r"\1", w)


def sound(word):
    """Consonant sounds of a word, plus a mark if it starts with a vowel."""
    w = re.sub(r"[^a-z]", "", word.lower())
    for pattern, new in RULES:
        w = re.sub(pattern, new, w)
    if not w:
        return ""
    first = "A" if w[0] in "aeiou" else w[0]
    w = first + re.sub(r"[aeiouyhw]", "", w[1:])
    return re.sub(r"(.)\1+", r"\1", w)


class SoundNames:
    def __init__(self, names, said=None, min_sounds=3, min_letters=0.6):
        self.known = {n.lower() for n in names}
        self.min_letters = min_letters
        by_sound = {}
        for n in names:
            by_sound.setdefault(sound(n), []).append(n)
        # name by the sounds of its pronunciation; short ones are fine here, because the
        # letters must also match the pronunciation closely
        self.said = [
            (sound(plain(way)), plain(way), name)
            for name, ways in (said or {}).items()
            for way in ([ways] if isinstance(ways, str) else ways)
        ]
        self.by_sound = {
            s: n[0] for s, n in by_sound.items() if len(n) == 1 and len(s) >= min_sounds
        }

    def _named(self, heard):
        letters = plain(heard)
        heard_sounds = sound(letters)
        for sounds, way, name in self.said:
            if sounds == heard_sounds:
                if difflib.SequenceMatcher(None, letters, way).ratio() >= 0.7:
                    return name
        return None

    def _pronounced(self, text):
        """Replace words, or two words in a row, that match a pronunciation."""
        out, at = "", 0
        while m := re.compile(r"\b[A-Z][a-z]+\b").search(text, at):
            two = re.compile(r"[A-Z][a-z]+[ -][A-Za-z][a-z]+\b").match(text, m.start())
            for heard in (two, m):
                if heard and heard.group(0).lower() not in self.known:
                    if name := self._named(heard.group(0)):
                        break
            else:
                name, heard = m.group(0), m
            out += text[at : m.start()] + name
            at = heard.end()
        return out + text[at:]

    def _word(self, match):
        word = match.group(0)
        name = self.by_sound.get(sound(word))
        if name is None or word.lower() in self.known:
            return word
        alike = difflib.SequenceMatcher(None, word.lower(), name.lower()).ratio()
        return name if alike >= self.min_letters else word

    def __call__(self, text):
        if self.said:
            text = self._pronounced(text)
        return re.sub(r"\b[A-Z][a-z]+\b", self._word, text)


def _counts(word):
    """How often each character occurs."""
    return np.bincount(np.frombuffer(word.encode(), np.uint8), minlength=128)[:128]


class Lookalikes:
    """Words, or two words in a row, that sound roughly like a listed name.

    Only suggestions: the caller must check them against the sound. `is_rare(word)` tells
    whether a word is unusual enough to be a misheard name when it has no capital letter.
    """

    def __init__(self, names, said, is_rare, near=0.55):
        self.near, self.is_rare = near, is_rare
        self.known = {n.lower() for n in names}
        self.ways = []
        for n in names:
            ways = (said or {}).get(n, [])
            for way in [n] + ([ways] if isinstance(ways, str) else list(ways)):
                self.ways.append((plain(way), sound(plain(way)), n))
        self.tables = [np.array([_counts(w[i]) for w in self.ways]) for i in (0, 1)]
        self.lengths = [t.sum(1) for t in self.tables]
        self.done = {}

    def _alike(self, letters):
        """(likeness, name) of every listed name that sounds roughly like the letters."""
        if letters in self.done:
            return self.done[letters]
        sounds, most = sound(letters), 0
        # Two words can't be more alike than the letters they share allow. Counting those
        # is quick, and leaves few names for the slow comparison.
        for word, table, lengths in zip((letters, sounds), self.tables, self.lengths):
            shared = np.minimum(table, _counts(word)).sum(1)
            most = most + shared / np.maximum(lengths + len(word), 1)
        found = []
        for k in np.flatnonzero(most >= self.near - 1e-9):
            way, way_sounds, name = self.ways[k]
            x = difflib.SequenceMatcher(None, letters, way).ratio()
            y = difflib.SequenceMatcher(None, sounds, way_sounds).ratio()
            if (x + y) / 2 >= self.near:
                found.append(((x + y) / 2, name))
        if len(self.done) > 20000:
            self.done.clear()
        self.done[letters] = found
        return found

    def __call__(self, text, most=3):
        """(start, end, name) of the likeliest replacements, best first.

        Every name is suggested once at most, and every place gets two names at most.
        """
        words = [
            m for m in re.finditer(r"[A-Za-z]+", text) if m.group(0).lower() != "s"
        ]
        found = []
        for i, w in enumerate(words):
            word = w.group(0)
            if word.lower() in self.known or len(word) < 3:
                continue
            if not ((word[0].isupper() and i > 0) or self.is_rare(word)):
                continue
            spans = [(w.start(), w.end())]
            if i + 1 < len(words) and words[i + 1].group(0).lower() not in self.known:
                if text[w.end() : words[i + 1].start()] in (" ", "-"):
                    spans.append((w.start(), words[i + 1].end()))
            for a, b in spans:
                found += [(x, a, b, name) for x, name in self._alike(plain(text[a:b]))]
        found.sort(reverse=True)
        out, used, places = [], set(), {}
        for _, a, b, name in found:
            if name not in used and places.get(a, 0) < 2:
                used.add(name)
                places[a] = places.get(a, 0) + 1
                out.append((a, b, name))
        return out[:most]
