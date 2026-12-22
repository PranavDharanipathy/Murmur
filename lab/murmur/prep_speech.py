"""Build tuning and final sets from Mini LibriSpeech dev-clean-2 (human transcripts).

Utterances of one chapter are joined in order into one recording. Speakers never appear in
both sets. Phrases are cut once with Silero VAD so every engine gets identical phrases.

usage: prep_speech.py LibriSpeech/dev-clean-2 OUT_DIR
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
LIMIT = {"tuning": 10 * 60, "final": 20 * 60}
MAX_CHAPTER = 150  # seconds, so that more speakers fit
speakers = sorted(os.listdir(src))
random.Random(0).shuffle(speakers)
sets, name = {"tuning": [], "final": []}, "tuning"
for speaker in speakers:
    if sum(len(i["audio"]) for i in sets[name]) / 16000 >= LIMIT[name]:
        if name == "final":
            break
        name = "final"
    chapter = sorted(os.listdir(os.path.join(src, speaker)))[0]
    trans = glob.glob(os.path.join(src, speaker, chapter, "*.trans.txt"))[0]
    audio, ref = [], []
    for line in open(trans, encoding="utf-8"):
        utt, text = line.strip().split(" ", 1)
        audio.append(decode_audio(os.path.join(src, speaker, chapter, utt + ".flac")))
        ref.append(text)
        if sum(map(len, audio)) / 16000 > MAX_CHAPTER:
            break
    audio = np.concatenate(audio)
    phrases = [(s["start"], s["end"]) for s in get_speech_timestamps(audio, VAD)]
    sets[name].append(
        dict(id=f"{speaker}-{chapter}", audio=audio, ref=" ".join(ref), phrases=phrases)
    )
for name, items in sets.items():
    with open(os.path.join(out, name + ".pkl"), "wb") as f:
        pickle.dump(items, f)
    lengths = [(b - a) / 16000 for i in items for a, b in i["phrases"]]
    print(
        f"{name}: {sum(len(i['audio']) for i in items) / 960000:.1f} min, "
        f"{len(items)} speakers, {sum(len(i['ref'].split()) for i in items)} words, "
        f"{len(lengths)} phrases, median {np.median(lengths):.1f} s, "
        f"max {max(lengths):.1f} s"
    )
