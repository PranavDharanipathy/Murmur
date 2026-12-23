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
        for sounds, way, name in self.said:
            alike = difflib.SequenceMatcher(None, letters, way).ratio()
            if sounds == sound(letters) and alike >= 0.7:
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
