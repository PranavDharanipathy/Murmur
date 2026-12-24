"""Do slow phrases start on a sleepy graphics card? usage: read_clock.py REPLAY.txt..."""
import json
import sys

import numpy as np

for path in sys.argv[1:]:
    with open(path, encoding="utf-8") as f:
        d = json.loads([x for x in f if x.startswith("JSON")][0][4:])
    rows = d["detail"]
    ms = np.array([r[1] for r in rows])
    mhz = np.array([r[2] for r in rows])
    cpu = np.array([r[4] for r in rows])
    print(
        f"{path}: {len(rows)} phrases, awake {d['awake']}, tiny runs {d['pokes']}, "
        f"median {np.median(ms):.0f}, slowest 5% {np.percentile(ms, 95):.0f}, "
        f"slowest {ms.max():.0f} ms, power {d['power_mean_w']} W"
    )
    link = float(np.corrcoef(ms, mhz)[0, 1]) if mhz.std() else 0.0
    other = float(np.corrcoef(ms, cpu)[0, 1]) if cpu.std() else 0.0
    print(f"  link between work time and clock: {link:.2f} (-1 would be perfect)")
    print(
        f"  link between work time and processor use: {other:.2f} (1 would be perfect)"
    )
    for name, pick in (("slow, over 100 ms", ms > 100), ("fast", ms <= 100)):
        if pick.any():
            states = [r[3] for r, p in zip(rows, pick) if p]
            count = {s: states.count(s) for s in sorted(set(states))}
            print(
                f"  {name}: {pick.sum()}, clock {np.median(mhz[pick]):.0f} MHz, {count}, "
                f"processor {np.median(cpu[pick]):.0f}% busy"
            )
    for lo, hi in ((0, 2.6), (2.6, 5), (5, 16)):
        s = np.array([lo <= r[0] < hi for r in rows])
        if s.any():
            print(
                f"  {lo}-{hi} s: {s.sum()}, median {np.median(ms[s]):.0f} ms, "
                f"clock {np.median(mhz[s]):.0f} MHz"
            )
