"""Joining windows in phrases over 7 s, with a stand-in model that hears numbered words."""
import random

import draft as draft_module
import numpy as np
import pytest

from draft import RATE, stuck

WORD = int(0.4 * RATE)  # every word lasts 0.4 s
NAMES = [a + b for a in "bdfgklmnprstvz" for b in ("ab", "ek", "im", "ot", "ul")]


class Tok:
    eot = 999

    def split_to_word_tokens(self, tokens):
        groups = [[t] for t in tokens]
        return [self.decode(g) for g in groups], groups

    def decode(self, tokens):
        return "".join(" " + NAMES[t] for t in tokens if t != self.eot)

    def encode(self, text):
        return [NAMES.index(w) for w in text.split()]


class Engine:
    """Writes the words in the sound. `slips` makes a pass hear more or fewer of them."""

    def __init__(self, slips=0):
        self.tok, self.steps, self.slips = Tok(), 1, slips
        self.rng, self.loop = random.Random(slips), False
        self.longest = 0

    def hear(self, audio):
        self.longest = max(self.longest, len(audio) / RATE)
        ids = np.round(audio[:: RATE // 100] * 100).astype(int) - 1
        out = [int(i) for k, i in enumerate(ids) if k == 0 or i != ids[k - 1]]
        return out, None

    def write(self, memory, bias, cap, guess=(), stop=None):
        out = list(memory)
        if self.loop:
            return (out[:3] * 9)[:cap], 0.0
        for _ in range(self.rng.randint(0, self.slips)):
            k = self.rng.randrange(min(4, len(out)))  # near the start of the window
            if self.rng.random() < 0.5 and len(out) > 6:
                out.pop(k)
            else:
                near = out[max(0, k - 1) : k + 1]  # never a double of its own making
                extra = [i for i in range(len(NAMES)) if i not in near]
                out.insert(k, self.rng.choice(extra))
        return out, 0.0


def speech(count):
    return np.concatenate(
        [np.full(WORD, (i + 1) / 100, np.float32) for i in range(count)]
    )


def talk(engine, count, make=draft_module.Draft, every_s=0.2):
    """Play a phrase of COUNT words with a pass every 0.2 s. Returns the draft."""
    d, sound = make(engine), speech(count)
    for end in range(int(0.4 * RATE), len(sound) + 1, int(every_s * RATE)):
        d.run(sound[:end])
    d.run(sound, may_move=False)
    return d


@pytest.mark.parametrize("count", [10, 17, 18, 25, 37])  # 4 to 15 s
def test_long_phrases_come_out_whole(count):
    engine = Engine()
    assert talk(engine, count).text().split() == NAMES[:count]
    assert engine.longest < 7.5


@pytest.mark.parametrize("seed", range(300))
def test_no_doubled_words_when_passes_hear_more_or_fewer(seed):
    engine = Engine(slips=2)
    engine.rng = random.Random(seed)
    words = talk(engine, 37).text().split()
    assert not [a for a, b in zip(words, words[1:]) if a == b]
    right = [w for w in words if w in NAMES[:37]]
    assert (
        len(set(NAMES[:37]) - set(words)) <= 4
    )  # slips are few, joins lose nothing else
    assert len(right) <= 37 + 6


def test_dropping_a_pass_leaves_no_trace():
    engine, sound = Engine(), speech(37)
    d = draft_module.Draft(engine)
    for end in range(int(0.4 * RATE), int(12 * RATE), int(0.2 * RATE)):
        d.run(sound[:end])
        before, text = d.state(), d.text()
        d.run(sound[: end + 3 * RATE])  # may move the window
        vars(d).update(before)
        assert d.text() == text


def test_whole_writes_the_phrase_in_one_go():
    engine = Engine()
    d = talk(engine, 30)
    assert d.whole(speech(30)).split() == NAMES[:30]
    assert engine.longest == 12.0


def test_whole_falls_back_to_the_draft_when_the_model_loops():
    engine = Engine()
    d = talk(engine, 30)
    engine.loop = True
    assert d.whole(speech(30)) == d.text()


def test_stuck():
    assert stuck("no no no no".split())
    assert stuck("and then I and then I and then I and then I went".split())
    assert not stuck("no no no".split())
    assert not stuck("the cat sat on the mat and the dog sat on the cat".split())
