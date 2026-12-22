"""Language detection and transcript per clip. usage: detect.py MODEL AUDIO..."""
import os
import sys

from faster_whisper import WhisperModel

sys.stdout.reconfigure(encoding="utf-8")
model = WhisperModel(sys.argv[1], device="cpu", compute_type="float32")
for path in sys.argv[2:]:
    segs, info = model.transcribe(path, temperature=0.0)
    text = "".join(s.text for s in segs)
    print(
        f"{sys.argv[1]:5s} {os.path.basename(path):18s} {info.language} "
        f"p={info.language_probability:.3f} {text[:150]}"
    )
