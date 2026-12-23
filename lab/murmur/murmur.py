"""Murmur 0.2: low-latency Whisper for short speech, on CTranslate2.

Method by another Claude session; reviewed, reformatted and adapted here (the tokenizer is
kept between phrases instead of being rebuilt for each one).

Whisper pads every clip to 30 seconds, so a 2 second sentence pays for 30. Murmur runs the
encoder on the clip plus a small margin, then fills the rest of the 30 seconds with encoder
output saved once from silence. The decoder still sees a full window, so stock weights
should keep working. With fill=False the decoder gets the plain short window, which is
meant for weights fine-tuned for it ("ACFT").

A clip is decoded again with the full window if its result looks wrong.
"""
import functools
import zlib

import ctranslate2
import numpy as np

from faster_whisper import WhisperModel
from faster_whisper.tokenizer import Tokenizer

FULL = 3000  # mel frames in 30 s; one frame is 10 ms


class Murmur:
    def __init__(
        self,
        model,
        device="cpu",
        compute_type="int8",
        margin_s=1.0,
        min_logprob=-1.0,
        max_compression=2.0,
        fill=True,
        names=(),
        floor_s=0.0,
        **kw,
    ):
        self.w = WhisperModel(model, device=device, compute_type=compute_type, **kw)
        self.margin_s = margin_s
        self.floor = int(floor_s * 100)  # never use a window shorter than this
        self.min_logprob = min_logprob
        self.max_compression = max_compression
        self.names = ", ".join(names)  # expected names, given to the decoder as context
        self.silence = None
        if fill:
            silent = np.zeros(16000 * 30, np.float32)
            self.silence = self._encode(self.w.feature_extractor(silent)[:, :FULL])

    @functools.lru_cache(maxsize=8)
    def _tokenizer(self, language):
        multi = self.w.model.is_multilingual
        tok = Tokenizer(
            self.w.hf_tokenizer,
            multi,
            task="transcribe",
            language=language if multi else None,
        )
        suppress = set(tok.non_speech_tokens) | {
            tok.transcribe,
            tok.translate,
            tok.sot,
            tok.sot_prev,
            tok.sot_lm,
        }
        prompt = list(tok.sot_sequence) + [tok.no_timestamps]
        if self.names:
            prompt = [tok.sot_prev] + tok.encode(" " + self.names)[:220] + prompt
        return tok, sorted(suppress), prompt

    def _encode(self, mel):
        mel = np.ascontiguousarray(mel[None], np.float32)
        out = self.w.model.encode(ctranslate2.StorageView.from_array(mel), to_cpu=True)
        return np.array(out)

    def _decode(self, mel, frames, language, seconds, beam_size):
        tok, suppress, prompt = self._tokenizer(language)
        x = np.full((mel.shape[0], frames), mel.min(), np.float32)
        n = min(frames, mel.shape[1])
        x[:, :n] = mel[:, :n]
        cap = int(16 + 8 * seconds)
        if frames < FULL and self.silence is not None:
            enc = self._encode(x)
            x = np.concatenate([enc, self.silence[:, enc.shape[1] :]], axis=1)
        else:
            x = x[None]
        # CTranslate2 stops at the smaller of max_length / 2 and max_length - prompt
        r = self.w.model.generate(
            ctranslate2.StorageView.from_array(np.ascontiguousarray(x)),
            [prompt],
            beam_size=beam_size,
            max_length=min(448, max(2 * (cap + 4), len(prompt) + cap + 4)),
            suppress_tokens=suppress,
            return_scores=True,
        )[0]
        ids = r.sequences_ids[0]
        self.score = r.scores[0]  # average log probability, for callers that need doubt
        text = tok.decode(ids).strip()
        raw = text.encode()
        ratio = len(raw) / len(zlib.compress(raw)) if raw else 0.0
        bad = (
            len(ids) >= cap
            or r.scores[0] < self.min_logprob
            or ratio > self.max_compression
        )
        return text, bad

    def clip(self, audio, language="en", beam_size=1, full=False):
        """Transcribe one 16 kHz mono float32 clip, up to 30 s. Returns (text, retried)."""
        seconds = len(audio) / 16000
        n = len(audio) // 160
        mel = self.w.feature_extractor(audio)[:, : max(n, 1)]
        short = (n + int(self.margin_s * 100) + 1) // 2 * 2
        short = min(FULL, max(self.floor, short))
        if full or short == FULL:
            return self._decode(mel, FULL, language, seconds, beam_size)[0], False
        text, bad = self._decode(mel, short, language, seconds, beam_size)
        if bad:
            return self._decode(mel, FULL, language, seconds, beam_size)[0], True
        return text, False
