"""The live path's timing, with a stand-in for the model. (openai environment)"""
import time

import numpy as np
import pytest

murmur_live = pytest.importorskip("murmur_live")


class FakeDraft:
    """Every pass takes PASS_S and returns how much sound it heard."""

    PASS_S = 0.02

    def __init__(self, *args):
        self.n = 0

    def run(self, sound, may_move=True, stop=None):
        time.sleep(self.PASS_S)
        self.n = len(sound)
        return f"heard {self.n / 16000:.2f}", 0, 1

    def state(self):
        return dict(n=self.n)


def play(monkeypatch, pass_s, speech, **kw):
    monkeypatch.setattr(murmur_live, "Draft", FakeDraft)
    monkeypatch.setattr(FakeDraft, "PASS_S", pass_s)
    shown = []
    live = murmur_live.LivePath(None, lambda *a: shown.append(a), **kw)
    start = time.perf_counter()
    for i, v in enumerate(speech):
        time.sleep(max(0, start + (i + 1) * 0.032 - time.perf_counter()))
        live.feed(np.zeros(512, np.float32), v, time.perf_counter())
    time.sleep(0.5)
    live.close()
    return [(kind, round(ms)) for kind, _, ms, _ in shown]


TALK, PAUSE = [0.9] * 40, [0.1] * 14


def test_quick_passes_answer_soon_after_the_last_sound(monkeypatch):
    shown = play(monkeypatch, 0.02, TALK + PAUSE)
    assert [k for k, _ in shown] == ["first", "settled"]
    assert shown[0][1] < 90


def test_slow_passes_are_covered_by_the_deadline(monkeypatch):
    shown = play(monkeypatch, 0.15, TALK + PAUSE)
    assert shown[0][0] == "late" and 90 <= shown[0][1] < 130


def test_talking_on_drops_the_early_text(monkeypatch):
    shown = play(monkeypatch, 0.02, TALK + [0.1] * 4 + TALK + PAUSE)
    assert [k for k, _ in shown].count("settled") == 1
