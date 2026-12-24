"""Run mbench.py configurations one at a time and score them. Use the openai environment.

usage: run_all.py SET.pkl OUT.jsonl REPEATS "MODE ENGINE MODEL DEVICE PRECISION BEAM OPTIONS"...
Word error uses OpenAI's English normalizer. Names and other rare words are scored on their
own (see names.py). GPU memory is the peak over the level just
before the run started, so other programs are subtracted if they stay constant.
"""
import json
import os
import subprocess
import sys
import threading
import time

import jiwer

from names import score
from whisper.normalizers import EnglishTextNormalizer

here = os.path.dirname(os.path.abspath(__file__))
venvs = os.path.abspath(os.path.join(here, "..", "..", ".."))
SMI = ["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"]
norm = EnglishTextNormalizer()
data, out, repeats = sys.argv[1:4]


def used():
    return int(subprocess.run(SMI, capture_output=True, text=True).stdout.split()[0])


for config in sys.argv[4:]:
    mode, engine, model, device, precision, beam, options = config.split()
    torch_engines = (
        "openai",
        "murmur-torch",
        "nano",
        "nano_lean",
        "ultra",
        "murmur-nano",
    )
    env = "venv-oa" if engine in torch_engines else "venv-fw"
    child = dict(os.environ)
    if (
        engine == "parakeet" and device == "cuda"
    ):  # GPU build, using PyTorch's CUDA files
        env = "venv-sherpa"
        cuda = os.path.join(venvs, "venv-oa", "Lib", "site-packages", "torch", "lib")
        child["PATH"] = cuda + os.pathsep + child["PATH"]
    python = os.path.join(venvs, env, "Scripts", "python.exe")
    time.sleep(float(os.environ.get("COOLDOWN", "0")))  # let the laptop cool first
    before = used()
    peak = [before]
    poll = subprocess.Popen(
        SMI + ["-lms", "100"],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )

    def watch(p=poll, top=peak):
        for line in p.stdout:
            if line.strip().isdigit():
                top[0] = max(top[0], int(line))

    thread = threading.Thread(target=watch)
    thread.start()
    r = subprocess.run(
        [python, os.path.join(here, "mbench.py"), data, *config.split(), repeats],
        capture_output=True,
        text=True,
        encoding="utf-8",
        env=child,
    )
    poll.kill()
    thread.join()
    line = next((x for x in r.stdout.splitlines() if x.startswith("JSON")), None)
    if line is None:
        print(f"{config}: FAILED rc={r.returncode}\n{r.stderr[-1500:]}", flush=True)
        continue
    d = json.loads(line[4:])
    refs = [norm(x) for x in d["refs"]]
    d["wer"] = round(100 * jiwer.wer(refs, [norm(x) for x in d["hyps"]]), 2)
    d["words"] = sum(len(x.split()) for x in refs)
    d.update(score(d["set"], refs, [norm(x) for x in d["hyps"]], norm))
    d["gpu_mb"] = peak[0] - before if device == "cuda" else None
    d["gpu_before_mb"] = before
    if device == "cuda" and d["gpu_mb"] < 200:
        print(f"{config}: FAILED ran on the processor, not the GPU", flush=True)
        continue
    del d["refs"]
    with open(out, "a", encoding="utf-8") as f:
        f.write(json.dumps(d, ensure_ascii=False) + "\n")
    best = min(d["totals"])
    print(
        f"{config:62s} total {best:7.2f}s  x{d['audio_s'] / best:6.1f}  "
        f"WER {d['wer']:5.2f}%  names {d['names_right']}/{d['names_total']} "
        f"false {d['names_false']}  rare {d['rare_right']}/{d['rare_total']}  "
        f"median {d['ms_median']:7.1f}  p95 {d['ms_p95']:7.1f} ms  "
        f"retried {d['retried']}  GPU {d['gpu_mb']}  RAM {d['ram_peak_mb']}",
        flush=True,
    )
