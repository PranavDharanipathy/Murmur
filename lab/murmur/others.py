"""Other speech models, each as a function from sound to text, for mbench.py.

nano    Cohere Transcribe 2 Nano (Apache 2.0), PyTorch
ultra   Moondream Parakeet Ultra (CC BY 4.0), PyTorch
kirinki Feanor Labs Kirinki-110M (CC BY 4.0, Apache 2.0), ONNX int8, processor only
"""
import importlib.util
import json
import os
import sys
import types

import numpy as np


def nano(model, device, precision, warm=(1, 2, 3, 5, 8, 12)):
    import torch

    from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor

    dtype = getattr(torch, precision)
    p = AutoProcessor.from_pretrained(model)
    m = AutoModelForSpeechSeq2Seq.from_pretrained(model, dtype=dtype).to(device).eval()

    @torch.inference_mode()
    def run(x):
        inputs = p.apply_transcription_request(x, language="en").to(device, dtype=dtype)
        out = m.generate(**inputs, do_sample=False, num_beams=1)
        index = inputs.get("audio_chunk_index")
        text = p.decode(out, skip_special_tokens=True, audio_chunk_index=index)
        return (text[0] if isinstance(text, list) else text).strip()

    for seconds in warm:
        run(
            np.random.default_rng(0).normal(0, 0.01, seconds * 16000).astype(np.float32)
        )
    return run


def nano_lean(model, device, precision, warm=(1, 2, 3, 5, 8, 12)):
    """The same model and greedy text, without the general-purpose generation code."""
    import torch

    from transformers import AutoModelForSpeechSeq2Seq, AutoProcessor

    dtype = getattr(torch, precision)
    p = AutoProcessor.from_pretrained(model)
    m = AutoModelForSpeechSeq2Seq.from_pretrained(model, dtype=dtype).to(device).eval()
    end = m.generation_config.eos_token_id

    @torch.inference_mode()
    def run(x):
        i = p.apply_transcription_request(x, language="en").to(device, dtype=dtype)
        mask = i["attention_mask"]
        encoded = m.model.encoder(i["input_features"], attention_mask=mask)
        ids, past, out = i["decoder_input_ids"], None, []
        while len(out) < 440:
            r = m(
                attention_mask=mask,
                encoder_outputs=encoded,
                decoder_input_ids=ids,
                past_key_values=past,
                use_cache=True,
            )
            token = int(r.logits[0, -1].argmax())
            if token == end:
                break
            out.append(token)
            past, ids = r.past_key_values, torch.tensor([[token]], device=device)
        return p.tokenizer.decode(out, skip_special_tokens=True).strip()

    for seconds in warm:
        run(
            np.random.default_rng(0).normal(0, 0.01, seconds * 16000).astype(np.float32)
        )
    return run


def ultra(model, device, precision, warm=(1, 2, 3, 5, 8, 12)):
    """Its files lack the settings the general generation code needs, so the greedy
    transducer loop is written out here. All frames ahead are scored in one step."""
    import torch

    from transformers import AutoTokenizer, ParakeetFeatureExtractor, ParakeetForTDT

    dtype = getattr(torch, precision)
    features = ParakeetFeatureExtractor(feature_size=128)
    tok = AutoTokenizer.from_pretrained(model)
    m = ParakeetForTDT.from_pretrained(model, dtype=dtype).to(device).eval()
    m.decoder.lstm.flatten_parameters()
    c = m.config
    blank, ahead = c.blank_token_id, 24

    @torch.inference_mode()
    def run(x):
        i = features(x, sampling_rate=16000, return_tensors="pt").to(
            device, dtype=dtype
        )
        sound = m.get_audio_features(i["input_features"], i.get("attention_mask"))
        sound = sound.pooler_output[0]
        if not torch.isfinite(sound).all():
            raise RuntimeError("the encoder gave no usable numbers")

        def step(token, state):
            e = m.decoder.embedding(torch.tensor([[token]], device=device))
            h, state = m.decoder.lstm(e, state)
            return m.decoder.decoder_projector(h)[0], state

        out, t, here = [], 0, 0
        text_state, state = step(blank, None)
        while t < len(sound):
            part = m.joint(text_state, sound[t : t + ahead])
            words = part[:, : c.vocab_size].argmax(-1)
            skips = part[:, c.vocab_size :].argmax(-1)
            words, skips = torch.stack([words, skips]).tolist()
            k = 0
            while k < len(words) and words[k] == blank:
                k, here = k + max(1, c.durations[skips[k]]), 0
            t += k
            if k >= len(words):
                continue
            out.append(words[k])
            text_state, state = step(words[k], state)
            skip = c.durations[skips[k]]
            here = 0 if skip else here + 1
            t += skip
            if here >= c.max_symbols_per_step:
                t, here = t + 1, 0
        return tok.decode(out, skip_special_tokens=True).strip()

    for seconds in warm:
        run(
            np.random.default_rng(0).normal(0, 0.01, seconds * 16000).astype(np.float32)
        )
    return run


class Kirinki:
    BLANK, MAX_AT_ONCE = 1024, 10

    def __init__(self, model, threads, clean):
        import onnxruntime

        o = onnxruntime.SessionOptions()
        o.intra_op_num_threads = threads
        folder = os.path.join(model, "onnx")

        def load(name):
            path = os.path.join(folder, name + ".onnx")
            return onnxruntime.InferenceSession(path, o, ["CPUExecutionProvider"])

        self.encoder, self.decoder = load("encoder.int8"), load("decoder")
        self.joint = load("joint_decision")
        with open(os.path.join(folder, "parakeet_vocab.json"), encoding="utf-8") as f:
            self.vocab = json.load(f)
        z = np.load(os.path.join(folder, "mel_frontend.npz"))
        self.bank, self.window = z["fb"], z["window"]
        self.edit = self._cleaner(model, load("kirinki_edit.int8")) if clean else None

    def mel(self, x):
        """NVIDIA NeMo's sound features: 80 bands, each scaled to mean 0 and spread 1."""
        x = np.concatenate([x[:1], x[1:] - 0.97 * x[:-1]]).astype(np.float32)
        n = len(x) // 160
        window = np.zeros(512, np.float32)
        window[56:456] = self.window
        x = np.pad(x, 256)
        frames = np.lib.stride_tricks.sliding_window_view(x, 512)[::160][: n + 1]
        power = np.abs(np.fft.rfft(frames * window, axis=1)) ** 2
        m = np.log(power @ self.bank.T + 2**-24).T.astype(np.float32)
        used = m[:, : max(n, 2)]
        return (
            (m - used.mean(1, keepdims=True))
            / (used.std(1, ddof=1, keepdims=True) + 1e-5)
        )[:, : max(n, 2)]

    def _decode(self, token, h, c):
        feed = dict(targets=np.array([[token]], np.int32), h_in=h, c_in=c)
        return self.decoder.run(None, feed)

    def __call__(self, x):
        m = self.mel(x)[None]
        feed = dict(audio_signal=m, length=np.array([m.shape[2]], np.int64))
        enc, length = self.encoder.run(None, feed)
        zero = np.zeros((1, 1, 640), np.float32)
        state, _, _ = self._decode(self.BLANK, zero, zero)
        h, c, t, here, out = zero, zero, 0, 0, []
        while t < int(length[0]):
            step = dict(encoder_step=enc[:, :, t : t + 1], decoder_step=state)
            token, _, skip = (int(np.ravel(v)[0]) for v in self.joint.run(None, step))
            if token == self.BLANK:
                t, here = t + max(1, skip), 0
                continue
            out.append(token)
            state, h, c = self._decode(token, h, c)
            here = 0 if skip else here + 1
            t += skip
            if here >= self.MAX_AT_ONCE:
                t, here = t + 1, 0
        text = "".join(self.vocab[i] for i in out).replace("\u2581", " ").strip()
        return self.edit(text) if self.edit else text

    @staticmethod
    def _cleaner(model, session):
        """The makers' cleanup step, with ONNX in place of Core ML."""
        sys.path.insert(0, model)
        sys.modules["coremltools"] = types.ModuleType("coremltools")  # Apple only
        path = os.path.join(model, "kirinki_edit_inference.py")
        spec = importlib.util.spec_from_file_location("kirinki_edit", path)
        k = importlib.util.module_from_spec(spec)
        sys.modules["kirinki_edit"] = k
        spec.loader.exec_module(k)
        vocab = os.path.join(model, "onnx", "kirinki_edit_vocab.txt")
        from pathlib import Path

        words_to_ids = k.WordPieceTokenizer(Path(vocab))

        def edit(text):
            words = text.split()
            if len(words) < 2:
                return text
            ids, mask, first = words_to_ids.encode_words(words)
            feed = dict(
                input_ids=np.array([ids], np.int64),
                attention_mask=np.array([mask], np.int64),
            )
            logits = session.run(None, feed)[0][0].astype(np.float64)
            labels = []
            for at in first:
                if at < 0:
                    labels.append(k.LABEL_KEEP_IDENTITY)
                    continue
                share = np.exp(logits[at] - logits[at].max())
                share /= share.sum()
                best = int(share.argmax())
                if best == k.LABEL_DELETE and share[0] < 0.65:
                    best = 1 + int(share[1:].argmax())
                labels.append(best)
            done = k._apply_labels(words, labels)
            return done if done and k._accepts_cleanup(done, text) else text

        return edit
