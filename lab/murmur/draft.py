"""The running draft of one phrase, for murmur_live.py. Needs no speech packages.

The engine hears at most WINDOW seconds per pass. When the window moves on, the words so far
are kept and joined with the new ones where both agree. Later passes over the same window
may hear more or fewer words, so they are joined again with the same kept words, instead of
cutting at a fixed place (which doubled words in phrases over 7 s).
"""
import numpy as np

from joining import join, key

RATE = 16000


def stuck(words, longest=8, times=4):
    """True if 1 to 8 words repeat 4 times in a row, as when a model is caught in a loop."""
    w = [key(x) for x in words if key(x)]
    for size in range(1, longest + 1):
        for i in range(len(w) - size * times + 1):
            if w[i : i + size] * times == w[i : i + size * times]:
                return True
    return False


class Draft:
    """The text of one phrase, brought up to date by run(audio so far)."""

    def __init__(self, engine, window_s=7.0, back_s=4.0):
        self.e = engine
        self.window, self.back = int(window_s * RATE), int(back_s * RATE)
        self.start, self.tokens, self.heard = 0, [], 0
        self.head = []  # words that are finished
        self.old = []  # words before the last move that the window may still hear
        self.now = []  # the newest words, joined with `old`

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
            groups = self.words(self.tokens)[0]
            part = (start - self.start) / max(1, self.heard - self.start)
            cut = int(len(groups) * part)
            guess = [t for g in groups[cut:] for t in g]
        clip = audio[start:]
        seconds = len(clip) / RATE
        tokens, _ = e.write(*e.hear(clip), int(16 + 8 * seconds), guess, stop)
        new = self.words(tokens)[1]
        if moving:
            k = max(0, len(self.now) - len(groups) + cut - 6)
            both = join(self.now[k:], new)
            if both is None:
                return self.text(), seconds, e.steps
            # new lists, never changed in place: state() may still hold the old ones
            self.head = self.head + self.now[:k]
            self.old, self.now, self.start = self.now[k:], both, start
        elif self.old:
            self.now = join(self.old, new) or self.now
        else:
            self.now = new
        self.tokens, self.heard = tokens, len(audio)
        return self.text(), seconds, e.steps

    def whole(self, audio):
        """The settled text: the whole phrase in one go, with the draft as the guess."""
        e = self.e
        guess = e.tok.encode(" " + self.text()) if self.old else self.tokens
        cap = int(16 + 8 * len(audio) / RATE)
        tokens, _ = e.write(*e.hear(audio), cap, guess)
        words = self.words(tokens)[1]
        return self.text() if stuck(words) else "".join(words).strip()

    def state(self):
        """What run() changes, to go back to if a pass is dropped."""
        keep = ("start", "head", "old", "now", "tokens", "heard")
        return {k: getattr(self, k) for k in keep}

    def text(self):
        return "".join(self.head + self.now).strip()
