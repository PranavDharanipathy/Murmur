import pytest
from names_step import NamesStep, whole_words

USUAL = set(
    "the road was closed all day we met at station had coffee with on tuesday first prize went to again please install before you begin can ask about rain martha i john king fire out is".split()
)
step = NamesStep(
    {
        "Niamh": ["neev"],
        "Featherstonehaugh": ["fanshaw"],
        "Kasplo": [],
        "Quillbrix": [],
        "Reighn": ["rain"],
        "Němeček": [],
    },
    common=lambda w: w.lower() in USUAL,
)


@pytest.mark.parametrize(
    "heard, right",
    [
        ("I had coffee with Neve on Tuesday.", "I had coffee with Niamh on Tuesday."),
        ("We met Fan Shaw at the station.", "We met Featherstonehaugh at the station."),
        (
            "Please install Casplow, before you begin.",
            "Please install Kasplo, before you begin.",
        ),
        ("We met quill bricks again.", "We met Quillbrix again."),
        (
            "The first prize went to Casplo's road.",
            "The first prize went to Kasplo's road.",
        ),
        ("We met Nemecek again.", "We met Němeček again."),
    ],
)
def test_puts_the_name_in(heard, right):
    assert step(heard) == right


@pytest.mark.parametrize(
    "text",
    [
        "The rain was out again.",
        "Rain closed the road.",
        "I met Niamh on Tuesday.",
        "Can you ask John about the fire?",
        "",
        "The road was closed. All day.",
    ],
)
def test_leaves_other_text_alone(text):
    assert step(text) == text


def test_two_names_that_sound_alike_are_left():
    assert (
        NamesStep({"Catherine": [], "Katharine": []})("We met Cathryn again")
        == "We met Cathryn again"
    )


def test_learns_from_what_was_written():
    s = NamesStep({"Xochitl": []})
    s.learn("Xochitl", "soh cheel")
    assert s("I met So Cheel again") == "I met Xochitl again"


def test_everyday_words_from_a_tokenizer():
    common = whole_words(lambda t: [0] if t == " fire" else [0, 1])
    assert common("fire") and not common("casplo")
