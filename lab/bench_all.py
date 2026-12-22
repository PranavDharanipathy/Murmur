"""Run bench_one.py configurations one after another, sampling GPU memory.

usage: bench_all.py OUT.jsonl REPEATS THREADS "engine model device precision" ...
                    -- AUDIO.npy@LANG ...
"""
import json
import os
import subprocess
import sys
import threading

lab = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
out_path, repeats, threads = sys.argv[1:4]
rest = sys.argv[4:]
cut = rest.index("--")
configs, audio = rest[:cut], rest[cut + 1 :]


def gpu(field):
    r = subprocess.run(
        ["nvidia-smi", f"--query-gpu={field}", "--format=csv,noheader,nounits"],
        capture_output=True,
        text=True,
    )
    return int(float(r.stdout.strip()))


for config in configs:
    engine, model, device, precision = config.split()
    py = os.path.join(
        lab, "venv-oa" if engine == "openai" else "venv-fw", "Scripts", "python.exe"
    )
    before = gpu("memory.used")
    peak, stop = [before], threading.Event()

    def poll():
        p = subprocess.Popen(
            [
                "nvidia-smi",
                "--query-gpu=memory.used",
                "--format=csv,noheader,nounits",
                "-lms",
                "100",
            ],
            stdout=subprocess.PIPE,
            text=True,
        )
        for line in p.stdout:
            peak[0] = max(peak[0], int(line))
            if stop.is_set():
                break
        p.kill()

    th = threading.Thread(target=poll)
    if device == "cuda":
        th.start()
    r = subprocess.run(
        [
            py,
            os.path.join(os.path.dirname(os.path.abspath(__file__)), "bench_one.py"),
            engine,
            model,
            device,
            precision,
            threads,
            repeats,
            *audio,
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    stop.set()
    if device == "cuda":
        th.join()
    line = next((x for x in r.stdout.splitlines() if x.startswith("JSON")), None)
    if line is None:
        print(f"{config}: FAILED rc={r.returncode}\n{r.stderr[-1500:]}")
        continue
    d = json.loads(line[4:])
    if device == "cuda":
        d["gpu_before_mb"], d["gpu_peak_delta_mb"] = before, peak[0] - before
    with open(out_path, "a", encoding="utf-8") as f:
        f.write(json.dumps(d, ensure_ascii=False) + "\n")
    print(
        f"{config:34s} load {d['load_s']:5.1f}s RAM {d['ram_peak_mb']:5d} MB"
        f" GPU +{d.get('gpu_peak_delta_mb', 0):5d} MB  "
        + "  ".join(f"{k}: {v['times']}" for k, v in d["runs"].items()),
        flush=True,
    )
