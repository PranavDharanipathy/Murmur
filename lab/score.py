"""Summarize bench_all.py output. Run with the openai-whisper environment.

usage: score.py RESULTS.jsonl
WER uses OpenAI's English normalizer. Known texts: JFK's quote and the MIT license as read
aloud (the reader skips '(the "Software")'). For clips with no known text, the difference
from openai-whisper on the same device is shown instead: that is agreement, not accuracy.
"""
import json
import statistics
import sys

import jiwer

from whisper.normalizers import BasicTextNormalizer, EnglishTextNormalizer

REFS = {
    "jfk": "And so my fellow Americans, ask not what your country can do for you, "
    "ask what you can do for your country.",
    "mit": "Permission is hereby granted, free of charge, to any person obtaining a copy "
    "of this software and associated documentation files, to deal in the Software without "
    "restriction, including without limitation the rights to use, copy, modify, merge, "
    "publish, distribute, sublicense, and/or sell copies of the Software, and to permit "
    "persons to whom the Software is furnished to do so, subject to the following "
    "conditions: The above copyright notice and this permission notice shall be included "
    "in all copies or substantial portions of the Software.",
}
sys.stdout.reconfigure(encoding="utf-8")
rows = [json.loads(x) for x in open(sys.argv[1], encoding="utf-8")]
base = {(r["model"], r["device"]): r for r in rows if r["engine"] == "openai"}
english, basic = EnglishTextNormalizer(), BasicTextNormalizer()
print(
    "| engine | model | device | precision | clip | median s | min-max s | x real time "
    "| speedup vs openai | WER | differs from openai | RAM MB | GPU MB |"
)
print("|" + "---|" * 13)
for r in rows:
    b = base.get((r["model"], r["device"]))
    for clip, run in r["runs"].items():
        norm = basic if clip.startswith("french") else english
        t = statistics.median(run["times"])
        speed = wer = diff = "-"
        if clip in REFS:
            wer = f"{100 * jiwer.wer(norm(REFS[clip]), norm(run['text'])):.1f}%"
        if b and clip in b["runs"]:
            speed = f"{statistics.median(b['runs'][clip]['times']) / t:.1f}x"
            if r is not b:
                ref = norm(b["runs"][clip]["text"])
                diff = f"{100 * jiwer.wer(ref, norm(run['text'])):.1f}%"
        print(
            f"| {r['engine']} | {r['model']} | {r['device']} | {r['precision']} | {clip} "
            f"| {t:.2f} | {min(run['times']):.2f}-{max(run['times']):.2f} "
            f"| {run['audio_s'] / t:.0f} | {speed} | {wer} | {diff} "
            f"| {r['ram_peak_mb']} | {r.get('gpu_peak_delta_mb', '-')} |"
        )
