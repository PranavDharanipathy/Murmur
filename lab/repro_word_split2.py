"""Word splitting per chunk language in the batched pipeline, without Japanese audio.

A: nothing faked. language="ja" + multilingual=True on English speech: each chunk is
   really detected as English, but the pipeline's tokenizer starts out as Japanese.
B: detection (only) is overridden to "ja" for the last chunk, which makes Whisper really
   decode it into Japanese script after an English chunk.

usage: repro_word_split2.py MODEL
"""
import os
import sys

import numpy as np

from faster_whisper import BatchedInferencePipeline, WhisperModel, decode_audio

sys.stdout.reconfigure(encoding="utf-8")
data = os.path.join(os.path.dirname(__file__), "..", "tests", "data")
en = decode_audio(os.path.join(data, "jfk.flac"))
clip = decode_audio(os.path.join(data, "hotwords.mp3"))
model = WhisperModel(sys.argv[1], device="cpu", compute_type="float32")
pipe = BatchedInferencePipeline(model)


def show(title, segments):
    print(f"\n== {title}")
    for s in segments:
        w = [x.word for x in s.words]
        print(
            f"  {len(w)} words, longest {max(map(len, w), default=0)} chars, "
            f"longest duration {max(x.end - x.start for x in s.words):.2f}s"
        )
        print("    " + " | ".join(w))


print(
    f"model={sys.argv[1]}  real detection on hotwords.mp3: {model.detect_language(clip)[:2]}"
)
opts = dict(language="ja", multilingual=True, word_timestamps=True)
show(
    "A batched, English speech, language='ja'",
    pipe.transcribe(clip, vad_filter=False, **opts)[0],
)
show("A sequential (reference)", model.transcribe(clip, **opts)[0])


class ForceLast:
    """Delegates to the real model; only the last chunk's detected language is replaced."""

    def __init__(self, inner):
        self._inner = inner

    def __getattr__(self, name):
        return getattr(self._inner, name)

    def detect_language(self, encoder_output):
        results = self._inner.detect_language(encoder_output)
        if len(results) > 1:
            results[-1] = [("<|ja|>", 1.0)]
        return results


model.model = ForceLast(model.model)
audio = np.concatenate([en, clip])
cut, end = len(en) / 16000, len(audio) / 16000
clips = [{"start": 0.0, "end": cut}, {"start": cut, "end": end}]
show(
    "B batched, English chunk then chunk decoded as Japanese",
    pipe.transcribe(
        audio,
        language="en",
        multilingual=True,
        word_timestamps=True,
        clip_timestamps=clips,
    )[0],
)
