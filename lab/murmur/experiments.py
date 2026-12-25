"""Murmur experiment runner.

CORE PRINCIPLE: be bold, on the record. Every round must contain at least one high-risk
idea: one that will probably fail but would be a big win if it works. This is enforced
below, not just advised. A round is refused unless

* at least one idea has risk "high" with an expected speedup of BOLD_GAIN or more,
* every idea states its hypothesis, expected speedup, chance of success and stop
  condition BEFORE it runs (the plan is hashed and logged first),
* the previous round is finished, and this round says what it learned from it.

"Risk" means the idea may fail. It never means risk to the computer or anyone's files:
ideas are only benchmark configurations, run in their own process with a time limit.

Every outcome is appended to the log, including failures and crashes. Settings are chosen
on the tuning speakers; only a round's winner is then measured on the final speakers.

usage (openai environment, from the repo root):
  experiments.py run ROUND.json     run a round on the tuning set
  experiments.py final ROUND.json   measure the round's winner on the final set
  experiments.py log                show everything tried so far
"""
import datetime
import hashlib
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
LOG = os.path.join(HERE, "..", "results", "experiments.jsonl")
SPEECH = os.path.join(HERE, "..", "..", "..", "speech")

BOLD_GAIN = 1.5  # a high-risk idea must aim at least this far beyond the current best
# Times faster than faster-whisper, each on the median phrase and on the slowest 5%:
GOAL = 8.0  # the whole phrase
# From the last sound to the first text, measured live. This one holds for EVERY phrase in
# every run, and every phrase must also beat the Python Murmur.
FIRST_TEXT_GOAL = 6.0
# The goal also needs FEWER word errors than faster-whisper on the same phrases. An idea
# up to this many points worse is kept as a building block, but never counts as a success.
MAX_WER_LOSS = 1.0
REQUIRED = {
    "name": str,
    "risk": str,
    "hypothesis": str,
    "expected_speedup": (int, float),
    "chance_of_success": (int, float),
    "stop_condition": str,
    "stop_below_speedup": (int, float),
    "config": str,
}


class RoundRefused(ValueError):
    """The round breaks the experiment principle and must not run."""


def read_log(path=LOG):
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


def append(entry, path=LOG):
    entry["time"] = datetime.datetime.now(datetime.timezone.utc).isoformat(
        "T", "seconds"
    )
    with open(path, "a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")


def plan_hash(plan):
    return hashlib.sha256(json.dumps(plan, sort_keys=True).encode()).hexdigest()[:16]


def check(plan, log):
    """Raise RoundRefused unless the plan follows the principle."""
    ideas = plan.get("ideas") or []
    for idea in ideas:
        for key, kind in REQUIRED.items():
            if not isinstance(idea.get(key), kind) or idea[key] == "":
                raise RoundRefused(f"idea {idea.get('name')!r} must state {key!r}")
        if idea["risk"] not in ("low", "medium", "high"):
            raise RoundRefused(f"unknown risk {idea['risk']!r}")
        if not 0 < idea["chance_of_success"] < 1:
            raise RoundRefused("chance_of_success must be between 0 and 1")
    bold = [
        i for i in ideas if i["risk"] == "high" and i["expected_speedup"] >= BOLD_GAIN
    ]
    if not bold:
        raise RoundRefused(
            f"no high-risk idea aiming for {BOLD_GAIN}x or more: add a bolder one"
        )
    if any(i["chance_of_success"] > 0.5 for i in bold):
        raise RoundRefused("an idea more likely than not to work is not high-risk")
    if len({i["name"] for i in ideas}) != len(ideas):
        raise RoundRefused("idea names must be unique")
    number = plan.get("round")
    done = {e["round"] for e in log if e["event"] == "summary"}
    if number != max(done, default=0) + 1:
        raise RoundRefused(f"next round is {max(done, default=0) + 1}, not {number}")
    if number > 1 and not plan.get("learned"):
        raise RoundRefused("state in 'learned' what the previous round taught")
    if not plan.get("baseline"):
        raise RoundRefused("every round needs the faster-whisper 'baseline' config")


def measure(config, data, repeats, limit_s):
    """Run one configuration in its own process; never raises for a failed idea."""
    out = os.path.join(SPEECH, "last-run.jsonl")
    if os.path.exists(out):
        os.remove(out)
    args = [os.path.join(HERE, "run_all.py"), data, out, str(repeats), config]
    p = subprocess.Popen(
        [sys.executable, *args],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    try:
        printed = p.communicate(timeout=limit_s)[0]
    except subprocess.TimeoutExpired:
        # Stop everything this run started, or the wait for its output never ends.
        stop = ["taskkill", "/F", "/T", "/PID", str(p.pid)]
        subprocess.run(stop, capture_output=True)
        return {"error": f"stopped after {limit_s} s"}
    if not os.path.exists(out):
        # Keep only the last line: tracebacks contain local folder names.
        lines = printed.strip().splitlines()
        return {"error": lines[-1][:200] if lines else f"exit code {p.returncode}"}
    result = read_log(out)[0]
    del result["hyps"]
    return result


def judge_first_text(result, base, python):
    """Scores, and what is missing. `first_ms` holds one list per run, a time per phrase."""
    ours, theirs = result.get("first_ms"), base.get("first_ms")
    if not ours or not theirs:
        return {}, "first text not measured"
    if len({len(run) for run in ours + theirs}) != 1:
        return {}, "first text not measured on the same phrases"
    slowest = [max(times) for times in zip(*ours)]  # our worst run of each phrase
    quickest = [min(times) for times in zip(*theirs)]  # against their best
    worst = min(t / o for t, o in zip(quickest, slowest))
    scores = dict(first_text_worst=round(worst, 2))
    if worst < FIRST_TEXT_GOAL:
        short = sum(t / o < FIRST_TEXT_GOAL for t, o in zip(quickest, slowest))
        return scores, f"first text under {FIRST_TEXT_GOAL:g}x on {short} phrases"
    old = (python or {}).get("first_ms")
    if not old or {len(run) for run in old} != {len(slowest)}:
        return scores, "first text not compared with the Python Murmur"
    behind = sum(o >= p for o, p in zip(slowest, [min(t) for t in zip(*old)]))
    scores["first_text_behind_python"] = behind
    return scores, f"slower than the Python Murmur on {behind}" if behind else ""


def judge(idea, result, base, python=None):
    if "error" in result:
        return dict(verdict="failed", reason=result["error"])
    speed = base["ms_median"] / result["ms_median"]
    tail = base["ms_p95"] / result["ms_p95"]
    loss = result["wer"] - base["wer"]
    scores = dict(
        speedup=round(speed, 2), speedup_p95=round(tail, 2), wer_loss=round(loss, 2)
    )
    if loss > MAX_WER_LOSS:
        return dict(verdict="failed", reason="too many extra word errors", **scores)
    if speed < idea["stop_below_speedup"]:
        return dict(verdict="stopped", reason=idea["stop_condition"], **scores)
    missing = []
    if speed < GOAL or tail < GOAL:
        missing.append(f"not yet {GOAL:g}x")
    first, reason = judge_first_text(result, base, python)
    scores.update(first)
    if reason:
        missing.append(reason)
    if loss >= 0:
        missing.append("not more accurate than faster-whisper")
    if missing:
        return dict(verdict="promising", reason=", ".join(missing), **scores)
    return dict(verdict="goal met", reason="", **scores)


def rank(verdict):
    """More parts of the goal met is better, then fewer word errors. Not speed alone."""
    parts = (
        (verdict["speedup"] >= GOAL)
        + (verdict["speedup_p95"] >= GOAL)
        + (verdict["wer_loss"] < 0)
        + (verdict.get("first_text_worst", 0) >= FIRST_TEXT_GOAL)
        + (verdict.get("first_text_behind_python", 1) == 0)
    )
    return parts, -verdict["wer_loss"]


def show(label, r):
    if "error" in r:
        print(f"  {label:44s} ERROR {r['error']}", flush=True)
        return
    print(
        f"  {label:44s} median {r['ms_median']:6.1f}  p95 {r['ms_p95']:6.1f} ms  "
        f"WER {r['wer']:5.2f}%  retried {r['retried']}  GPU {r['gpu_mb']} MB",
        flush=True,
    )


def run(plan):
    check(plan, read_log())
    digest = plan_hash(plan)
    append(dict(event="plan", round=plan["round"], plan_hash=digest, plan=plan))
    data = os.path.join(SPEECH, plan.get("tuning_set", "tuning") + ".pkl")
    limit = plan.get("limit_s", 180)
    base = measure(plan["baseline"], data, plan.get("repeats", 3), limit)
    show("faster-whisper baseline", base)
    if "error" in base:
        raise SystemExit("baseline failed, round not started")
    append(dict(event="baseline", round=plan["round"], result=base))
    gate = plan.get("gate")
    if gate:  # a cheap first test that can end the round
        first = measure(gate["config"], data, plan.get("repeats", 3), limit)
        show(f"[gate] {gate['name']}", first)
        passed = (
            "error" not in first and first["wer"] <= base["wer"] * gate["max_ratio"]
        )
        append(dict(event="gate", round=plan["round"], passed=passed, result=first))
        print("      ->", "passed" if passed else f"stopped the round: {gate['rule']}")
        if not passed:
            append(dict(event="summary", round=plan["round"], winner=None))
            print("winner on the tuning set: None")
            return
    kept, tried = [], []
    for idea in plan["ideas"]:
        if "add_to_most_accurate" in idea:  # builds on the best idea so far
            if not tried:
                print(f"  {idea['name']}: skipped, nothing before it was fast enough")
                append(dict(event="skipped", round=plan["round"], idea=idea["name"]))
                continue
            best = max(tried)[1]
            idea = dict(idea, config=best + "," + idea["add_to_most_accurate"])
        result = measure(idea["config"], data, plan.get("repeats", 3), limit)
        verdict = judge(idea, result, base)
        append(
            dict(
                event="result",
                round=plan["round"],
                plan_hash=digest,
                idea=idea["name"],
                risk=idea["risk"],
                expected_speedup=idea["expected_speedup"],
                config=idea["config"],
                result=result,
                **verdict,
            )
        )
        show(f"[{idea['risk']}] {idea['name']}", result)
        print(
            f"      -> {verdict['verdict']} {verdict.get('speedup', '-')}x "
            f"(expected {idea['expected_speedup']}x) {verdict['reason']}"
        )
        if verdict["verdict"] in ("promising", "goal met"):
            kept.append((*rank(verdict), idea["name"], idea["config"]))
            tried.append((-verdict["wer_loss"], idea["config"]))
    winner = max(kept, default=None)
    append(
        dict(
            event="summary",
            round=plan["round"],
            winner=winner and dict(name=winner[2], config=winner[3]),
            goal_parts_met=winner and winner[0],
        )
    )
    print("winner on the tuning set:", winner and winner[2])


def final(plan):
    """Measure the winner once on the final speakers, next to a fresh baseline."""
    log = read_log()
    number = plan["round"]
    winner = [e for e in log if e["event"] == "summary" and e["round"] == number][-1][
        "winner"
    ]
    if winner is None:
        raise SystemExit("this round has no winner")
    data = os.path.join(SPEECH, plan.get("final_set", "final") + ".pkl")
    base = measure(plan["baseline"], data, 3, 600)
    result = measure(winner["config"], data, 3, 600)
    show("faster-whisper baseline", base)
    show(winner["name"], result)
    verdict = judge({"stop_below_speedup": 0, "stop_condition": ""}, result, base)
    append(
        dict(
            event="final",
            round=number,
            idea=winner["name"],
            config=winner["config"],
            baseline=base,
            result=result,
            **verdict,
        )
    )
    print(verdict)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1:] == ["log"]:
        for e in read_log():
            if e["event"] in ("result", "final"):
                print(
                    f"{e['event']:6s} round {e['round']} {e['idea']:44s} "
                    f"{e['verdict']:10s} {e.get('speedup', '-')}x "
                    f"WER {e.get('wer_loss', '-')} {e['reason']}"
                )
        return
    command, path = sys.argv[1:3]
    with open(path, encoding="utf-8") as f:
        plan = json.load(f)
    {"run": run, "final": final}[command](plan)


if __name__ == "__main__":
    main()
