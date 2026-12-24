"""Compare live runs. usage (openai environment): score_live.py RUNS.jsonl...

Delays count from the last sound. Multiples are against the last faster-whisper row that
waits out the full pause and has the same names setting.
"""
import json
import sys

import jiwer

from whisper.normalizers import EnglishTextNormalizer

sys.stdout.reconfigure(encoding="utf-8")
norm = EnglishTextNormalizer()
rows = [json.loads(x) for p in sys.argv[1:] for x in open(p, encoding="utf-8")]


def wer(row, key):
    refs, hyps = ([norm(x) for x in row[k]] for k in ("refs", key))
    return 100 * jiwer.wer(refs, hyps)


def doubled(row, key):
    """Words written twice in a row more often than the speaker said them twice."""

    def pairs(texts):
        w = [norm(t).split() for t in texts]
        return sum(a == b for t in w for a, b in zip(t, t[1:]))

    return max(0, pairs(row[key]) - pairs(row["refs"]))


def listed(row):
    return row.get("names_list", row["mode"] != "murmur-checked")


for r in rows:
    same = [
        b
        for b in rows
        if b["mode"] == "fw" and b["blocks"] == 0 and listed(b) == listed(r)
    ]
    base = same[-1]["first_ms"] if same else None
    start = f"start {32 * r['blocks']} ms" if r.get("blocks") else "full pause"
    if r["mode"] == "murmur-checked":
        start = f"fade {r['fade']}" + (" above" if r["above_normal"] else "")
    times = "  ".join(
        f"{v:6.0f} ms" + (f" ({b / v:.1f}x)" if base else "")
        for v, b in zip(r["first_ms"], base or r["first_ms"])
    )
    dropped = r.get("early_starts_dropped", r.get("early_texts_dropped", 0))
    print(
        f"{r['mode']:15s}{start:16s}{'list' if listed(r) else 'no list':8s}"
        f" first {times}  WER {wer(r, 'first_texts'):.2f}% then {wer(r, 'hyps'):.2f}%"
        f"  doubled {doubled(r, 'first_texts')}/{doubled(r, 'hyps')}"
        f"  dropped {dropped}  {r['power_mean_w']} W  cpu {r.get('cpu_mean', '?')}%"
    )
