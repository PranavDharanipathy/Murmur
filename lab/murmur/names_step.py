"""Names step for the rebuilt Murmur: put listed names into finished text, by how they sound.

Text in, text out: no model, no audio, no word probabilities, so it runs after any engine.
NamesStep({"Niamh": ["neev"], "Kasplo": []}) holds the user's names, each with optional ways to
say it (a respelling, or IPA between slashes). It compares every run of one to four words with
every name at once: about 3 ms a phrase for 65 names, 31 ms for a thousand.

A match counts when it is close enough. How close depends on how the engine wrote the words:
names come out capitalized, so lower-case words must match almost exactly, and so must the
first word of a sentence. A second name that fits nearly as well means no change.

`common` says whether a word is an everyday one (see whole_words). Everyday words are left
alone unless they are capitalized in mid-sentence and sound just like the name ("Doctor Win"
for Nguyen). So a name that sounds like an everyday word stays wrong when the engine writes
that word in lower case: text alone can't tell "ask Rain" from "ask rain".
"""
import re
import unicodedata
from functools import lru_cache

import numpy as np

# Letters to rough sounds. Upper case marks sounds that have no single letter.
RULES = [
    (re.compile(a), b)
    for a, b in [
        (r"^kn|^gn|^pn", "n"),
        (r"^wr", "r"),
        (r"^ps", "s"),
        (r"^x", "z"),
        (r"^pt", "t"),
        (r"^wh", "w"),
        (r"^mb", "mb"),
        (r"tch", "C"),
        (r"sch(?=[lmnw])", "S"),
        (r"sch", "sk"),
        (r"ch(?=r)", "k"),
        (r"ch", "C"),
        (r"sh", "S"),
        (r"[st]ion", "Sun"),
        (r"[ct]ia", "Sa"),
        (r"ph", "f"),
        (r"th", "T"),
        (r"gh(?=[aeiou])", "g"),
        (r"(?<=[aeiou])gh(?=t|$)", ""),
        (r"gh", "g"),
        (r"dg(?=[eiy])", "J"),
        (r"dj", "J"),
        (r"ck", "k"),
        (r"cc(?=[eiy])", "ks"),
        (r"c(?=[eiy])", "s"),
        (r"c", "k"),
        (r"qu", "kw"),
        (r"q", "k"),
        (r"x", "ks"),
        (r"j", "J"),
        (r"g(?=e$)", "J"),
        (r"zh", "J"),
        (r"ng(?=$|[^aeiou])", "N"),
        (r"mb$", "m"),
        (r"ll", "l"),
        (r"([bdfgklmnprstvz])\1", r"\1"),
        (r"(?<=[aeiouy][bcdfgklmnpstvzCSTJ])e$", ""),
        (r"(?<=[aeiouy][bcdfgklmnpstvzCSTJ])es$", "s"),
        (r"igt", "It"),
        (r"h(?![aeiouy])", ""),
        (r"ee|ea|ie|ei(?!r)|^i$|y$|ey$", "I"),
        (r"ay|ai", "A"),
        (r"oo|ou(?!r)|ew|ue|ui", "U"),
        (r"ow|oa|oe", "O"),
        (r"aw|au", "o"),
        (r"oy|oi", "OI"),
        (r"(?<=[aeiouAIOU])w", ""),
        (r"^y(?=[aeiou])", "Y"),
        (r"y", "i"),
    ]
]
VOWELS = set("aeiouAIOU")
GROUPS = [
    "pb",
    "td",
    "kg",
    "fv",
    "szJCST",
    "mnN",
    "lr",
    "wv",
    "Tfd",
    "IiY",
    "IeiA",
    "uUO",
    "aoOu",
    "aeu",
    "Uw",
    "rw",
]


@lru_cache(100_000)
def sound(text):
    """Rough sounds of a word or phrase, as a string with one character per sound."""
    out = ""
    for w in re.findall(r"[a-z]+", text.lower().replace("'", "")):
        for a, b in RULES:
            w = a.sub(b, w)
        out += w
    return re.sub(r"(.)\1+", r"\1", out)


IPA = [
    ("tʃ", "C"),
    ("dʒ", "J"),
    ("oʊ", "O"),
    ("əʊ", "O"),
    ("eɪ", "A"),
    ("aɪ", "i"),
    ("aʊ", "O"),
    ("ɔɪ", "OI"),
    ("ju", "YU"),
    ("ʃ", "S"),
    ("ʒ", "J"),
    ("θ", "T"),
    ("ð", "T"),
    ("ŋ", "N"),
    ("ɡ", "g"),
    ("ɹ", "r"),
    ("ɾ", "t"),
    ("j", "Y"),
    ("i", "I"),
    ("ɪ", "i"),
    ("u", "U"),
    ("ʊ", "U"),
    ("ɛ", "e"),
    ("ɜ", "er"),
    ("ɝ", "er"),
    ("ɚ", "er"),
    ("ə", "a"),
    ("ʌ", "u"),
    ("ɐ", "a"),
    ("æ", "a"),
    ("ɑ", "o"),
    ("ɔ", "o"),
    ("ɒ", "o"),
    ("x", "k"),
    ("ɫ", "l"),
    ("ʔ", ""),
]
READ = dict(
    C="ch", J="j", O="oh", A="ay", I="ee", U="oo", S="sh", T="th", N="ng", Y="y"
)


def ipa_sound(text):
    """Rough sounds of a pronunciation in IPA, such as "ʃɪvˈɔn"."""
    out = ""
    text = re.sub(r"[ˈˌː.\s/]", "", text)
    while text:
        a, b = next(
            ((a, b) for a, b in IPA if text.startswith(a)),
            (text[0], text[0] if text[0] in "abdefghklmnoprstvwz" else ""),
        )
        out, text = out + b, text[len(a) :]
    return re.sub(r"(.)\1+", r"\1", out)


@lru_cache(10_000)
def swap(a, b):
    if a == b:
        return 0.0
    if any(a in g and b in g for g in GROUPS):
        return 0.3
    if a in VOWELS and b in VOWELS:
        return 0.45
    return 1.0 if a not in VOWELS and b not in VOWELS else 1.2


SOUNDS = "abcdefghijklmnopqrstuvwxyz" + "AIOUSCJTNY"
SKIP = np.array(
    [0.35 if c in VOWELS or c == "h" else 0.6 if c in "rlwY" else 0.8 for c in SOUNDS]
    + [0],
    np.float32,
)
SWAP = np.array([[swap(a, b) for b in SOUNDS] + [9] for a in SOUNDS], np.float32)
CODE = {c: i for i, c in enumerate(SOUNDS)}
PAD = len(SOUNDS)


class NameBook:
    def __init__(self, names):
        """names: {written form: [ways to say it]}. The spelling itself is always tried too.

        A way to say it is a rough respelling ("shivawn"), or IPA between slashes ("/ʃɪvˈɔn/").
        """
        self.names, self.forms, self.table = {}, [], None
        for n, say in names.items():
            self.learn(n, n, *say)

    def learn(self, name, *heard):
        """Add ways the name is said, or what the model wrote when it was said."""
        for h in heard:
            if h.startswith("/"):
                s = ipa_sound(h)
                h = "".join(READ.get(c, c) for c in s)
            else:
                s = sound(h)
            if s and s not in self.names.setdefault(name, {}):
                self.names[name][s] = h
                self.forms.append((name, s))
                self.table = None

    def _build(self):
        self.size = np.array([len(f) for _, f in self.forms])
        t = np.full((len(self.forms), self.size.max()), PAD)
        for k, (_, f) in enumerate(self.forms):
            t[k, : len(f)] = [CODE[c] for c in f]
        self.table = t
        self.skips = np.concatenate(
            [np.zeros((len(t), 1), np.float32), SKIP[t].cumsum(1)], 1
        )

    def spans(self, text, limit=0.42, most=4):
        """Places in the text that sound like a listed name: [(distance, first, last, name)], closest first.

        Distance is a weighted edit distance per sound: 0 is the same, 1 is unrelated.
        All names, and all starting words, are aligned at once.
        """
        if self.table is None:
            self._build()
        ws = [[CODE[c] for c in sound(w)] for w in text.split()]
        n = len(ws)
        if not n:
            return []
        # the sounds that follow each starting word, and where each word ends
        runs = [sum(ws[i : i + most], []) for i in range(n)]
        longest = min(max(map(len, runs)), 2 * int(self.size.max()))
        run = np.full((n, longest + 1), PAD)
        for i, r in enumerate(runs):
            run[i, : min(len(r), longest)] = r[:longest]
        ends = {}
        for i in range(n):
            at = 0
            for j in range(i + 1, min(n, i + most) + 1):
                at += len(ws[j - 1])
                if ws[j - 1] and at <= longest:
                    ends.setdefault(at, []).append((i, j))
        d = np.repeat(self.skips[None], n, 0)
        rows, found = np.arange(len(self.forms)), {}
        for step in range(1, longest + 1):
            c = run[:, step - 1]
            cost = SWAP[np.minimum(c, PAD - 1)][:, self.table]  # start, name, sound
            e = d + SKIP[c][:, None, None]
            np.minimum(e[:, :, 1:], d[:, :, :-1] + cost, out=e[:, :, 1:])
            d = np.minimum.accumulate(e - self.skips, 2) + self.skips
            for i, j in ends.get(step, ()):
                far = d[i, rows, self.size] / np.maximum(self.size, step)
                for k in np.nonzero(far < limit)[0]:
                    key = i, j, self.forms[k][0]
                    if far[k] < found.get(key, 9):
                        found[key] = float(far[k])
        return sorted((x, i, j, m) for (i, j, m), x in found.items())


END = re.compile(r"[.?!][\"')\]]*$")
TITLES = {"dr", "mr", "mrs", "ms", "st", "prof"}


def ascii(name):
    return "".join(
        c
        for c in unicodedata.normalize("NFKD", name.replace("ł", "l").replace("ø", "o"))
        if ord(c) < 128
    )


def whole_words(encode):
    """An everyday-word test from an engine's own tokenizer: it keeps such words in one piece."""
    seen = {}

    def common(word):
        if word not in seen:
            seen[word] = len(encode(" " + word)) == 1
        return seen[word]

    return common


class NamesStep:
    # How far apart the sounds may be, 0 to 1: a capitalized word, the first word of a sentence, a
    # lower-case word, a capitalized everyday word. Then what each extra word and each sound short of six takes off,
    # and how much closer than the next name it must be.
    RULES = dict(
        cap=0.30, first=0.10, low=0.08, usual=0.07, more=0.03, short=0.03, gap=0.03
    )

    def __init__(self, names, common=lambda word: False, rules=None):
        self.write = {ascii(n): n for n in names}  # as compared: as written
        self.book = NameBook({ascii(n): ways for n, ways in names.items()})
        self.listed = {n.lower() for n in names}
        self.common = common
        self.rules = {**self.RULES, **(rules or {})}

    def learn(self, name, *heard):
        """Add what the engine wrote when this name was said."""
        self.write.setdefault(ascii(name), name)
        self.listed.add(name.lower())
        self.book.learn(ascii(name), *heard)

    def _allowed(self, words, i, j, name):
        r = self.rules
        span = [re.sub(r"[^\w']|'s$", "", w) for w in words[i:j]]
        stop = lambda w: END.search(w) and w.strip(".").lower() not in TITLES
        if any(stop(w) or w[-1] in ",;:" for w in words[i : j - 1]):
            return -1.0  # never across a stop
        if not all(span) or any(
            re.match(r"I('|$)", w) or w.lower() in TITLES for w in span
        ):
            return -1.0
        first = i == 0 or stop(words[i - 1])
        capital = [w[0].isupper() for w in span]
        usual = [self.common(w.lower()) or self.common(w) for w in span]
        if not any(capital[first:]):  # nothing but the sentence's own capital
            top = -1.0 if all(usual) else r["first"] if first else r["low"]
        elif all(usual):
            top = r["usual"]
        elif any(u and not c for u, c in zip(usual, capital)):
            top = r["usual"]  # "Machine never" is not a name
        else:
            top = r["cap"]
        return top - r["more"] * (j - i - 1) - r["short"] * max(0, 6 - len(sound(name)))

    def _near(self, words, most=4):
        """Close names around the words that could be one. Everyday words alone never are, so most text costs nothing."""
        ask = [
            i
            for i, w in enumerate(words)
            if (p := re.sub(r"[^\w']|'s$", "", w))
            and (i and p[0].isupper() or not (self.common(p) or self.common(p.lower())))
        ]
        out, reach = (
            [],
            self.rules["cap"] + self.rules["gap"],
        )  # further off never matters
        while ask:
            a = b = ask.pop(0)
            while ask and ask[0] - b < 2 * most:
                b = ask.pop(0)
            a, b = max(0, a - most + 1), min(len(words), b + most)
            out += [
                (d, i + a, j + a, name)
                for d, i, j, name in self.book.spans(" ".join(words[a:b]), reach, most)
            ]
        return sorted(out)

    def matches(self, text):
        words = text.split()
        near = self._near(words)
        good = []
        for d, i, j, name in near:
            if any(
                re.sub(r"'s$", "", w.strip(".,?!;:\"'").lower()) in self.listed
                for w in words[i:j]
            ):
                continue  # already right
            if d > self._allowed(words, i, j, name):
                continue
            rival = min(
                (x[0] for x in near if x[3] != name and x[1] < j and i < x[2]),
                default=1,
            )
            if rival - d < self.rules["gap"]:
                continue
            good.append((d, i, j, name))
        used = []
        for x in good:  # closest first
            if all(x[2] <= u[1] or x[1] >= u[2] for u in used):
                used.append(x)
        return used

    def __call__(self, text):
        words = text.split()
        for d, i, j, name in sorted(self.matches(text), key=lambda x: -x[1]):
            head = re.match(r"^[^\w]*", words[i]).group(0)
            tail = re.search(r"('s)?[^\w]*$", words[j - 1]).group(0)
            words[i:j] = [head + self.write[name] + tail]
        return " ".join(words)
