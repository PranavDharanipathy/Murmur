"""Speed on a busy computer: the same phrases with the processor, graphics card or both busy.

usage (openai environment): load.py OUT.jsonl MINUTES SET.pkl NAME="CONFIG" NAME="CONFIG" ...

Both engines run under the same load, one after the other, and the order is swapped in the
second pass. The load is made only by programs started here. Each of them ends by itself
after LIMIT_S, even if this script is killed. Before every load the computer is checked, and
nothing starts while other work is already using it heavily.
"""
import json
import os
import subprocess
import sys
import time

import psutil

HERE = os.path.dirname(os.path.abspath(__file__))
LIMIT_S = 300  # no load lasts longer than this
BUSY = 35  # percent of the processor already in use by others: too much to start

CPU = """
import sys, time
end = time.time() + float(sys.argv[1])
while time.time() < end:
    sum(range(20000))
"""
GPU = """
import sys, time, torch
end = time.time() + float(sys.argv[1])
x = torch.randn(3000, 3000, device="cuda", dtype=torch.float16)
print("ready", flush=True)
while time.time() < end:
    for _ in range(8):
        x = (x @ x).clamp(-1, 1)
    torch.cuda.synchronize()
"""


def others():
    """Why not to start: other heavy work on this computer, or None."""
    names = []
    for p in psutil.process_iter(["pid", "name", "cmdline"]):
        try:
            p.cpu_percent()
            names.append(p)
        except psutil.Error:
            pass
    psutil.cpu_percent()
    time.sleep(3)
    total, heavy = psutil.cpu_percent(), []
    for p in names:
        try:
            share = p.cpu_percent() / psutil.cpu_count()
            line = " ".join(p.info["cmdline"] or []).lower()
            if "huxstr" in line and share > 1:
                return f"Huxstr is working ({p.info['name']})"
            if share > 15 and p.info["name"] != "System Idle Process":
                heavy.append(p.info["name"])
        except psutil.Error:
            pass
    if heavy:
        return "already busy with " + ", ".join(sorted(set(heavy)))
    return f"the processor is already {total:.0f}% busy" if total > BUSY else None


def start(kind):
    """Start the load programs. Returns them, so only these are ever stopped."""
    jobs = []
    if kind in ("processor", "both"):
        for _ in range(psutil.cpu_count()):
            jobs.append(subprocess.Popen([sys.executable, "-c", CPU, str(LIMIT_S)]))
    if kind in ("graphics card", "both"):
        p = subprocess.Popen(
            [sys.executable, "-c", GPU, str(LIMIT_S)], stdout=subprocess.PIPE, text=True
        )
        p.stdout.readline()  # wait until it is really running
        jobs.append(p)
    return jobs


def stop(jobs):
    for p in jobs:
        try:
            for child in psutil.Process(p.pid).children(recursive=True):
                child.kill()
        except psutil.Error:
            pass
        p.kill()
        p.wait()


def main():
    out, minutes, data = sys.argv[1], float(sys.argv[2]), sys.argv[3]
    configs = [a.split("=", 1) for a in sys.argv[4:]]
    loaded, tmp = 0.0, out + ".tmp"
    for turn in (0, 1):
        for kind in ("idle", "processor", "graphics card", "both"):
            for name, config in configs if turn == 0 else configs[::-1]:
                for _ in range(10):
                    reason = others()
                    if reason is None:
                        break
                    print(f"waiting: {reason}", flush=True)
                    time.sleep(60)
                else:
                    raise SystemExit("other work kept running, so the test stopped")
                if kind != "idle" and loaded + LIMIT_S > 60 * minutes:
                    raise SystemExit(f"load budget used: {loaded / 60:.0f} min")
                if os.path.exists(tmp):
                    os.remove(tmp)
                began = time.time()
                jobs = start(kind) if kind != "idle" else []
                test = subprocess.Popen(
                    [
                        sys.executable,
                        os.path.join(HERE, "run_all.py"),
                        data,
                        tmp,
                        "1",
                        config,
                    ],
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
                try:
                    test.wait(LIMIT_S - 15)
                except subprocess.TimeoutExpired:
                    stop([test])  # with everything it started
                lasted = all(p.poll() is None for p in jobs)  # load ran to the end
                stop(jobs)
                if kind != "idle":
                    loaded += time.time() - began
                if not os.path.exists(tmp):
                    print(f"{kind:14s} {name:16s} FAILED or too slow", flush=True)
                    continue
                with open(tmp, encoding="utf-8") as f:
                    r = json.loads(f.readline())
                r.pop("hyps")
                r.update(load=kind, name=name, turn=turn, load_lasted=lasted)
                with open(out, "a", encoding="utf-8") as f:
                    f.write(json.dumps(r) + "\n")
                print(
                    f"{kind:14s} {name:16s} median {r['ms_median']:7.1f}  "
                    f"p95 {r['ms_p95']:7.1f}  slowest {r['ms_max']:7.1f} ms  "
                    f"WER {r['wer']:5.2f}%  load held {lasted}",
                    flush=True,
                )
                time.sleep(20)
    if os.path.exists(tmp):
        os.remove(tmp)
    print(f"time under load: {loaded / 60:.1f} min")


if __name__ == "__main__":
    main()
