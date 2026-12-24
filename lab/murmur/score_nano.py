"""What the corrector fixed and broke. usage (openai environment): score_nano.py NANO.jsonl
FASTER_WHISPER.jsonl"""
import json
import sys

import jiwer

from names import score
from whisper.normalizers import EnglishTextNormalizer

sys.stdout.reconfigure(encoding="utf-8")
norm = EnglishTextNormalizer()


def read(path):
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f]


def check(refs, hyps):
    """(wrong words, which reference words are right, words added) for a set of texts."""
    wrong, right, added = 0, set(), 0
    for n, (r, h) in enumerate(zip(refs, hyps)):
        o = jiwer.process_words(r, h)
        wrong += o.substitutions + o.deletions + o.insertions
        added += o.insertions
        for part in o.alignments[0]:
            if part.type == "equal":
                right |= {(n, i) for i in range(part.ref_start_idx, part.ref_end_idx)}
    return wrong, right, added


row = read(sys.argv[1])[-1]
fw = [r for r in read(sys.argv[2]) if r["mode"] == "fw"]
refs = [norm(x) for x in row["refs"]]
words = sum(len(r.split()) for r in refs)
texts = dict(
    zip(
        ("Murmur's first text", "Murmur alone, settled", "Murmur with Nano, settled"),
        (row["first_texts"], row["own_texts"], row["hyps"]),
    )
)
for i, r in enumerate(fw):
    texts[f"faster-whisper, run {i + 1}"] = r["hyps"]
found = {}
for name, hyps in texts.items():
    hyps = [norm(x) for x in hyps]
    found[name] = check(refs, hyps)
    n = score(row["set"], refs, hyps, norm)
    print(
        f"{name:28s} {found[name][0]:3d} wrong of {words} = "
        f"{100 * found[name][0] / words:.2f}%  names {n['names_right']}/{n['names_total']}"
        f"  false names {n['names_false']}"
    )
own, nano = found["Murmur alone, settled"], found["Murmur with Nano, settled"]
pairs = [(norm(p["own"]), norm(p["settled"])) for p in row["by_phrase"]]
changed = [(a, b) for a, b in pairs if a != b]
edits = 0
for a, b in changed:
    if a and b:
        o = jiwer.process_words(a, b)
        edits += o.substitutions + o.deletions + o.insertions
    else:
        edits += len((a or b).split())
print(f"Nano changed {len(changed)} of {len(pairs)} phrases, {edits} words")
print(
    f"words of the speaker: {len(nano[1] - own[1])} fixed, {len(own[1] - nano[1])} newly "
    f"wrong; extra words: {own[2]} before, {nano[2]} after"
)
for a, b in changed:
    print("  ", a, "\n     ->", b)
