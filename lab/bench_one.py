"""One benchmark configuration in one process. Prints a JSON line.

usage: bench_one.py ENGINE MODEL DEVICE PRECISION THREADS REPEATS AUDIO.npy[:LANG] ...
ENGINE: openai | fw | fw-batched
Both engines get the same 16 kHz float32 samples, so audio decoding is not timed.
"""
import json
import sys
import time

import numpy as np
import psutil

engine, size, device, precision, threads, repeats = sys.argv[1:7]
threads, repeats = int(threads), int(repeats)
SETTINGS = dict(beam_size=5, temperature=0.0, condition_on_previous_text=False)

if engine == "openai":
    import torch
    import whisper

    torch.set_num_threads(threads)
    proc = psutil.Process()
    base = proc.memory_info().peak_wset
    t = time.perf_counter()
    model = whisper.load_model(size, device=device)

    def run(audio, lang):
        r = model.transcribe(
            audio, language=lang, fp16=precision == "float16", verbose=None, **SETTINGS
        )
        return r["text"]

else:
    from faster_whisper import BatchedInferencePipeline, WhisperModel

    proc = psutil.Process()
    base = proc.memory_info().peak_wset
    t = time.perf_counter()
    model = WhisperModel(
        size, device=device, compute_type=precision, cpu_threads=threads
    )
    pipe = BatchedInferencePipeline(model)

    def run(audio, lang):
        if engine == "fw":
            segs, _ = model.transcribe(audio, language=lang, **SETTINGS)
        else:
            segs, _ = pipe.transcribe(
                audio, language=lang, beam_size=5, temperature=0.0, batch_size=8
            )
        return "".join(s.text for s in segs)


load = time.perf_counter() - t
out = dict(
    engine=engine,
    model=size,
    device=device,
    precision=precision,
    threads=threads,
    load_s=round(load, 2),
    runs={},
)
first = True
for spec in sys.argv[7:]:
    path, lang = spec.rsplit("@", 1)
    audio = np.load(path)
    if first:  # one untimed warm-up on 30 s
        run(audio[: 30 * 16000], lang)
        first = False
    times = []
    for _ in range(repeats):
        t = time.perf_counter()
        text = run(audio, lang)
        times.append(round(time.perf_counter() - t, 3))
    name = path.replace("\\", "/").rsplit("/", 1)[-1][:-4]
    out["runs"][name] = dict(audio_s=len(audio) / 16000, times=times, text=text)
mem = proc.memory_info()
out["ram_peak_mb"] = round(mem.peak_wset / 2**20)
out["ram_import_mb"] = round(base / 2**20)
print("JSON" + json.dumps(out))
