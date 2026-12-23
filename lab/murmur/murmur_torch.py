"""Murmur 0.3 (experimental): short-speech Whisper on PyTorch, with squeezed silence.

Method by another Claude session; reviewed, reformatted and fixed here (normalization
layers stay in float32, which openai-whisper needs in half precision).

1. The encoder runs on the phrase plus a small margin, not on 30 seconds.
2. The decoder expects 30 seconds. The missing part is encoder output saved from silence,
   squeezed: every GROUP positions become one averaged position, and log(GROUP) is added
   to its attention score so it keeps the weight it had.

CTranslate2 cannot add that score, which is why this version uses PyTorch. Needs
openai-whisper. Greedy decoding only, clips up to 30 seconds.
"""
import math
import zlib

import numpy as np
import torch
import torch.nn.functional as F
import whisper

from whisper.tokenizer import get_tokenizer

HOP, FULL = 160, 1500  # samples per mel frame; encoder positions in 30 s


class MurmurTorch:
    def __init__(
        self,
        model,
        device="cpu",
        dtype=torch.float32,
        margin_s=1.0,
        group=10,
        language="en",
        min_logprob=-1.0,
        max_compression=2.0,
        names=(),
    ):
        self.m = whisper.load_model(model, device=device).to(dtype).eval()
        for layer in self.m.modules():
            if isinstance(layer, torch.nn.LayerNorm):
                layer.float()
        self.device, self.dtype = device, dtype
        self.margin_s, self.group = margin_s, group
        self.min_logprob, self.max_compression = min_logprob, max_compression
        multi = self.m.is_multilingual
        self.tok = t = get_tokenizer(
            multi,
            num_languages=self.m.num_languages,
            language=language if multi else None,
            task="transcribe",
        )
        self.prompt = list(t.sot_sequence) + [t.no_timestamps]
        if names:  # expected names, given to the decoder as context
            listed = t.encode(" " + ", ".join(names))[:220]
            self.prompt = [t.sot_prev] + listed + self.prompt
        block = set(t.non_speech_tokens) | {
            t.transcribe,
            t.translate,
            t.sot,
            t.sot_prev,
            t.sot_lm,
            t.no_speech,
            t.no_timestamps,
        }
        stamps = range(t.timestamp_begin, self.m.dims.n_vocab)
        self.block = torch.tensor(sorted(block) + list(stamps), device=device)
        self.first = torch.tensor([t.encode(" ")[0], t.eot], device=device)
        with torch.inference_mode():
            silent = np.zeros(HOP * 2 * FULL, np.float32)
            self.silence = self._encode(self._mel(silent, 2 * FULL))

    def _mel(self, audio, frames):
        mel = whisper.log_mel_spectrogram(
            audio, self.m.dims.n_mels, device=self.device
        )[:, :frames]
        mel = F.pad(mel, (0, frames - mel.shape[1]), value=float(mel.min()))
        return mel.to(self.dtype)[None]

    def _encode(self, mel):
        e = self.m.encoder
        x = F.gelu(e.conv2(F.gelu(e.conv1(mel)))).permute(0, 2, 1)
        x = x + e.positional_embedding[: x.shape[1]].to(x.dtype)
        for b in e.blocks:
            x = b(x)
        return e.ln_post(x)

    def _memory(self, audio, full):
        """Encoder output for the decoder, and the score to add at each position."""
        n = len(audio) // HOP
        short = (n + int(self.margin_s * 100) + 1) // 2 * 2
        frames = 2 * FULL if full else min(2 * FULL, short)
        x = self._encode(self._mel(audio, frames))
        rest = self.silence[:, x.shape[1] :]
        if rest.shape[1] == 0 or self.group == 0:  # 0: plain window, for ACFT weights
            return x, None
        if self.group <= 1:
            return torch.cat([x, rest], 1), None
        parts = rest.split(self.group, 1)
        bias = [0.0] * x.shape[1] + [math.log(p.shape[1]) for p in parts]
        x = torch.cat([x] + [p.mean(1, keepdim=True) for p in parts], 1)
        bias = torch.tensor(bias, device=self.device, dtype=self.dtype)
        return x, bias[None, None, None]

    def _decode(self, memory, bias, cap, settled=()):
        """Write the text. `settled` tokens are taken as given, all in one step."""
        d = self.m.decoder
        heads = self.m.dims.n_text_head

        def split(z):
            return z.view(1, z.shape[1], heads, -1).transpose(1, 2)

        def join(z):
            return z.transpose(1, 2).flatten(2)

        cross = [
            (split(b.cross_attn.key(memory)), split(b.cross_attn.value(memory)))
            for b in d.blocks
        ]
        past = [None] * len(d.blocks)
        out, total, pos = [], 0.0, 0
        ids = torch.tensor([self.prompt + list(settled)], device=self.device)
        table = d.token_embedding.weight.t()
        while True:
            x = d.token_embedding(ids)
            x = (x + d.positional_embedding[pos : pos + ids.shape[1]]).to(self.dtype)
            pos += ids.shape[1]
            for i, b in enumerate(d.blocks):
                h = b.attn_ln(x)
                k, v = split(b.attn.key(h)), split(b.attn.value(h))
                if past[i] is not None:
                    k = torch.cat([past[i][0], k], 2)
                    v = torch.cat([past[i][1], v], 2)
                past[i] = (k, v)
                q = split(b.attn.query(h))
                a = F.scaled_dot_product_attention(q, k, v, is_causal=ids.shape[1] > 1)
                x = x + b.attn.out(join(a))
                q = split(b.cross_attn.query(b.cross_attn_ln(x)))
                a = F.scaled_dot_product_attention(q, *cross[i], attn_mask=bias)
                x = x + b.cross_attn.out(join(a))
                x = x + b.mlp(b.mlp_ln(x))
            logits = (d.ln(x[:, -1]) @ table.to(x.dtype)).float()[0]
            logits[self.block] = -torch.inf
            if not out and not settled:
                logits[self.first] = -torch.inf
            score, token = logits.log_softmax(-1).max(-1)
            # one trip from the GPU
            token, score = torch.stack([token.double(), score.double()]).tolist()
            token, total = int(token), total + score
            if token == self.tok.eot:
                break
            out.append(token)
            if len(out) >= cap or pos >= self.m.dims.n_text_ctx:
                break
            ids = torch.tensor([[token]], device=self.device)
        self.tokens = list(settled) + out
        text = self.tok.decode(self.tokens).strip()
        raw = text.encode()
        ratio = len(raw) / len(zlib.compress(raw)) if raw else 0.0
        bad = (
            len(out) >= cap
            or total / (len(out) + 1) < self.min_logprob
            or ratio > self.max_compression
        )
        return text, bad

    @torch.inference_mode()
    def clip(self, audio, full=False):
        """Transcribe one clip of 16 kHz mono float32. Returns (text, retried)."""
        cap = int(16 + 8 * len(audio) / 16000)
        text, bad = self._decode(*self._memory(audio, full), cap)
        if bad and not full:
            return self._decode(*self._memory(audio, True), cap)[0], True
        return text, False
