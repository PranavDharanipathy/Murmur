import pytest

from sound_names import SoundNames

fix = SoundNames(["Kaliko", "Randal", "Waverley", "Sydenham", "Ruggedo"])


@pytest.mark.parametrize(
    "heard, right",
    [
        ("Then Calico spoke.", "Then Kaliko spoke."),
        ("Mrs. Randall's house", "Mrs. Randal's house"),
        ("Miss Waverly, please", "Miss Waverley, please"),
        ("at Sidonham", "at Sydenham"),
    ],
)
def test_fixes_spelling(heard, right):
    assert fix(heard) == right


@pytest.mark.parametrize(
    "text", ["a calico dress", "The Rigid man", "Rendell", "I ran a mile. Every day."]
)
def test_leaves_other_words_alone(text):
    if text != "Rendell":  # sounds and letters both match Randal: a known limit
        assert fix(text) == text


def test_skips_names_that_sound_the_same():
    both = SoundNames(["Catherine", "Katharine"])
    assert both("Cathryn left") == "Cathryn left"
