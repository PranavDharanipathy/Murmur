"""Does the batched pipeline split each chunk's words by that chunk's own language?

usage: repro_word_split.py MODEL DEVICE COMPUTE_TYPE
"""
import os
import sys

import numpy as np

from faster_whisper import BatchedInferencePipeline, WhisperModel, decode_audio

sys.stdout.reconfigure(encoding="utf-8")
size, device, ctype = sys.argv[1:4]
data = os.path.join(os.path.dirname(__file__), "..", "tests", "data")
en = decode_audio(os.path.join(data, "jfk.flac"))
ja = decode_audio(os.path.join(data, "hotwords.mp3"))
model = WhisperModel(size, device=device, compute_type=ctype)
pipe = BatchedInferencePipeline(model)
secs = [round(len(a) / 16000, 2) for a in (en, ja)]
print(f"model={size} {device}/{ctype}  jfk={secs[0]}s hotwords={secs[1]}s")
for name, a in (("jfk", en), ("hotwords", ja)):
    lang, p, _ = model.detect_language(a)
    print(f"  detect_language({name}) = {lang} p={p:.3f}")


def show(title, segments):
    print(f"\n== {title}")
    for s in segments:
        w = [x.word for x in s.words]
        longest = max(w, key=len) if w else ""
        print(
            f"  [{s.start:.2f}-{s.end:.2f}] {len(w)} words, longest {len(longest)} chars"
        )
        print(
            "    " + " | ".join(f"{x.word}<{x.start:.2f}-{x.end:.2f}>" for x in s.words)
        )


def joined(first, second):
    audio = np.concatenate([first, second])
    cut, end = len(first) / 16000, len(audio) / 16000
    return audio, [{"start": 0.0, "end": cut}, {"start": cut, "end": end}]


for title, pair in (
    ("English then Japanese", (en, ja)),
    ("Japanese then English", (ja, en)),
):
    audio, clips = joined(*pair)
    segs, info = pipe.transcribe(
        audio, multilingual=True, word_timestamps=True, clip_timestamps=clips
    )
    show(f"BATCHED {title} (info.language={info.language})", segs)

segs, _ = pipe.transcribe(ja, language="ja", word_timestamps=True, vad_filter=False)
show("CONTROL batched, Japanese alone, language='ja'", segs)
segs, _ = model.transcribe(ja, multilingual=True, word_timestamps=True)
show("CONTROL sequential, Japanese alone, multilingual=True", segs)
