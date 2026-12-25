"""Murmur 1.0 prototype: a recorded engine for Cohere Transcribe 2 Nano's weights.

One model, one phrase in, text out. The weights are Cohere's (Apache 2.0); this file only
runs them faster. The usual way launches thousands of small jobs on the graphics card for
every phrase, one at a time from Python, and mostly waits for that. Here each sequence is
recorded once at the start (a CUDA graph) and then replayed in one go.

Writing one word piece mostly costs reading the decoder's weights from the card's memory, so
four pieces at once, or a check of 32, cost about the same as one. Long phrases use that:

1. The whole phrase is heard once.
2. A phrase of 7.5 s or more is cut at quiet moments into 3 or 4 parts, and the decoder
   writes them side by side, each looking only at its own part of what was heard. This is
   only a draft.
3. The decoder checks the draft while looking at the whole phrase, many pieces per step, and
   writes its own piece wherever it disagrees. So the text is the model's own greedy
   text, except where two pieces are nearly tied.

With a list of expected names, words that sound like one are settled by the model itself: it
scores the sentence with and without the name against the sound (see `_names`).
"""
import numpy as np
import torch
import torch.nn.functional as F

RATE = 16000
SECOND = 100  # sound frames in one second
HOP, WINDOW = 160, 400  # samples from one frame to the next, and in one frame
ROWS = 4  # parts written side by side, and texts scored side by side


class Block:
    """The weights of one decoder layer, joined where one product can do several jobs."""

    def __init__(self, layer):
        a, c, m = layer.self_attn, layer.encoder_attn, layer.mlp
        w = [getattr(a, k).weight for k in ("q_proj", "k_proj", "v_proj")]
        self.qkv, self.cut = torch.cat(w), [x.shape[0] for x in w]
        self.a_out = a.o_proj.weight
        self.c = [
            getattr(c, k).weight for k in ("q_proj", "k_proj", "v_proj", "o_proj")
        ]
        self.gate_up = torch.cat([m.gate_proj.weight, m.up_proj.weight])
        self.down = m.down_proj.weight
        self.an = (a.q_norm.weight, a.k_norm.weight)
        self.cn = (c.q_norm.weight, c.k_norm.weight)
        self.n = (
            layer.input_layernorm.weight,
            layer.post_attention_layernorm.weight,
            layer.final_layernorm.weight,
        )


class State:
    """What the decoder keeps while writing ROWS texts at once."""

    def __init__(self, e, rows, frames):
        self.rows = rows
        self.past = [
            [e._zeros(rows, e.pairs, e.room, e.size) for _ in "kv"] for _ in e.blocks
        ]
        self.seen = e._zeros(rows, 1, 1, frames, dtype=torch.bool)
        self.seen[..., :1] = True
        self.token = e._zeros(rows, 1, dtype=torch.long)
        self.at = e._zeros(1, dtype=torch.long)
        self.written = e._zeros(rows, e.chunk, dtype=torch.long)


class MurmurNano:
    def __init__(
        self,
        model,
        longest=16,
        chunk=4,
        room=160,
        check=32,
        part_s=2.5,
        split_s=7.5,
        listed=(),
        said=None,
        give=12.0,
        dtype=torch.bfloat16,
    ):
        from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor

        self.longest, self.chunk, self.room, self.check = longest, chunk, room, check
        self.part_s, self.split_s = (
            part_s,
            split_s,
        )  # shorter phrases are written plainly
        self.dtype, self.give = dtype, give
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
        self.plain = {}  # word pieces without capitals and spaces, to line up drafts
        self.steps = 0
        self.names = None
        if listed:
            from sound_names import Lookalikes, SoundNames

            self.names = Lookalikes(listed, said, self._rare), SoundNames(listed, said)
        self._record()

    def _rare(self, word):
        return len(self.p.tokenizer.encode(" " + word, add_special_tokens=False)) > 1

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

        self._prepare_sound()
        self.sound = self._zeros(1, self.longest * SECOND, 128)
        self.heard = self._zeros(1, self.longest * SECOND, dtype=torch.long)
        self.heard[:, :SECOND] = 1
        frames = self.m.model.encoder(self.sound).last_hidden_state.shape[1]
        self.frames = frames
        self.look = [
            [self._zeros(1, self.heads, frames, self.size) for _ in "kv"]
            for _ in self.blocks
        ]
        self.order = torch.arange(self.room, device="cuda")
        self.start = torch.tensor([self.prompt], device="cuda")
        self.one, self.many = State(self, 1, frames), State(self, ROWS, frames)
        self.trial = self._zeros(1, self.check, dtype=torch.long)
        self.answer = self._zeros(self.check, dtype=torch.long)
        self.hearing = {
            s: record(self._hear, s * SECOND) for s in range(self.longest, 0, -1)
        }
        self.opening = record(self._open, self.one)
        self.writing = record(self._write, self.one)
        self.one.at.fill_(len(self.prompt))
        self.checking = record(self._check)
        self.opening_many = record(self._open, self.many)
        self.writing_many = record(self._write, self.many)
        if self.names:
            self.texts = self._zeros(ROWS, self.room, dtype=torch.long)
            self.counts = self._zeros(ROWS, self.room - 1, dtype=torch.float32)
            self.scores = self._zeros(ROWS, dtype=torch.float32)
            sizes = [n for n in (48, 80) if n < self.room] + [self.room]
            self.scoring = {n: record(self._score, n) for n in reversed(sizes)}

    def _prepare_sound(self):
        """What turns samples into sound features, as the model's own processor does it.

        Only the noise differs: here it is the same for every phrase.
        """
        x = self.p.feature_extractor
        assert (x.hop_length, x.win_length, x.n_fft) == (HOP, WINDOW, 512)
        self.emphasis, size = x.preemphasis, self.longest * RATE
        noise = torch.randn(size + WINDOW, generator=torch.Generator().manual_seed(0))
        self.noise = (x.dither * noise).numpy()
        self.samples = torch.zeros(size + WINDOW).pin_memory()
        self.wave = self._zeros(size + WINDOW, dtype=torch.float32)
        # The Fourier transform as one matrix: tiny for the card, and easy to record
        window = torch.hann_window(WINDOW, periodic=False, dtype=torch.float64)
        t = torch.arange(WINDOW, dtype=torch.float64)[:, None]
        turn = 2 * torch.pi * t * torch.arange(257, dtype=torch.float64) / 512
        waves = torch.cat([turn.cos(), turn.sin()], 1) * window[:, None]
        self.waves = waves.float().cuda()
        self.mel = x.mel_filters.T.float().cuda()

    def _features(self, n):
        x = self.wave.unfold(0, WINDOW, HOP)[:n] @ self.waves
        real, other = x.chunk(2, -1)
        x = ((real**2 + other**2) @ self.mel + 2**-24).log()
        heard = self.heard[0, :n, None].float()
        count = heard.sum()
        mean = (x * heard).sum(0) / count
        spread = (((x - mean) ** 2 * heard).sum(0) / (count - 1)).sqrt()
        self.sound[0, :n].copy_((x - mean) / (spread + 1e-5) * heard)

    def _hear(self, n):
        """Encoder, then the keys and values for the decoder's look at the sound."""
        self._features(n)
        e = self.m.model.encoder(self.sound[:, :n], attention_mask=self.heard[:, :n])
        x = self.m.model.multi_modal_projector(e.last_hidden_state)
        k = x.shape[1]
        self.one.seen.zero_()
        self.one.seen[0, 0, 0, :k].copy_(e.attention_mask[0].bool())
        shape = (1, k, self.heads, self.size)
        for b, (keys, values) in zip(self.blocks, self.look):
            y = self._norm(F.linear(x, b.c[1]).view(shape), b.cn[1])
            keys[:, :, :k].copy_(y.transpose(1, 2))
            values[:, :, :k].copy_(F.linear(x, b.c[2]).view(shape).transpose(1, 2))

    def _pick(self, x):
        return F.linear(x, self.table).argmax(-1)

    def _open(self, s):
        """The prompt, and the first word piece of every row."""
        n = len(self.prompt)
        x = self._run(self.start.expand(s.rows, n), self.order[:n], s)
        s.token.copy_(self._pick(x[:, -1:]))
        s.at.fill_(n)

    def _write(self, s):
        """The next CHUNK word pieces of every row."""
        token, at = s.token, s.at
        for i in range(self.chunk):
            token = self._pick(self._run(token, at, s))
            s.written[:, i : i + 1].copy_(token)
            at = at + 1
        s.token.copy_(token)
        s.at.copy_(at)

    def _check(self):
        """What the decoder would write after each piece of the trial."""
        spots = self.one.at + self.order[: self.check]
        self.answer.copy_(self._pick(self._run(self.trial, spots, self.one)[0]))

    def _score(self, n):
        """How well each text of up to N pieces fits the sound (log probability)."""
        x = self._run(self.texts[:, :n], self.order[:n], self.many)[:, :-1]
        p = F.linear(x, self.table).float().log_softmax(-1)
        p = p.gather(-1, self.texts[:, 1:n, None])[..., 0]
        self.scores.copy_((p * self.counts[:, : n - 1]).sum(-1))

    # the decoder

    def _norm(self, x, weight):
        y = F.rms_norm(x.float(), (x.shape[-1],), None, self.eps)
        return weight * y.to(self.dtype)

    def _turn(self, x, cos, sin):
        a, b = x.chunk(2, -1)
        return x * cos + torch.cat((-b, a), -1) * sin

    def _run(self, ids, spots, s):
        x, (rows, n) = F.embedding(ids, self.table), ids.shape
        r = self.heads // self.pairs
        see = (self.order[None] <= spots[:, None]).repeat(r, 1)[None, None]
        cos, sin = self.cos[spots], self.sin[spots]
        for b, past, look in zip(self.blocks, s.past, self.look):
            q, k, v = F.linear(self._norm(x, b.n[0]), b.qkv).split(b.cut, -1)
            q = self._norm(q.view(rows, n, self.heads, self.size), b.an[0])
            k = self._norm(k.view(rows, n, self.pairs, self.size), b.an[1])
            q = self._turn(q.transpose(1, 2), cos, sin)
            past[0].index_copy_(2, spots, self._turn(k.transpose(1, 2), cos, sin))
            v = v.view(rows, n, self.pairs, self.size).transpose(1, 2)
            past[1].index_copy_(2, spots, v)
            # heads that share keys become more questions to the same keys
            q = q.reshape(rows, self.pairs, r * n, self.size)
            a = F.scaled_dot_product_attention(q, *past, attn_mask=see)
            a = a.reshape(rows, self.heads, n, self.size)
            x = x + F.linear(a.transpose(1, 2).flatten(2), b.a_out)
            q = F.linear(self._norm(x, b.n[1]), b.c[0])
            q = self._norm(q.view(rows, n, self.heads, self.size), b.cn[0])
            k, v = (y.expand(rows, -1, -1, -1) for y in look)
            a = F.scaled_dot_product_attention(
                q.transpose(1, 2), k, v, attn_mask=s.seen
            )
            x = x + F.linear(a.transpose(1, 2).flatten(2), b.c[3])
            g, u = F.linear(self._norm(x, b.n[2]), b.gate_up).chunk(2, -1)
            x = x + F.linear(F.silu(g) * u, b.down)
        return self._norm(x, self.last)

    # one phrase

    def _parts(self, audio):
        """Where to cut a long phrase, as encoder frames: the quietest moments."""
        count = min(ROWS, round(len(audio) / RATE / self.part_s))
        if count < 2 or len(audio) < self.split_s * RATE:
            return None
        short = audio[: len(audio) // 160 * 160].reshape(-1, 160)
        power = np.einsum("ij,ij->i", short, short)  # loudness of every 10 ms
        loud = np.convolve(power, np.ones(10, np.float32), "valid")
        cuts, reach = [0], 0.35 * len(power) / count
        for k in range(1, count):
            middle = k * len(power) / count
            a, b = max(0, int(middle - reach)), int(middle + reach)
            cuts.append(int(round((a + int(np.argmin(loud[a:b])) + 5) / 8)))
        return cuts + [self.frames]

    def _draft(self, cuts):
        """The parts written side by side, as one list of word pieces.

        A part writes the right words but does not know where to stop, because the sentence
        goes on elsewhere: it starts to repeat itself. It is cut off there.
        """
        rows = len(cuts) - 1
        seen = np.zeros((ROWS, 1, 1, self.frames), bool)
        for i in range(ROWS):
            a, b = (cuts[i], cuts[i + 1]) if i < rows else (cuts[0], cuts[1])
            seen[i, ..., a:b] = True
        self.many.seen.copy_(torch.from_numpy(seen))
        self.many.seen.logical_and_(self.one.seen)
        self.opening_many.replay()
        out = [[t[0]] for t in self.many.token.tolist()[:rows]]
        done, limit = [None] * rows, self.room - len(self.prompt) - self.chunk
        while None in done and max(map(len, out)) < limit:
            self.writing_many.replay()
            for i, more in enumerate(self.many.written.tolist()[:rows]):
                if done[i] is not None:
                    continue
                out[i] += more
                if self.end in out[i]:
                    done[i] = out[i][: out[i].index(self.end)]
                elif (k := self._loop(out[i])) < len(out[i]):
                    done[i] = out[i][:k]
        return self._join([o if d is None else d for d, o in zip(done, out)])

    def _loop(self, tokens):
        """Where a part starts to repeat itself, or its length."""
        s, pairs = [self._same(t) for t in tokens], set()
        for j in range(1, len(s)):
            if s[j] == s[j - 1]:
                return j
            pair = (s[j - 1], s[j])
            if pair in pairs and any(c.isalpha() for c in "".join(pair)):
                return j - 1
            pairs.add(pair)
        return len(s)

    def _join(self, parts):
        """The parts as one text, with small letters where a sentence goes on."""
        text = ""
        for t in parts:
            s = self.p.tokenizer.decode(t, skip_special_tokens=True).strip().rstrip("-")
            if not s:
                continue
            if text and text[-1] not in ".!?":
                first = s.split()[0]
                if first != "I" and not first.startswith("I'"):
                    s = s[0].lower() + s[1:]
            text = (text + " " + s).strip()
        return self.p.tokenizer.encode(text, add_special_tokens=False)

    def _same(self, token):
        if token not in self.plain:
            text = self.p.tokenizer.decode([token])
            self.plain[token] = text.strip().lower() or text
        return self.plain[token]

    def _meet(self, guess, near, out):
        """Where the draft goes on after what was just written."""
        last, best, found = self._same(out[-1]), None, near
        # A word may be found some way off, but a comma only counts right here
        back, far = (8, 10) if any(c.isalnum() for c in last) else (1, 2)
        for j in range(max(0, near - back), min(len(guess), near + far)):
            if self._same(guess[j]) != last:
                continue
            two = j > 0 and len(out) > 1
            two = two and self._same(guess[j - 1]) == self._same(out[-2])
            rank = (not two, abs(j - near))
            if best is None or rank < best:
                best, found = rank, j + 1
        return found

    def _checked(self, guess):
        """The model's own text for the whole phrase, using the draft to save steps."""
        self.opening.replay()
        out, pos = self.one.token[0].tolist(), len(self.prompt)
        if out[0] == self.end:
            return []
        at = self._meet(guess, 0, out)
        while pos < self.room - self.check and at < len(guess):
            trial = guess[at : at + self.check - 1]
            fed = [out[-1]] + trial
            fed += [self.end] * (self.check - len(fed))
            self.trial.copy_(torch.tensor([fed]))
            self.one.at.fill_(pos)
            self.checking.replay()
            self.steps += 1
            best, good = self.answer.tolist(), 0
            while good < len(trial) and best[good] == trial[good]:
                good += 1
            if self.end in best[: good + 1]:
                return out + best[: best.index(self.end)]
            out += best[: good + 1]
            pos += good + 1
            at = self._meet(guess, at + good, out)
        self.one.token.fill_(out[-1])
        self.one.at.fill_(pos)
        return self._go_on(out)

    def _go_on(self, out):
        """Plain writing, CHUNK pieces at a time, until the text ends."""
        while len(self.prompt) + len(out) + self.chunk < self.room:
            self.writing.replay()
            self.steps += self.chunk
            more = self.one.written[0].tolist()
            if self.end in more:
                return out + more[: more.index(self.end)]
            out = out + more
        return out

    @torch.inference_mode()
    def clip(self, audio):
        audio = np.asarray(audio, np.float32)
        audio = np.nan_to_num(audio, nan=0.0, posinf=0.0, neginf=0.0)
        n = len(audio) // HOP
        self.steps = 0
        if n < 2:  # nothing to hear, and the features need two frames
            return ""
        seconds = max(1, -(-n // SECOND))
        if seconds > self.longest:
            raise ValueError(f"phrases may be at most {self.longest} s long")
        self.steps = 0
        x = audio + self.noise[: len(audio)]
        x[1:] -= self.emphasis * x[:-1].copy()
        size, begin = seconds * RATE + WINDOW, WINDOW // 2
        samples = self.samples.numpy()
        samples[:size] = 0
        x = x[: size - begin]
        samples[begin : begin + len(x)] = x
        self.wave[:size].copy_(self.samples[:size])
        self.heard.zero_()
        self.heard[:, :n] = 1
        self.hearing[seconds].replay()
        cuts = self._parts(audio)
        if cuts:
            out = self._checked(self._draft(cuts))
        else:
            self.opening.replay()
            out = self.one.token[0].tolist()
            out = [] if out[0] == self.end else self._go_on(out)
        text = self.p.tokenizer.decode(out, skip_special_tokens=True).strip()
        return self._names(text) if self.names else text

    # expected names

    def _names(self, text):
        """Put in expected names where the model agrees that the sound fits them.

        A word that sounds the same as a name is replaced at once. For looser matches the
        model scores the sentence both ways. The name may score GIVE lower, because a rare
        spelling always looks less likely to the model than a common one.
        """
        alike, exact = self.names
        text = exact(text)
        for _ in range(3):  # one name per round
            found = alike(text, ROWS - 1)
            if not found:
                break
            texts = [text] + [text[:a] + name + text[b:] for a, b, name in found]
            scores = self.fit(texts)
            best = max(range(1, len(texts)), key=scores.__getitem__)
            if scores[best] < scores[0] - self.give:
                break
            text = texts[best]
        return text

    @torch.inference_mode()
    def fit(self, texts):
        """Log probability of each text for the phrase just heard, at most ROWS texts."""
        ids = np.full((ROWS, self.room), self.end)
        counts = np.zeros((ROWS, self.room - 1), np.float32)
        longest = 0
        for i, t in enumerate(texts):
            t = self.p.tokenizer.encode(t, add_special_tokens=False)
            row = (self.prompt + t)[: self.room - 1] + [self.end]
            ids[i, : len(row)] = row
            longest = max(longest, len(row))
            counts[i, len(self.prompt) - 1 : len(row) - 1] = 1
        self.texts.copy_(torch.from_numpy(ids))
        self.counts.copy_(torch.from_numpy(counts))
        self.many.seen.copy_(self.one.seen.expand(ROWS, -1, -1, -1))
        self.scoring[min(n for n in self.scoring if n >= longest)].replay()
        return self.scores.tolist()[: len(texts)]
