"""A fresh final set from the 12 speakers that rounds 1 to 7 never used.

usage: prep_fresh.py LibriSpeech/dev-clean-2 SPEECH_DIR
Writes final2.pkl (all fresh speakers) and tuning2.pkl (the 14 used ones, for choosing
settings). Same method as prep_speech.py: utterances of one chapter joined in order, phrases
cut once with Silero VAD.
"""
import glob
import os
import pickle
import random
import sys

import numpy as np

from faster_whisper import decode_audio
from faster_whisper.vad import VadOptions, get_speech_timestamps

src, out = sys.argv[1:3]
VAD = VadOptions(
    max_speech_duration_s=15, min_silence_duration_ms=300, speech_pad_ms=200
)
used, old_items = set(), []
for old in ("tuning", "final"):
    with open(os.path.join(out, old + ".pkl"), "rb") as f:
        old_items += pickle.load(f)
used = {item["id"].split("-")[0] for item in old_items}
with open(os.path.join(out, "tuning2.pkl"), "wb") as f:
    pickle.dump(old_items, f)
speakers = sorted(set(os.listdir(src)) - used)
random.Random(1).shuffle(speakers)
split = {"final2": speakers}
print(f"{len(used)} speakers already used, {len(speakers)} fresh")
for name, people in split.items():
    items = []
    for speaker in people:
        chapter = sorted(os.listdir(os.path.join(src, speaker)))[0]
        folder = os.path.join(src, speaker, chapter)
        audio, ref = [], []
        for line in open(glob.glob(folder + "/*.trans.txt")[0], encoding="utf-8"):
            utt, text = line.strip().split(" ", 1)
            audio.append(decode_audio(os.path.join(folder, utt + ".flac")))
            ref.append(text)
            if sum(map(len, audio)) / 16000 > 150:
                break
        audio = np.concatenate(audio)
        cuts = [(s["start"], s["end"]) for s in get_speech_timestamps(audio, VAD)]
        items.append(
            dict(
                id=f"{speaker}-{chapter}", audio=audio, ref=" ".join(ref), phrases=cuts
            )
        )
    with open(os.path.join(out, name + ".pkl"), "wb") as f:
        pickle.dump(items, f)
    print(
        f"{name}: {sum(len(i['audio']) for i in items) / 960000:.1f} min, {len(items)} "
        f"speakers, {sum(len(i['ref'].split()) for i in items)} words, "
        f"{sum(len(i['phrases']) for i in items)} phrases"
    )
