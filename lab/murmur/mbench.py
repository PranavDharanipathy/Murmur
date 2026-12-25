"""One Murmur-test configuration in one process. Prints a JSON line.

usage: mbench.py SET.pkl MODE ENGINE MODEL DEVICE PRECISION BEAM OPTIONS REPEATS
MODE: file (whole recordings) | clips (one phrase at a time, as in live use)
ENGINE: openai | fw | fw-batched | murmur | murmur-torch | parakeet
    | murmur-nano (see murmur_nano.py)
    | nano | ultra | kirinki (see others.py; kirinki takes clean=1 for its cleanup step)
OPTIONS: "-" or a comma list of margin=SECONDS, fill=0 or 1, group=N, names=1 (list as context),
    sound=1 (list matched by sound afterwards),
    said=1 (with sound=1: use the user's pronunciations too),
    recheck=1, near=LIKENESS (second pass only where a listed name is likely),
    piece=SECONDS (split longer phrases and run the pieces together),
    eager=SECONDS (transcribe pieces of at least this length while speech goes on; the
    delay is then simulated, see murmur_eager.py), context=0 (no text from earlier pieces),
    ahead=SECONDS (running draft every so often, see murmur_ahead.py), hold=WORDS,
    window=SECONDS, step=SECONDS (overlapping windows, see murmur_stitch.py),
    floor=SECONDS (never use a shorter window),
    second=LIMIT, windows=1 (Parakeet redoes doubtful phrases, see murmur_second.py; the
    'retried' count is then the number of phrases sent to Parakeet)
"""
import json
import os
import pickle
import sys
import time

import numpy as np
import psutil

THREADS = 12
data, mode, engine, model, device, precision, beam, options, repeats = sys.argv[1:10]
beam, repeats = int(beam), int(repeats)
opt = dict(x.split("=") for x in options.split(",") if "=" in x)
margin = float(opt.get("margin", 1.0))
names = []
if opt.get("names") == "1":
    from names import expected_names

    names = expected_names(os.path.basename(data)[:-4])
retried = [0, 0]
delay_of = []  # an engine that works during speech reports its own delay


def load():
    if engine in ("nano", "nano_lean", "ultra"):
        import others

        return getattr(others, engine)(model, device, precision)
    if engine == "murmur-nano":
        from murmur_nano import MurmurNano

        listed, said = [], {}
        if opt.get("list") == "1":
            from names import expected_names, pronunciations

            dataset = os.path.basename(data)[:-4]
            listed = expected_names(dataset)
            said = pronunciations(dataset) if opt.get("said") == "1" else {}
        return MurmurNano(model, listed=listed, said=said).clip
    if engine == "kirinki":
        from others import Kirinki

        return Kirinki(model, THREADS, clean=opt.get("clean") == "1")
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
            initial_prompt=", ".join(names) or None,
        )["text"]
    if engine == "murmur-torch":
        import torch

        from murmur_torch import MurmurTorch

        torch.set_num_threads(THREADS)
        dtype = torch.float16 if precision == "float16" else torch.float32
        kw = dict(device=device, dtype=dtype, margin_s=margin, names=names)
        if "ahead" in opt:
            from murmur_ahead import MurmurAhead

            hold = int(opt.get("hold", 2))
            mt = MurmurAhead(model, step_s=float(opt["ahead"]), hold=hold, **kw)
            delay_of.append(mt)
        else:
            mt = MurmurTorch(model, group=int(opt.get("group", 10)), **kw)

        def squeezed(x):
            text, again = mt.clip(x)
            retried[0] += again
            retried[1] += 1
            return text

        return squeezed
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
            provider=device,
            model_type="nemo_transducer",
        )

        def one(x):
            if device == "cuda" and mode == "clips":  # whole seconds, see below
                x = np.pad(x, (0, -len(x) % 16000))
            s = rec.create_stream()
            s.accept_waveform(16000, x)
            rec.decode_stream(s)
            return s.result.text

        if device == "cuda" and mode == "clips":
            # The GPU library tunes itself again for every new clip length, which costs
            # about 0.6 s. Lengths are rounded up to whole seconds and tuned here first.
            for seconds in range(1, 18):
                one(np.zeros(seconds * 16000, np.float32))
        return one
    kw = dict(device=device, compute_type=precision, cpu_threads=THREADS)
    if engine == "murmur":
        from murmur import Murmur
        from murmur_split import MurmurSplit

        kw.update(margin_s=margin, fill=opt.get("fill", "1") == "1", names=names)
        kw["floor_s"] = float(opt.get("floor", 0))
        if opt.get("recheck") == "1":
            from murmur_recheck import MurmurRecheck
            from names import expected_names, pronunciations

            dataset = os.path.basename(data)[:-4]
            window, step = float(opt.get("window", 30)), float(opt.get("step", 3))
            mm = MurmurRecheck(
                model,
                window_s=window,
                step_s=step,
                listed=expected_names(dataset),
                said=pronunciations(dataset),
                near=float(opt.get("near", 0.62)),
                **kw,
            )
            delay_of.append(mm)
        elif "second" in opt:
            from murmur_second import MurmurSecond

            mm = MurmurSecond(
                model,
                os.path.join(os.path.dirname(model), "parakeet-fp32"),
                float(opt["second"]),
                windows=opt.get("windows") == "1",
                **kw,
            )
            delay_of.append(mm)
        elif "window" in opt:
            from murmur_stitch import MurmurStitch

            window, step = float(opt["window"]), float(opt.get("step", 3))
            mm = MurmurStitch(model, window_s=window, step_s=step, **kw)
            delay_of.append(mm)
        elif "eager" in opt:
            from murmur_eager import MurmurEager

            context = opt.get("context", "1") == "1"
            mm = MurmurEager(
                model, min_piece_s=float(opt["eager"]), context=context, **kw
            )
            delay_of.append(mm)
        elif "piece" in opt:
            mm = MurmurSplit(model, max_piece_s=float(opt["piece"]), **kw)
        else:
            mm = Murmur(model, **kw)

        def run(x):
            text, again = mm.clip(x, beam_size=beam)
            retried[0] += again
            retried[1] += 1
            return text

        return run
    from faster_whisper import BatchedInferencePipeline, WhisperModel

    m = WhisperModel(model, **kw)
    opts = dict(language="en", beam_size=beam, hotwords=", ".join(names) or None)
    if engine == "fw-batched":
        m, opts["batch_size"] = BatchedInferencePipeline(m), 8
    else:
        opts["condition_on_previous_text"] = False
        opts["without_timestamps"] = mode == "clips"
    return lambda x: " ".join(s.text for s in m.transcribe(x, **opts)[0])


sound_fix = None
if opt.get("sound") == "1":  # same list, used after transcription instead of as context
    from names import expected_names, pronunciations
    from sound_names import SoundNames

    dataset = os.path.basename(data)[:-4]
    said = pronunciations(dataset) if opt.get("said") == "1" else None
    sound_fix = SoundNames(expected_names(dataset), said=said)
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
    hyps, spent, compute = [], [], 0.0
    for parts in work:
        texts = []
        for x in parts:
            t = time.perf_counter()
            text = fn(x)
            texts.append(sound_fix(text) if sound_fix else text)
            took = time.perf_counter() - t
            compute += took
            spent.append(delay_of[0].delay if delay_of else took)
        hyps.append(" ".join(texts))
    totals.append(compute)
    delays.append(spent)
if delay_of and hasattr(delay_of[0], "close"):
    delay_of[0].close()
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
            options=options,
            rechecked=getattr(delay_of[0], "checked", 0) // repeats if delay_of else 0,
            rechecks_used=getattr(delay_of[0], "changed", 0) // repeats
            if delay_of
            else 0,
            audio_s=sum(len(i["audio"]) for i in items) / 16000,
            totals=[round(x, 3) for x in totals],
            load_s=round(load_s, 2),
            ms_median=round(float(np.median(ms)), 1),
            ms_p95=round(float(np.percentile(ms, 95)), 1),
            ms_max=round(float(np.max(ms)), 1),
            retried=f"{retried[0] // repeats}/{retried[1] // repeats}",
            ram_peak_mb=round(psutil.Process().memory_info().peak_wset / 2**20),
            refs=[i["ref"] for i in items],
            hyps=hyps,
        )
    )
)
