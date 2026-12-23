"""Names and rare words: the list of expected names, and separate scores for them.

A name counts as right only if it is spelled exactly as in the reference, at the right
place. A name from the list that nobody said counts as a false name. The list given to an
engine always contains decoys that never occur, as a real contact list would.
"""
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))


def _load(file):
    with open(os.path.join(HERE, file), encoding="utf-8") as f:
        return json.load(f)


def spoken_names(dataset):
    """Names that occur in a set: tuning, final, names-tuning or names-final."""
    if dataset.startswith("names-"):
        return [row[0] for row in _load("names.json")[dataset[6:]]]
    return [n.capitalize() for n in _load("rare_words.json")[dataset].split()]


def expected_names(dataset):
    return sorted(set(spoken_names(dataset) + _load("names.json")["decoys"]))


def pronunciations(dataset):
    """Pronunciations for the listed names that have one."""
    said = _load("names.json")["said"]
    return {n: said[n] for n in expected_names(dataset) if n in said}


def rare_words(refs, names):
    """Words Whisper's tokenizer has to split, apart from names."""
    from whisper.tokenizer import get_tokenizer

    encode = get_tokenizer(True, num_languages=100).encode
    found = {w for r in refs for w in r.split() if w.isalpha()} - names
    return {w for w in found if len(encode(" " + w)) > 1}


def score(dataset, refs, hyps, norm):
    import jiwer

    names = {norm(n) for n in spoken_names(dataset)}
    listed = names | {norm(n) for n in _load("names.json")["decoys"]}
    rare = rare_words(refs, names)
    count = dict(
        names_right=0, names_total=0, names_false=0, rare_right=0, rare_total=0
    )
    missed = []
    for ref, hyp in zip(refs, hyps):
        r, h = ref.split(), hyp.split()
        right = set()
        if h:
            for part in jiwer.process_words(ref, hyp).alignments[0]:
                if part.type == "equal":
                    right.update(range(part.ref_start_idx, part.ref_end_idx))
        for i, word in enumerate(r):
            for kind, words in (("names", names), ("rare", rare)):
                if word in words:
                    count[kind + "_total"] += 1
                    count[kind + "_right"] += i in right
                    if kind == "names" and i not in right:
                        missed.append(word)
        for name in listed:
            count["names_false"] += max(0, h.count(name) - r.count(name))
    return dict(count, names_missed=sorted(missed))
