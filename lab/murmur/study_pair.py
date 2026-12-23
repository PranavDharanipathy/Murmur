"""Compare models phrase by phrase, and two models together. (openai environment)

usage: study_pair.py SET.pkl NAME=RUN.json ...   the first run is the main model
For each other run: take the more confident of the two texts wherever they differ. Both
models must run for every phrase, so their times add up.
"""
import json
import pickle
import sys

import jiwer
import numpy as np

from whisper.normalizers import EnglishTextNormalizer

norm = EnglishTextNormalizer()
with open(sys.argv[1], "rb") as f:
    refs = [norm(i["ref"]) for i in pickle.load(f)]
words = sum(len(r.split()) for r in refs)
runs = {}
for arg in sys.argv[2:]:
    name, path = arg.split("=")
    with open(path, encoding="utf-8") as f:
        runs[name] = json.load(f)


def report(label, texts, ms, note=""):
    wrong = 0
    for i, ref in enumerate(refs):
        hyp = " ".join(t for t, r in zip(texts, main) if r["item"] == i)
        o = jiwer.process_words(ref, norm(hyp))
        wrong += o.substitutions + o.deletions + o.insertions
    print(
        f"{label:34s} errors {wrong:3d} = {100 * wrong / words:.2f}%  "
        f"median {np.median(ms):5.1f}  slowest 5% {np.percentile(ms, 95):5.1f} ms {note}"
    )


main_name, main = next(iter(runs.items()))
print(f"{len(main)} phrases, {words} words")
for name, run in runs.items():
    again = sum(r["again"] for r in run)
    report(name, [r["text"] for r in run], [r["ms"] for r in run], f"redone {again}")
for name, run in runs.items():
    if run is main:
        continue
    both = [a["ms"] + b["ms"] for a, b in zip(main, run)]
    differ = [norm(a["text"]) != norm(b["text"]) for a, b in zip(main, run)]
    pick = [(a if a["score"] >= b["score"] else b)["text"] for a, b in zip(main, run)]
    report(f"{main_name} or {name}, surer one", pick, both, f"differ {sum(differ)}")
