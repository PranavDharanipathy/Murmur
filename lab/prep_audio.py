"""Decode the repo's own clips once to 16 kHz float32, so both engines get identical samples.

usage: prep_audio.py OUT_DIR   (outside the repo)
"""
import os
import sys

import numpy as np

from faster_whisper import WhisperModel, decode_audio

out = sys.argv[1]
root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
clips = {
    "jfk": decode_audio(os.path.join(root, "tests/data/jfk.flac")),
    "physics": decode_audio(os.path.join(root, "tests/data/physicsworks.wav")),
    "french13min": decode_audio(os.path.join(root, "benchmark/benchmark.m4a")),
}
multi = decode_audio(os.path.join(root, "tests/data/multilingual.mp3"))
model = WhisperModel("small", device="cpu", compute_type="int8")
for a in range(0, len(multi) // 16000, 30):
    segs, info = model.transcribe(
        multi[a * 16000 : (a + 30) * 16000], word_timestamps=True
    )
    words = [w for s in segs for w in s.words]
    print(a, info.language, f"{words[0].start:.1f}-{words[-1].end:.1f}")
    print("   ", "".join(w.word for w in words))
if len(sys.argv) > 2:  # end of the English part, in seconds
    clips["mit"] = multi[: int(float(sys.argv[2]) * 16000)]
for name, audio in clips.items():
    np.save(os.path.join(out, name + ".npy"), audio)
    print(f"{name}: {len(audio) / 16000:.1f} s")
