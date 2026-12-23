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


def test_failures_are_judged_not_hidden():
    base = dict(ms_median=100, ms_p95=200, wer=5.0)
    good = dict(ms_median=25, ms_p95=45, wer=4.5)
    assert experiments.judge(IDEA, good, base)["verdict"] == "goal met"
    for short in (dict(wer=5.0), dict(ms_median=30), dict(ms_p95=60)):
        verdict = experiments.judge(IDEA, dict(good, **short), base)["verdict"]
        assert verdict == "promising"
    assert experiments.judge(IDEA, dict(good, wer=6.5), base)["verdict"] == "failed"
    assert experiments.judge(IDEA, dict(good, ms_median=95), base)["verdict"] == (
        "stopped"
    )
    assert experiments.judge(IDEA, {"error": "x"}, base)["verdict"] == "failed"
