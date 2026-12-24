"""Join two texts that overlap. Needs no speech packages."""
import difflib


def key(word):
    return "".join(c for c in word.lower() if c.isalnum())


def join(before, after, min_run=2):
    """Join two word lists that overlap, or return None if they do not agree."""
    offset = max(0, len(before) - len(after) - 5)
    a, b = [key(w) for w in before[offset:]], [key(w) for w in after]
    m = difflib.SequenceMatcher(None, a, b, autojunk=False).find_longest_match()
    if m.size < min_run:
        return None
    middle = m.size // 2
    return before[: offset + m.a + middle] + after[m.b + middle :]
