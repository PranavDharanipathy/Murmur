"""Unscripted speech: the question-and-answer part of six Earnings22 calls.

Earnings22 (Rev, transcripts CC BY-SA 4.0) is real company calls with many accents. Opening
remarks are often read aloud, so each excerpt starts after the first question is invited.
Excerpts begin and end in gaps between words, using the word times in the transcripts.
Audio and texts stay on this PC and are not committed.

usage: prep_unscripted.py EARNINGS_DIR SPEECH_DIR   (EARNINGS_DIR has ID.mp3 and ID.nlp)
"""
import csv
import glob
import os
import pickle
import re
import sys

from faster_whisper import decode_audio
from faster_whisper.vad import VadOptions, get_speech_timestamps

src, out = sys.argv[1:3]
MINUTES = 5
VAD = VadOptions(
    max_speech_duration_s=15, min_silence_duration_ms=300, speech_pad_ms=200
)
items = []
for path in sorted(glob.glob(os.path.join(src, "*.nlp"))):
    name = os.path.splitext(os.path.basename(path))[0]
    with open(path, encoding="utf-8") as f:
        rows = list(csv.DictReader(f, delimiter="|", quoting=csv.QUOTE_NONE))
    words = [
        (float(r["ts"]), float(r["endTs"]), r["token"])
        for r in rows
        if r["ts"] and r["endTs"]
    ]
    text = [w[2].lower() for w in words]
    total = words[-1][1]
    first = next(
        (
            i
            for i, w in enumerate(text)
            if w in ("question", "questions")
            and words[i][0] > 0.25 * total
            and "first" in text[max(0, i - 8) : i + 8]
        ),
        len(words) // 2,
    )
    if total - words[first][0] < MINUTES * 60 + 60:  # too close to the end
        first = len(words) // 2

    def gap(i):  # the next pause of at least 0.3 s between words
        while i + 1 < len(words) and words[i + 1][0] - words[i][1] < 0.3:
            i += 1
        return i

    a = gap(first)
    start = (words[a][1] + words[a + 1][0]) / 2
    b = gap(next(i for i, w in enumerate(words) if w[0] > start + MINUTES * 60))
    stop = (words[b][1] + words[b + 1][0]) / 2
    # Every token in the excerpt counts, also the few without their own time.
    index = [i for i, r in enumerate(rows) if r["ts"] and start < float(r["ts"]) < stop]
    ref = " ".join(r["token"] for r in rows[index[0] : index[-1] + 1])
    ref = re.sub(r"<[^>]*>", " ", ref)
    audio = decode_audio(os.path.join(src, name + ".mp3"))
    audio = audio[int(start * 16000) : int(stop * 16000)]
    cuts = [(s["start"], s["end"]) for s in get_speech_timestamps(audio, VAD)]
    items.append(dict(id=name, audio=audio, ref=ref, phrases=cuts))
    print(
        f"{name}: from {start / 60:.1f} of {total / 60:.0f} min, {len(ref.split())} words"
    )
with open(os.path.join(out, "unscripted.pkl"), "wb") as f:
    pickle.dump(items, f)
print(
    f"unscripted: {sum(len(i['audio']) for i in items) / 960000:.1f} min, {len(items)} "
    f"calls, {sum(len(i['ref'].split()) for i in items)} words, "
    f"{sum(len(i['phrases']) for i in items)} phrases"
)
