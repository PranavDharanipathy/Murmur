"""One Murmur-test configuration in one process. Prints a JSON line.

usage: bench.py SET.pkl MODE ENGINE MODEL DEVICE PRECISION BEAM MARGIN REPEATS
MODE: file (whole recordings) | clips (one phrase at a time, as in live use)
ENGINE: openai | fw | fw-batched | murmur | parakeet (CPU only)
"""
import json
import os
import pickle
import sys
import time

import numpy as np
import psutil

THREADS = 12
data, mode, engine, model, device, precision, beam, margin, repeats = sys.argv[1:10]
beam, margin, repeats = int(beam), float(margin), int(repeats)
retried = [0, 0]


def load():
    if engine == "openai":
        import torch
        import whisper

        torch.set_num_threads(THREADS)
        m = whisper.load_model(model, device=device)
        fp16 = precision == "float16"
        return lambda x: m.transcribe(
            x,
            language="en",
            beam_size=beam,
            fp16=fp16,
            condition_on_previous_text=False,
            without_timestamps=mode == "clips",
        )["text"]
    if engine == "parakeet":
        import sherpa_onnx

        def part(k):
            names = [x for x in os.listdir(model) if x.startswith(k)]
            return os.path.join(model, next(x for x in names if x.endswith(".onnx")))

        rec = sherpa_onnx.OfflineRecognizer.from_transducer(
            encoder=part("encoder"),
            decoder=part("decoder"),
            joiner=part("joiner"),
            tokens=os.path.join(model, "tokens.txt"),
            num_threads=THREADS,
            model_type="nemo_transducer",
        )

        def one(x):
            s = rec.create_stream()
            s.accept_waveform(16000, x)
            rec.decode_stream(s)
            return s.result.text

        return one
    kw = dict(device=device, compute_type=precision, cpu_threads=THREADS)
    if engine == "murmur":
        from murmur import Murmur

        mm = Murmur(model, margin_s=margin, **kw)

        def run(x):
            text, again = mm.clip(x, beam_size=beam)
            retried[0] += again
            retried[1] += 1
            return text

        return run
    from faster_whisper import BatchedInferencePipeline, WhisperModel

    m = WhisperModel(model, **kw)
    opts = dict(language="en", beam_size=beam)
    if engine == "fw-batched":
        m, opts["batch_size"] = BatchedInferencePipeline(m), 8
    else:
        opts["condition_on_previous_text"] = False
        opts["without_timestamps"] = mode == "clips"
    return lambda x: " ".join(s.text for s in m.transcribe(x, **opts)[0])


with open(data, "rb") as f:
    items = pickle.load(f)
if mode == "file":
    work = [[i["audio"]] for i in items]
else:
    work = [[i["audio"][a:b] for a, b in i["phrases"]] for i in items]
t = time.perf_counter()
fn = load()
load_s = time.perf_counter() - t
for x in work[0][:3]:  # untimed warm-up
    fn(x[: 30 * 16000])
retried[:] = [0, 0]
totals, delays = [], []
for _ in range(repeats):
    hyps, spent = [], []
    for parts in work:
        texts = []
        for x in parts:
            t = time.perf_counter()
            texts.append(fn(x))
            spent.append(time.perf_counter() - t)
        hyps.append(" ".join(texts))
    totals.append(sum(spent))
    delays.append(spent)
ms = 1000 * np.median(np.array(delays), axis=0)  # median over repeats, per phrase
print(
    "JSON"
    + json.dumps(
        dict(
            set=os.path.basename(data)[:-4],
            mode=mode,
            engine=engine,
            model=os.path.basename(model),
            device=device,
            precision=precision,
            beam=beam,
            margin=margin if engine == "murmur" else None,
            audio_s=sum(len(i["audio"]) for i in items) / 16000,
            totals=[round(x, 3) for x in totals],
            load_s=round(load_s, 2),
            ms_median=round(float(np.median(ms)), 1),
            ms_p95=round(float(np.percentile(ms, 95)), 1),
            retried=f"{retried[0] // repeats}/{retried[1] // repeats}",
            ram_peak_mb=round(psutil.Process().memory_info().peak_wset / 2**20),
            refs=[i["ref"] for i in items],
            hyps=hyps,
        )
    )
)
