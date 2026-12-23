"""Save each phrase's text, time and confidence for one engine, for offline studies.

usage: collect.py SET.pkl OUT.json murmur|parakeet MODEL BEAM [MARGIN FILL]
"""
import json
import pickle
import sys
import time

import numpy as np

data, out, engine, model, beam = sys.argv[1:6]
with open(data, "rb") as f:
    items = pickle.load(f)
if engine == "murmur":
    from murmur import Murmur

    margin, fill = (sys.argv[6:8] + ["1", "0"])[:2] if len(sys.argv) > 7 else (1, "0")
    mm = Murmur(
        model,
        "cuda",
        "float16",
        margin_s=float(margin),
        fill=fill == "1",
        cpu_threads=12,
    )

    def run(x):
        text, again = mm.clip(x, beam_size=int(beam))
        return text, mm.score, again

else:
    from check_parakeet import recognizer

    rec = recognizer(model, "cuda", 12)

    def run(x):
        s = rec.create_stream()
        s.accept_waveform(16000, np.pad(x, (0, -len(x) % 16000)))
        rec.decode_stream(s)
        return s.result.text, 0.0, False

    for seconds in range(1, 18):
        run(np.zeros(seconds * 16000, np.float32))
rows = []
for i, item in enumerate(items):
    for a, b in item["phrases"]:
        x = item["audio"][a:b]
        run(x) if not rows else None
        t = time.perf_counter()
        text, score, again = run(x)
        ms = 1e3 * (time.perf_counter() - t)
        rows.append(
            dict(item=i, s=len(x) / 16000, text=text, score=score, again=again, ms=ms)
        )
with open(out, "w", encoding="utf-8") as f:
    json.dump(rows, f, ensure_ascii=False)
print(engine, beam, len(rows), "phrases")
