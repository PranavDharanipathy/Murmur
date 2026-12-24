"""The corrector's timing and its way back to Murmur's text, with stand-ins."""
import time

import murmur_live
import numpy as np

from corrector import CorrectedPath
from test_murmur_live import PAUSE, TALK, FakeDraft


def play(monkeypatch, nano, speech, wait=1.0):
    monkeypatch.setattr(murmur_live, "Draft", FakeDraft)
    monkeypatch.setattr(FakeDraft, "PASS_S", 0.02)
    live = CorrectedPath(None, nano)
    start = time.perf_counter()
    for i, v in enumerate(speech):
        time.sleep(max(0, start + (i + 1) * 0.032 - time.perf_counter()))
        live.feed(np.zeros(512, np.float32), v, time.perf_counter())
    time.sleep(wait)
    live.close()
    return live.done


def slow(sound):
    time.sleep(0.6)
    return "nano wrote this", 600.0


def test_nano_settles_and_murmur_shows_first(monkeypatch):
    (p,) = play(monkeypatch, slow, TALK + PAUSE)
    assert p["events"][0][0] == "first" and p["events"][0][2] < 90
    assert p["settled"][1] == "nano wrote this"
    assert 850 < p["settled"][2] < 1100


def test_the_next_phrase_does_not_wait_for_nano(monkeypatch):
    short = [0.9] * 14
    one, two = play(monkeypatch, slow, TALK + PAUSE + short + PAUSE, wait=1.5)
    assert two["events"][0][2] < 90  # while Nano still works on the first phrase
    assert one["settled"][1] == two["settled"][1] == "nano wrote this"


def test_murmurs_text_stays_when_nano_fails(monkeypatch):
    for text in ("", "   ", "and so and so and so and so on"):
        (p,) = play(monkeypatch, lambda s, t=text: (t, 1.0), TALK + PAUSE, wait=0.3)
        assert p["settled"][3]["source"] == "murmur"
        assert p["settled"][1].startswith("heard")
