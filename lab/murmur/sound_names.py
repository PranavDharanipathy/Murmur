"""Correct the spelling of expected names after transcription, by how they sound.

Whisper often hears a name correctly but spells it another way (Calico for Kaliko, Randall
for Randal). Giving it the list as context costs time and can disturb other words. Here the
finished text is left alone, except that a capitalized word is replaced by a listed name
when both have the same consonant sounds and similar letters. A name that shares its sounds
with another listed name is skipped, because there is no way to choose.

It cannot fix names that were heard as something else, or whose spelling is far from their
sound (Cholmondeley, heard as Chumlee). Those need a pronunciation from the user.
"""
import difflib
import re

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
    def __init__(self, names, min_sounds=3, min_letters=0.6):
        self.known = {n.lower() for n in names}
        self.min_letters = min_letters
        by_sound = {}
        for n in names:
            by_sound.setdefault(sound(n), []).append(n)
        self.by_sound = {
            s: n[0] for s, n in by_sound.items() if len(n) == 1 and len(s) >= min_sounds
        }

    def _word(self, match):
        word = match.group(0)
        name = self.by_sound.get(sound(word))
        if name is None or word.lower() in self.known:
            return word
        alike = difflib.SequenceMatcher(None, word.lower(), name.lower()).ratio()
        return name if alike >= self.min_letters else word

    def __call__(self, text):
        return re.sub(r"\b[A-Z][a-z]+\b", self._word, text)
