"""Murmur 1.0 prototype: a recorded engine for Cohere Transcribe 2 Nano's weights.

One model, one phrase in, text out. The weights are Cohere's (Apache 2.0); this file only
runs them faster. The usual way launches thousands of small jobs on the graphics card for
every phrase, one at a time from Python, and mostly waits for that. Here the whole sequence
is recorded once at the start (a CUDA graph) and then replayed in one go:

* hearing: one recording per whole second of sound, up to LONGEST seconds
* writing: one recording that writes CHUNK word pieces, each fed to the next on the card

The text is the model's own greedy text. Sound is padded to the next whole second and the
padding is masked, so rare last-digit differences from the usual way are possible.
"""
import numpy as np
import torch
import torch.nn.functional as F

RATE = 16000
SECOND = 100  # sound frames in one second


class Block:
    """The weights of one decoder layer, as plain tensors."""

    def __init__(self, layer):
        a, c, m = layer.self_attn, layer.encoder_attn, layer.mlp
        parts = ("q_proj", "k_proj", "v_proj", "o_proj")
        self.a = [getattr(a, k).weight for k in parts]
        self.c = [getattr(c, k).weight for k in parts]
        self.m = [getattr(m, k).weight for k in ("gate_proj", "up_proj", "down_proj")]
        self.an = (a.q_norm.weight, a.k_norm.weight)
        self.cn = (c.q_norm.weight, c.k_norm.weight)
        self.n = (
            layer.input_layernorm.weight,
            layer.post_attention_layernorm.weight,
            layer.final_layernorm.weight,
        )


class MurmurNano:
    def __init__(self, model, longest=16, chunk=4, room=160, dtype=torch.bfloat16):
        from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor

        self.longest, self.chunk, self.room, self.dtype = longest, chunk, room, dtype
        self.p = AutoProcessor.from_pretrained(model)
        self.m = AutoModelForSpeechSeq2Seq.from_pretrained(model, dtype=dtype)
        self.m = self.m.to("cuda").eval().requires_grad_(False)
        d = self.m.model.decoder
        c = d.config
        self.heads, self.pairs = c.num_attention_heads, c.num_key_value_heads
        self.size, self.eps = c.head_dim, c.rms_norm_eps
        self.end = self.m.generation_config.eos_token_id
        self.blocks = [Block(x) for x in d.layers]
        self.table, self.last = d.embed_tokens.weight, d.norm.weight
        spots = torch.arange(room, device="cuda")[None]
        cos, sin = d.rotary_emb(self.table[:1], spots)
        self.cos, self.sin = cos[0], sin[0]
        ask = self.p.apply_transcription_request(
            np.zeros(RATE, np.float32), language="en"
        )
        self.prompt = ask["decoder_input_ids"][0].tolist()
        self._record()

    # what is recorded

    def _zeros(self, *shape, dtype=None):
        return torch.zeros(shape, device="cuda", dtype=dtype or self.dtype)

    @torch.inference_mode()
    def _record(self):
        pool = torch.cuda.graph_pool_handle()

        def record(job, *args):
            for _ in range(2):  # libraries settle on their methods first
                job(*args)
            g = torch.cuda.CUDAGraph()
            with torch.cuda.graph(g, pool=pool):
                job(*args)
            return g

        layers = range(len(self.blocks))
        self.sound = self._zeros(1, self.longest * SECOND, 128)
        self.heard = self._zeros(1, self.longest * SECOND, dtype=torch.long)
        self.heard[:, :SECOND] = 1
        frames = self.m.model.encoder(self.sound).last_hidden_state.shape[1]
        self.seen = self._zeros(1, 1, 1, frames, dtype=torch.bool)
        self.seen[..., :1] = True
        self.look = [
            [self._zeros(1, self.heads, frames, self.size) for _ in "kv"]
            for _ in layers
        ]
        self.past = [
            [self._zeros(1, self.pairs, self.room, self.size) for _ in "kv"]
            for _ in layers
        ]
        self.order = torch.arange(self.room, device="cuda")
        self.start = torch.tensor(self.prompt, device="cuda")
        self.token = self._zeros(1, dtype=torch.long)
        self.at = self._zeros(1, dtype=torch.long)
        self.written = self._zeros(self.chunk, dtype=torch.long)
        self.hearing = {
            s: record(self._hear, s * SECOND) for s in range(self.longest, 0, -1)
        }
        self.opening = record(self._open)
        self.writing = record(self._write)

    def _hear(self, n):
        """Encoder, then the keys and values for the decoder's look at the sound."""
        e = self.m.model.encoder(self.sound[:, :n], attention_mask=self.heard[:, :n])
        x = self.m.model.multi_modal_projector(e.last_hidden_state)
        k = x.shape[1]
        self.seen.zero_()
        self.seen[0, 0, 0, :k].copy_(e.attention_mask[0].bool())
        shape = (1, k, self.heads, self.size)
        for b, (keys, values) in zip(self.blocks, self.look):
            y = self._norm(F.linear(x, b.c[1]).view(shape), b.cn[1])
            keys[:, :, :k].copy_(y.transpose(1, 2))
            values[:, :, :k].copy_(F.linear(x, b.c[2]).view(shape).transpose(1, 2))

    def _open(self):
        """The prompt, and the first word piece."""
        n = len(self.prompt)
        x = self._run(self.start, self.order[:n])
        self.token.copy_(F.linear(x[0, -1:], self.table).argmax(-1))
        self.at.fill_(n)

    def _write(self):
        """The next CHUNK word pieces."""
        token, at = self.token, self.at
        for i in range(self.chunk):
            token = F.linear(self._run(token, at)[0], self.table).argmax(-1)
            self.written[i : i + 1].copy_(token)
            at = at + 1
        self.token.copy_(token)
        self.at.copy_(at)

    # the decoder

    def _norm(self, x, weight):
        y = F.rms_norm(x.float(), (x.shape[-1],), None, self.eps)
        return weight * y.to(self.dtype)

    def _turn(self, x, spots):
        a, b = x.chunk(2, -1)
        return x * self.cos[spots] + torch.cat((-b, a), -1) * self.sin[spots]

    def _run(self, ids, spots):
        x, n = F.embedding(ids[None], self.table), len(ids)
        see = (self.order[None] <= spots[:, None])[None, None]
        r = self.heads // self.pairs
        for b, past, look in zip(self.blocks, self.past, self.look):
            h = self._norm(x, b.n[0])
            q = F.linear(h, b.a[0]).view(1, n, self.heads, self.size)
            k = F.linear(h, b.a[1]).view(1, n, self.pairs, self.size)
            v = F.linear(h, b.a[2]).view(1, n, self.pairs, self.size).transpose(1, 2)
            q = self._turn(self._norm(q, b.an[0]).transpose(1, 2), spots)
            k = self._turn(self._norm(k, b.an[1]).transpose(1, 2), spots)
            past[0].index_copy_(2, spots, k)
            past[1].index_copy_(2, spots, v)
            k, v = (y.repeat_interleave(r, 1) for y in past)
            a = F.scaled_dot_product_attention(q, k, v, attn_mask=see)
            x = x + F.linear(a.transpose(1, 2).flatten(2), b.a[3])
            q = F.linear(self._norm(x, b.n[1]), b.c[0]).view(
                1, n, self.heads, self.size
            )
            q = self._norm(q, b.cn[0]).transpose(1, 2)
            a = F.scaled_dot_product_attention(q, *look, attn_mask=self.seen)
            x = x + F.linear(a.transpose(1, 2).flatten(2), b.c[3])
            h = self._norm(x, b.n[2])
            h = F.silu(F.linear(h, b.m[0])) * F.linear(h, b.m[1])
            x = x + F.linear(h, b.m[2])
        return self._norm(x, self.last)

    # one phrase

    @torch.inference_mode()
    def clip(self, audio):
        i = self.p.feature_extractor(audio, sampling_rate=RATE, return_tensors="pt")
        f = i["input_features"]
        n = int(i["attention_mask"].sum())
        seconds = max(1, -(-n // SECOND))
        if seconds > self.longest:
            raise ValueError(f"phrases may be at most {self.longest} s long")
        size = seconds * SECOND
        self.sound[:, :size].zero_()
        self.sound[:, :n].copy_(f[:, :n])
        self.heard.zero_()
        self.heard[:, :n] = 1
        self.hearing[seconds].replay()
        self.opening.replay()
        out = self.token.tolist()
        while (
            out[-1] != self.end and len(self.prompt) + len(out) + self.chunk < self.room
        ):
            self.writing.replay()
            more = self.written.tolist()
            if self.end in more:
                out += more[: more.index(self.end)]
                break
            out += more
        out = out[: out.index(self.end)] if self.end in out else out
        return self.p.tokenizer.decode(out, skip_special_tokens=True).strip()
