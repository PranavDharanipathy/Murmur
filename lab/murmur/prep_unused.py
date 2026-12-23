"""A new final set from speech no round has used: other recordings of the 12 final2 speakers.

The speakers are not new, but their settings were never tuned on, and the audio and words
are. usage: prep_unused.py LibriSpeech/dev-clean-2 SPEECH_DIR
"""
import glob
import os
import pickle
import sys

import numpy as np

from faster_whisper import decode_audio
from faster_whisper.vad import VadOptions, get_speech_timestamps

src, out = sys.argv[1:3]
VAD = VadOptions(
    max_speech_duration_s=15, min_silence_duration_ms=300, speech_pad_ms=200
)
with open(os.path.join(out, "final2.pkl"), "rb") as f:
    seen = {item["id"]: item["ref"] for item in pickle.load(f)}
items = []
for speaker in sorted(i.split("-")[0] for i in seen):
    audio, ref, total = [], [], 0
    for path in sorted(glob.glob(os.path.join(src, speaker, "*", "*.trans.txt"))):
        chapter = os.path.basename(os.path.dirname(path))
        skip = len(seen.get(f"{speaker}-{chapter}", "").split())
        for line in open(path, encoding="utf-8"):
            utt, text = line.strip().split(" ", 1)
            if skip > 0:  # already in final2
                skip -= len(text.split())
                continue
            x = decode_audio(os.path.join(os.path.dirname(path), utt + ".flac"))
            audio.append(x)
            ref.append(text)
            total += len(x) / 16000
    if total < 20:
        continue
    audio = np.concatenate(audio)
    cuts = [(s["start"], s["end"]) for s in get_speech_timestamps(audio, VAD)]
    items.append(dict(id=speaker, audio=audio, ref=" ".join(ref), phrases=cuts))
with open(os.path.join(out, "final3.pkl"), "wb") as f:
    pickle.dump(items, f)
print(
    f"final3: {sum(len(i['audio']) for i in items) / 960000:.1f} min, {len(items)} "
    f"speakers, {sum(len(i['ref'].split()) for i in items)} words, "
    f"{sum(len(i['phrases']) for i in items)} phrases"
)
