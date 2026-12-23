"""Where does the time go for one phrase? usage: profile_clip.py MODEL PRECISION MARGIN"""
import os
import pickle
import sys
import time

import ctranslate2
import numpy as np

from murmur import Murmur

here = os.path.dirname(os.path.abspath(__file__))
path = os.path.join(here, "..", "..", "..", "speech", "tuning.pkl")
with open(path, "rb") as f:
    items = pickle.load(f)
clips = [i["audio"][a:b] for i in items for a, b in i["phrases"]]
model, precision, margin = sys.argv[1], sys.argv[2], float(sys.argv[3])
mm = Murmur(model, "cuda", precision, margin_s=margin, fill=False, cpu_threads=12)
for c in clips[:5]:
    mm.clip(c)
rows = []
tok, suppress, prompt = mm._tokenizer("en")
for c in clips:
    t0 = time.perf_counter()
    mel = mm.w.feature_extractor(c)[:, : len(c) // 160]
    t1 = time.perf_counter()
    frames = min(3000, (len(c) // 160 + int(margin * 100) + 1) // 2 * 2)
    x = np.full((1, mel.shape[0], frames), mel.min(), np.float32)
    x[0, :, : mel.shape[1]] = mel
    enc = mm.w.model.encode(ctranslate2.StorageView.from_array(x))
    ctranslate2.StorageView.from_array(np.zeros(1, np.float32))
    t2 = time.perf_counter()
    r = mm.w.model.generate(
        enc, [prompt], beam_size=1, suppress_tokens=suppress, max_length=448
    )[0]
    t3 = time.perf_counter()
    n = len(r.sequences_ids[0])
    rows.append((len(c) / 16000, 1e3 * (t1 - t0), 1e3 * (t2 - t1), 1e3 * (t3 - t2), n))
r = np.array(rows)
print("phrase length  count  mel ms  encoder ms  text ms  tokens  text ms per token")
for lo, hi in ((0, 2), (2, 4), (4, 7), (7, 10), (10, 15)):
    s = r[(r[:, 0] >= lo) & (r[:, 0] < hi)]
    if len(s):
        m = np.median(s, axis=0)
        print(
            f"{lo:2d}-{hi:2d} s {len(s):10d} {m[1]:9.1f} {m[2]:9.1f} {m[3]:10.1f} "
            f"{m[4]:7.0f} {np.median(s[:, 3] / (s[:, 4] + 1)):10.2f}"
        )
