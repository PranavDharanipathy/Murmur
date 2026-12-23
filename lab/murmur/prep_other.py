"""New speakers from LibriSpeech dev-other, the harder half of its development speech.

All 33 speakers, about 55 s each, one chapter per speaker. None were used before.
usage: prep_other.py LibriSpeech/dev-other SPEECH_DIR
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
items = []
for speaker in sorted(os.listdir(src)):
    folder = os.path.join(
        src, speaker, sorted(os.listdir(os.path.join(src, speaker)))[0]
    )
    audio, ref = [], []
    for line in open(glob.glob(folder + "/*.trans.txt")[0], encoding="utf-8"):
        utt, text = line.strip().split(" ", 1)
        audio.append(decode_audio(os.path.join(folder, utt + ".flac")))
        ref.append(text)
        if sum(map(len, audio)) / 16000 > 45:
            break
    audio = np.concatenate(audio)
    cuts = [(s["start"], s["end"]) for s in get_speech_timestamps(audio, VAD)]
    items.append(dict(id=speaker, audio=audio, ref=" ".join(ref), phrases=cuts))
with open(os.path.join(out, "other.pkl"), "wb") as f:
    pickle.dump(items, f)
print(
    f"other: {sum(len(i['audio']) for i in items) / 960000:.1f} min, {len(items)} "
    f"speakers, {sum(len(i['ref'].split()) for i in items)} words, "
    f"{sum(len(i['phrases']) for i in items)} phrases"
)
