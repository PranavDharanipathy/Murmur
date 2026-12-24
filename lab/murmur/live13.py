"""Round 13, live: the checked draft at real speed. (openai environment)

usage: live13.py SET.pkl COUNT FADE OUT.jsonl [above]
Needs SET-marks.pkl from prep_speech_marks.py. FADE 0 turns the fade start off. "above"
raises this process one step over normal priority.
"""
import json
import os
import pickle
import sys
import threading
import time

import numpy as np
import torch

from draft import RATE
from live import watch_card
from murmur_checked import Checked
from murmur_live import BLOCK, LivePath, above_normal

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = os.path.join(HERE, "..", "..", "..", "models", "acft-turbo-openai.pt")


def main():
    path, count, fade, out = sys.argv[1:5]
    with open(path, "rb") as f:
        items = pickle.load(f)[: int(count)]
    with open(path[:-4] + "-marks.pkl", "rb") as f:
        marks = pickle.load(f)
    raised = above_normal() if "above" in sys.argv[5:] else False
    engine = Checked(
        MODEL, device="cuda", dtype=torch.float16, margin_s=1.0, fill=False
    )
    warm = max((i["audio"] for i in items), key=len)
    for s in (1, 2, 3, 4, 5, 6, 7, 10, 15):
        engine.write(*engine.hear(warm[: s * RATE]), 40)
    shown, phrases, hyps, firsts = [], [], [], []

    def show(kind, text, ms, info):
        shown.append((kind, text, ms, info))
        if kind == "settled":  # the phrase is over: keep the last text shown before it
            early = [s for s in shown[:-1] if s[0] in ("first", "late")]
            fixed = [s for s in shown[:-1] if s[0] == "fixed"]
            first = early[-1] if early else None
            # a fix belongs to the text it followed, not to one dropped before
            after = first and [s for s in fixed if shown.index(s) > shown.index(first)]
            phrases.append(
                dict(first=first, fixed=after[-1] if after else None, settled=shown[-1])
            )
            shown.clear()

    live = LivePath(engine, show, fade=float(fade))
    card, stop = [], threading.Event()
    watcher = threading.Thread(target=watch_card, args=(stop, card))
    watcher.start()
    began = time.perf_counter()
    for item, speech in zip(items, marks):
        done = len(phrases)
        x = np.concatenate([item["audio"], np.zeros(RATE, np.float32)])
        start = time.perf_counter()
        for i in range(len(x) // BLOCK):
            due = start + (i + 1) * BLOCK / RATE
            time.sleep(max(0, due - time.perf_counter()))
            block = x[i * BLOCK : (i + 1) * BLOCK]
            live.feed(block, float(speech[i]), time.perf_counter())
        time.sleep(1.0)
        now = phrases[done:]
        hyps.append(" ".join(p["settled"][1] for p in now))
        firsts.append(" ".join((p["first"] or p["settled"])[1] for p in now))
    lasted = time.perf_counter() - began
    live.close()
    stop.set()
    watcher.join()

    def stats(values):
        """Typical, slowest 5% and the single slowest."""
        if not values:
            return None
        return [round(float(np.percentile(values, q)), 1) for q in (50, 95, 100)]

    first = [p["first"] or p["settled"] for p in phrases]
    row = dict(
        mode="murmur-checked",
        fade=float(fade),
        above_normal=raised,
        set=os.path.basename(path)[:-4],
        phrases=len(phrases),
        ms_per_pass=round(1e3 * live.work_s / max(1, live.passes + len(phrases)), 1),
        first_ms=stats([f[2] for f in first]),
        after_noticed_ms=stats(
            [f[3]["after_noticed_ms"] for f in first if "after_noticed_ms" in f[3]]
        ),
        settled_ms=stats([p["settled"][2] for p in phrases]),
        no_early_text=sum(p["first"] is None for p in phrases),
        shown_by_deadline=sum(
            bool(p["first"]) and p["first"][0] == "late" for p in phrases
        ),
        late_ms=stats([f[2] for f in first if f[0] == "late"]),
        fixed=sum(p["fixed"] is not None for p in phrases),
        fixed_ms=stats([p["fixed"][2] for p in phrases if p["fixed"]]),
        work_after_pause_ms=stats(
            [f[3]["work_ms"] for f in first if f[0] == "first" and "work_ms" in f[3]]
        ),
        settle_work_ms=stats([p["settled"][3]["work_ms"] for p in phrases]),
        text_changed=sum(f[1] != p["settled"][1] for f, p in zip(first, phrases)),
        early_texts_dropped=live.resumed,
        passes=live.passes,
        work_share=round(live.work_s / lasted, 3),
        power_mean_w=round(float(np.mean([c[3] for c in card])), 1),
        cpu_mean=round(float(np.mean([c[4] for c in card]))),
        gpu_peak_mb=round(torch.cuda.max_memory_reserved() / 2**20),
        refs=[i["ref"] for i in items],
        first_texts=firsts,
        hyps=hyps,
        detail=[
            dict(kind=f[0], first_ms=round(f[2], 1), seconds=p["settled"][3]["seconds"])
            for f, p in zip(first, phrases)
        ],
    )
    with open(out, "a", encoding="utf-8") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")
    skip = ("refs", "hyps", "first_texts", "detail")
    print({k: v for k, v in row.items() if k not in skip})


if __name__ == "__main__":
    main()
