"""Save the speech detector's output for every 32 ms block of a set, for replays in the
PyTorch environment, which has no speech detector. usage: prep_speech_marks.py SET.pkl"""
import pickle
import sys

import numpy as np

from live import BLOCK, RATE, SpeechDetector

path = sys.argv[1]
with open(path, "rb") as f:
    items = pickle.load(f)
marks, detect = [], SpeechDetector()
for item in items:  # one second of silence follows each recording, as in the replays
    x = np.concatenate([item["audio"], np.zeros(RATE, np.float32)])
    blocks = x[: len(x) // BLOCK * BLOCK].reshape(-1, BLOCK)
    marks.append(np.array([detect(b) for b in blocks], np.float32))
with open(path[:-4] + "-marks.pkl", "wb") as f:
    pickle.dump(marks, f)
print(path, len(marks), "recordings,", sum(map(len, marks)), "blocks")
