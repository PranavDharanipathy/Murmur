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
