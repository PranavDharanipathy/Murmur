import numpy as np

from live import read_names


def test_reads_names_and_pronunciations():
    names, said = read_names("Kaliko\n\n Caoimhe = kweeva, keeva \nSean=")
    assert names == ["Kaliko", "Caoimhe", "Sean"]
    assert said == {"Caoimhe": ["kweeva", "keeva"]}


def test_detector_hears_silence_as_silence():
    from live import BLOCK, SpeechDetector

    detect = SpeechDetector()
    assert max(detect(np.zeros(BLOCK, np.float32)) for _ in range(20)) < 0.3


def test_awake_pokes_only_during_speech_and_not_after_real_work():
    from live import Awake

    pokes = []
    a = Awake(lambda: pokes.append(1))
    assert not a.heard(False, 0.0)
    assert a.heard(True, 0.1)
    assert not a.heard(True, 0.4)
    assert a.heard(True, 0.6)
    a.worked(0.9)
    assert not a.heard(True, 1.2)
    assert not a.heard(False, 5.0)
    assert len(pokes) == 2
