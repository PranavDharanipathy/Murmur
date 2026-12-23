"""Can Murmur's confidence pick the phrases worth a second opinion? (openai environment)

usage: study_doubt.py SET.pkl MURMUR.json PARAKEET.json
Phrases below a confidence limit take Parakeet's text and pay both delays. "Oracle" sends
exactly the phrases where Parakeet is better, which no real rule can beat.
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
m, p = (json.load(open(x, encoding="utf-8")) for x in sys.argv[2:4])


def errors(use, only=None):
    total = 0
    for i, ref in enumerate(refs):
        if only is None or i == only:
            hyp = " ".join(
                (p if u else m)[k]["text"] for k, u in use if m[k]["item"] == i
            )
            o = jiwer.process_words(ref, norm(hyp))
            total += o.substitutions + o.deletions + o.insertions
    return total


n, words = len(m), sum(len(r.split()) for r in refs)
none = [(k, False) for k in range(n)]
base = errors(none)
gain = []
for k in range(n):
    if norm(m[k]["text"]) == norm(p[k]["text"]):
        gain.append(0)
        continue
    item = m[k]["item"]
    swapped = [(j, j == k) for j in range(n)]
    gain.append(errors(none, item) - errors(swapped, item))
gain = np.array(gain)
score = np.array([r["score"] for r in m])
ms, pms = np.array([r["ms"] for r in m]), np.array([r["ms"] for r in p])


def show(label, pick):
    e = errors([(k, bool(pick[k])) for k in range(n)])
    d = ms + pick * pms
    print(
        f"{label:26s} sent {pick.mean():5.1%}  errors {e:3d} = {100 * e / words:.2f}%  "
        f"median {np.median(d):5.1f}  slowest 5% {np.percentile(d, 95):5.1f} ms"
    )


differ = sum(norm(a["text"]) != norm(b["text"]) for a, b in zip(m, p))
print(
    f"{n} phrases, {words} words, texts differ on {differ}; Parakeet better on "
    f"{(gain > 0).sum()}, worse on {(gain < 0).sum()}"
)
show("Murmur alone", np.zeros(n, bool))
show("Parakeet for all", np.ones(n, bool))
show("oracle", gain > 0)
order = np.argsort(score)
for share in (0.03, 0.05, 0.1, 0.2, 0.3, 0.5):
    pick = np.zeros(n, bool)
    pick[order[: round(share * n)]] = True
    show(f"least confident {share:.0%}", pick)
rank = np.empty(n)
rank[order] = np.arange(n) / n
print(
    "confidence rank of phrases Parakeet fixes (0 = least confident):",
    sorted(np.round(rank[gain > 0], 2).tolist()),
)
