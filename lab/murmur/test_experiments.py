"""The experiment principle is enforced: rounds that break it are refused."""
import copy

import experiments
import pytest

IDEA = dict(
    name="bold",
    risk="high",
    hypothesis="h",
    expected_speedup=2.0,
    chance_of_success=0.2,
    stop_condition="slower than 1.2x",
    stop_below_speedup=1.2,
    config="clips murmur m cuda float16 1 0",
)
PLAN = dict(round=1, baseline="clips fw m cuda float16 1 0", ideas=[IDEA])


def changed(**idea):
    plan = copy.deepcopy(PLAN)
    plan["ideas"][0].update(idea)
    return plan


def test_bold_round_is_accepted():
    experiments.check(PLAN, [])


@pytest.mark.parametrize(
    "plan",
    [
        changed(risk="low"),
        changed(expected_speedup=1.1),
        changed(chance_of_success=0.9),
        changed(hypothesis=""),
        changed(stop_condition=""),
        dict(PLAN, ideas=[]),
        dict(PLAN, round=2, learned="x"),
        dict(PLAN, baseline=""),
    ],
)
def test_timid_or_unplanned_rounds_are_refused(plan):
    with pytest.raises(experiments.RoundRefused):
        experiments.check(plan, [])


def test_next_round_must_say_what_was_learned():
    log = [dict(event="summary", round=1)]
    with pytest.raises(experiments.RoundRefused):
        experiments.check(dict(PLAN, round=2), log)
    experiments.check(dict(PLAN, round=2, learned="short windows repeat"), log)


BASE = dict(ms_median=100, ms_p95=200, wer=5.0, first_ms=[[500, 700], [520, 690]])
GOOD = dict(ms_median=12, ms_p95=24, wer=4.5, first_ms=[[80, 110], [70, 100]])
PYTHON = dict(first_ms=[[90, 120], [95, 130]])


def test_failures_are_judged_not_hidden():
    def verdict(python=PYTHON, **changes):
        return experiments.judge(IDEA, dict(GOOD, **changes), BASE, python)["verdict"]

    assert verdict() == "goal met"
    for short in (dict(wer=5.0), dict(ms_median=13), dict(ms_p95=26)):
        assert verdict(**short) == "promising"
    assert verdict(wer=6.5) == "failed"
    assert verdict(ms_median=95) == "stopped"
    assert experiments.judge(IDEA, {"error": "x"}, BASE)["verdict"] == "failed"


@pytest.mark.parametrize(
    "ours, python, reason",
    [
        (
            [[80, 116], [70, 100]],
            PYTHON,
            "under 6x on 1 phrases",
        ),  # one phrase in one run
        ([[80, 110], [70, 100]], None, "not compared with the Python"),
        ([[80, 110], [70, 100]], dict(first_ms=[[79, 120]]), "slower than the Python"),
        ([[80, 110], [70, 100]], dict(first_ms=[[90]]), "not compared with the Python"),
        ([[80]], PYTHON, "same phrases"),
        (None, PYTHON, "not measured"),
    ],
)
def test_first_text_must_hold_for_every_phrase(ours, python, reason):
    v = experiments.judge(IDEA, dict(GOOD, first_ms=ours), BASE, python)
    assert v["verdict"] == "promising" and reason in v["reason"]


def test_winner_is_not_chosen_by_speed_alone():
    fast = dict(speedup=9.0, speedup_p95=2.0, wer_loss=0.9)
    close = dict(speedup=8.2, speedup_p95=8.1, wer_loss=0.1)
    accurate = dict(speedup=8.2, speedup_p95=7.9, wer_loss=-0.2)
    assert max(fast, close, accurate, key=experiments.rank) == accurate
    assert experiments.rank(close) > experiments.rank(fast)


def fake_round(monkeypatch, tmp_path, wers):
    """Run a round with invented results. Returns the log and the configs measured."""
    seen = []

    def measure(config, data, repeats, limit):
        seen.append(config)
        speed = 30 if "slow" not in config else 90
        r = dict(ms_median=100 if config == "base" else speed, wer=wers[len(seen) - 1])
        return dict(r, ms_p95=r["ms_median"] * 2, retried="0/1", gpu_mb=1)

    monkeypatch.setattr(experiments, "measure", measure)
    monkeypatch.setattr(experiments, "LOG", str(tmp_path / "log.jsonl"))
    log = []
    monkeypatch.setattr(experiments, "append", log.append)
    monkeypatch.setattr(experiments, "read_log", lambda *a: [])
    ideas = [
        dict(IDEA, name="a", config="a"),
        dict(IDEA, name="slow", config="slow"),
        dict(IDEA, name="c", config="c"),
        dict(IDEA, name="last", config="x", add_to_most_accurate="window=5"),
    ]
    gate = dict(name="g", config="gate", max_ratio=0.9, rule="r")
    experiments.run(dict(round=1, baseline="base", gate=gate, ideas=ideas))
    return log, seen


def test_gate_ends_the_round(monkeypatch, tmp_path):
    log, seen = fake_round(monkeypatch, tmp_path, [2.0, 1.9])
    assert seen == ["base", "gate"]
    assert log[-1]["event"] == "summary" and log[-1]["winner"] is None


def test_last_idea_builds_on_the_most_accurate_fast_one(monkeypatch, tmp_path):
    # "slow" is the most accurate but too slow, so "c" is used
    _, seen = fake_round(monkeypatch, tmp_path, [2.0, 1.8, 1.9, 1.2, 1.5, 1.6])
    assert seen[-1] == "c,window=5"
