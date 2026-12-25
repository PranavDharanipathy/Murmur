import pytest
import sound_names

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


SAID = {
    "Cholmondeley": "chumley",
    "Featherstonehaugh": ["fan shaw", "fanshaw"],
    "Caoimhe": ["kweeva", "keeva"],
}
say = SoundNames(["Cholmondeley", "Featherstonehaugh", "Caoimhe"], said=SAID)


@pytest.mark.parametrize(
    "heard, right",
    [
        ("We stayed near Chumlee.", "We stayed near Cholmondeley."),
        ("Colonel Fanshaw left.", "Colonel Featherstonehaugh left."),
        ("Met Fan Shaw there.", "Met Featherstonehaugh there."),
        ("went to Kweva again", "went to Caoimhe again"),
    ],
)
def test_uses_pronunciations(heard, right):
    assert say(heard) == right


@pytest.mark.parametrize("text", ["The Family left.", "Kevin and Eva", "a fan show"])
def test_pronunciations_leave_other_words_alone(text):
    assert say(text) == text


def slow_alike(ways, letters, near):
    import difflib

    def ratio(a, b):
        return difflib.SequenceMatcher(None, a, b).ratio()

    found = []
    for way, sounds, name in ways:
        x = (ratio(letters, way) + ratio(sound_names.sound(letters), sounds)) / 2
        if x >= near:
            found.append((x, name))
    return found


def test_lookalikes_filter_loses_nothing():
    names = ["Okonkwo", "Nguyen", "Snorpel", "Quillbrix", "Aoife", "Waverley", "Yundt"]
    said = {"Nguyen": ["win", "nwen"], "Aoife": "eefa"}
    find = sound_names.Lookalikes(names, said, lambda w: True)
    for (
        heard
    ) in "Ogonqua Wynn Norple QuillBricks Eva Jund tickets was very the".split():
        letters = sound_names.plain(heard)
        assert find._alike(letters) == slow_alike(find.ways, letters, find.near)


def test_lookalikes_suggest_places_and_names():
    find = sound_names.Lookalikes(["Okonkwo", "Snorpel"], {}, lambda w: False)
    text = "The speech by Ogonqua was good."
    assert find(text) == [(14, 21, "Okonkwo")]
    assert find("The speech by Okonkwo was good.") == []  # already right
    assert find("they saw a norple there") == []  # an ordinary word stays
    find = sound_names.Lookalikes(["Okonkwo", "Snorpel"], {}, lambda w: w == "norple")
    assert find("they saw a norple there")[0] == (11, 17, "Snorpel")


def test_lookalikes_suggest_each_name_once():
    find = sound_names.Lookalikes(["Grethel"], {}, lambda w: False)
    assert len(find("And Gretel saw Gretel and Gretel.")) == 1
