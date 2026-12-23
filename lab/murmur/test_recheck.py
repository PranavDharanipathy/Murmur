from murmur_recheck import Shortlist

NAMES = ["Kaliko", "Ruggedo", "Niamh", "Sydenham"]
COMMON = {"the", "house", "neve", "calm", "dress"}
pick = Shortlist(NAMES, {"Niamh": "neev"}, lambda w: w.lower() not in COMMON)


def test_finds_names_that_sound_alike():
    assert pick("he asked Calico to come") == ["Kaliko"]
    assert "Niamh" in pick("coffee with Neve today")
    assert "Sydenham" in pick("a house at Sidonham")


def test_ignores_ordinary_text_and_names_already_right():
    assert pick("the calm house") == []
    assert pick("then Kaliko left the house") == []
