"""Names test, sentence by sentence. usage: show_names.py SET [names=1]"""
import json
import os
import pickle
import sys

sys.stdout.reconfigure(encoding="utf-8")
here = os.path.dirname(os.path.abspath(__file__))
dataset = sys.argv[1]
path = os.path.join(here, "..", "..", "..", "speech", dataset + ".pkl")
with open(path, "rb") as f:
    items = pickle.load(f)
rows = [json.loads(x) for x in open(os.path.join(here, "../results/names.jsonl"))]
rows = [r for r in rows if r["set"] == dataset]
for n, item in enumerate(items):
    print(f"{item['kind']:9s} {item['id'][:5]} REF {item['ref']}")
    for r in rows:
        print(
            f"      {r['engine']:9s} b{r['beam']} {r['options'][-7:]:8s}{r['hyps'][n]}"
        )
