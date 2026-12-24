"""Nano as the corrector, live. (openai environment)

usage: live_nano.py SET.pkl COUNT FADE OUT.jsonl [EARLY]
EARLY: quiet blocks of 32 ms before Nano starts, 0 to wait for the full pause.
Plays recordings at normal speed. Afterwards Murmur writes every phrase itself as well, from
the same cuts and with nothing else running, so both settled texts can be compared.
"""
import json
import os
import pickle
import subprocess
import sys
import threading
import time

import numpy as np
import torch

from corrector import CorrectedPath, NanoProcess
from draft import RATE
from live import watch_card
from murmur_checked import Checked
from murmur_live import BLOCK

HERE = os.path.dirname(os.path.abspath(__file__))
MODELS = os.path.join(HERE, "..", "..", "..", "models")


def card_memory(stop, log):
    """Graphics memory in use by everything, every 0.2 s."""
    query = ["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"]
    p = subprocess.Popen(query + ["-lms", "200"], stdout=subprocess.PIPE, text=True)
    for line in p.stdout:
        if line.strip().isdigit():
            log.append(int(line))
        if stop.is_set():
            break
    p.kill()


def stats(values):
    """Typical, slowest 5% and the single slowest."""
    if not values:
        return None
    return [round(float(np.percentile(values, q)), 1) for q in (50, 95, 100)]


def main():
    path, count, fade, out = sys.argv[1:5]
    early = int(sys.argv[5]) if len(sys.argv) > 5 else 0
    with open(path, "rb") as f:
        items = pickle.load(f)[: int(count)]
    with open(path[:-4] + "-marks.pkl", "rb") as f:
        marks = pickle.load(f)
    memory, card, stop = [], [], threading.Event()
    watchers = [
        threading.Thread(target=card_memory, args=(stop, memory)),
        threading.Thread(target=watch_card, args=(stop, card)),
    ]
    for w in watchers:
        w.start()
    time.sleep(1)
    before = memory[-1] if memory else 0
    nano = None
    try:
        model = os.path.join(MODELS, "acft-turbo-openai.pt")
        engine = Checked(
            model, device="cuda", dtype=torch.float16, margin_s=1.0, fill=False
        )
        warm = max((i["audio"] for i in items), key=len)
        for s in (1, 2, 3, 4, 5, 6, 7, 10, 15):
            engine.write(*engine.hear(warm[: s * RATE]), 40)
        nano = NanoProcess(os.path.join(MODELS, "nano"))
        total = int(torch.cuda.get_device_properties(0).total_memory / 2**20)
        print(f"both loaded: {memory[-1]} of {total} MB in use", flush=True)
        live = CorrectedPath(engine, nano, early=early, fade=float(fade))
        card.clear()
        began, hyps, firsts, own, ends = time.perf_counter(), [], [], [], []
        for item, speech in zip(items, marks):
            x = np.concatenate([item["audio"], np.zeros(RATE, np.float32)])
            start = time.perf_counter()
            for i in range(len(x) // BLOCK):
                due = start + (i + 1) * BLOCK / RATE
                time.sleep(max(0, due - time.perf_counter()))
                block = x[i * BLOCK : (i + 1) * BLOCK]
                live.feed(block, float(speech[i]), time.perf_counter())
            time.sleep(2.0)
            ends.append(len(live.done))
        lasted = time.perf_counter() - began
        live.close()
        phrases = live.done
        peak = max(memory)
        cpu = round(float(np.mean([c[4] for c in card])))
    finally:
        stop.set()
        for w in watchers:
            w.join()
        if nano:
            nano.close()
    whole_ms = []
    for p in phrases:  # Murmur's own settled text, from the same cuts
        t = time.perf_counter()
        p["own"] = p["draft"].whole(p["cut_sound"])
        whole_ms.append(1e3 * (time.perf_counter() - t))
        shown = [e for e in p["events"] if e[0] in ("first", "late")]
        p["first"] = shown[-1] if shown else p["settled"]
    for a, b in zip([0] + ends, ends):
        part = phrases[a:b]
        hyps.append([p["settled"][1] for p in part])
        own.append([p["own"] for p in part])
        firsts.append([p["first"][1] for p in part])
    row = dict(
        mode="murmur-checked",
        corrector="nano",
        nano_early_blocks=early,
        nano_runs=live.asked,
        nano_wasted=live.wasted,
        fade=float(fade),
        above_normal=False,
        set=os.path.basename(path)[:-4],
        phrases=len(phrases),
        first_ms=stats([p["first"][2] for p in phrases]),
        settled_ms=stats([p["settled"][2] for p in phrases]),
        nano_ms=stats([p["settled"][3]["nano_ms"] for p in phrases]),
        murmur_whole_ms=stats(whole_ms),
        kept_murmurs_text=sum(p["settled"][3]["source"] == "murmur" for p in phrases),
        shown_by_deadline=sum(p["first"][0] == "late" for p in phrases),
        early_texts_dropped=live.resumed,
        ms_per_pass=round(1e3 * live.work_s / max(1, live.passes), 1),
        work_share=round(live.work_s / lasted, 3),
        power_mean_w=round(float(np.mean([c[3] for c in card])), 1),
        cpu_mean=cpu,
        card_before_mb=before,
        card_peak_mb=peak,
        refs=[i["ref"] for i in items],
        first_texts=[" ".join(t) for t in firsts],
        hyps=[" ".join(t) for t in hyps],
        own_texts=[" ".join(t) for t in own],
        by_phrase=[
            dict(
                own=p["own"],
                nano=p["nano"],
                settled=p["settled"][1],
                first_ms=round(p["first"][2], 1),
                settled_ms=round(p["settled"][2], 1),
                seconds=round(p["settled"][3]["seconds"], 2),
            )
            for p in phrases
        ],
    )
    with open(out, "a", encoding="utf-8") as f:
        f.write(json.dumps(row, ensure_ascii=False) + "\n")
    skip = ("refs", "hyps", "first_texts", "own_texts", "by_phrase")
    print({k: v for k, v in row.items() if k not in skip})


if __name__ == "__main__":
    main()
