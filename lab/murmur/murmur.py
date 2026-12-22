"""Murmur 0.1 prototype: low-latency Whisper for short speech, on CTranslate2.

Written by another Claude session; only formatting and comments were changed here.

Whisper pads every clip to 30 seconds, so a 2 second sentence pays for 30. Murmur encodes
only the clip plus a small margin, caps the output length, and runs the clip again with
the full window when the short result looks wrong. Stock Whisper weights are not reliable
on short windows; weights fine-tuned for them ("ACFT") are meant to be used.
"""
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
        margin_s=5.0,
        min_logprob=-1.0,
        max_compression=2.0,
        **kw,
    ):
        self.w = WhisperModel(model, device=device, compute_type=compute_type, **kw)
        self.margin_s = margin_s
        self.min_logprob = min_logprob
        self.max_compression = max_compression

    def _decode(self, mel, frames, tok, seconds, beam_size):
        x = np.full((mel.shape[0], frames), mel.min(), np.float32)
        n = min(frames, mel.shape[1])
        x[:, :n] = mel[:, :n]
        cap = int(16 + 8 * seconds)
        suppress = set(tok.non_speech_tokens) | {
            tok.transcribe,
            tok.translate,
            tok.sot,
            tok.sot_prev,
            tok.sot_lm,
        }
        # CTranslate2 stops at half of max_length for Whisper
        r = self.w.model.generate(
            ctranslate2.StorageView.from_array(x[None]),
            [list(tok.sot_sequence) + [tok.no_timestamps]],
            beam_size=beam_size,
            max_length=min(448, 2 * (cap + 4)),
            suppress_tokens=sorted(suppress),
            return_scores=True,
        )[0]
        ids = r.sequences_ids[0]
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
        multi = self.w.model.is_multilingual
        tok = Tokenizer(
            self.w.hf_tokenizer,
            multi,
            task="transcribe",
            language=language if multi else None,
        )
        seconds = len(audio) / 16000
        n = len(audio) // 160
        mel = self.w.feature_extractor(audio)[:, : max(n, 1)]
        short = min(FULL, (n + int(self.margin_s * 100) + 1) // 2 * 2)
        if full or short == FULL:
            return self._decode(mel, FULL, tok, seconds, beam_size)[0], False
        text, bad = self._decode(mel, short, tok, seconds, beam_size)
        if bad:
            return self._decode(mel, FULL, tok, seconds, beam_size)[0], True
        return text, False
