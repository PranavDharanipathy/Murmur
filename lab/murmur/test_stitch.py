from murmur_stitch import join


def test_joins_in_the_middle_of_the_shared_words():
    a = "we went down to the old mill by the ri".split()
    b = "the old mill by the river and sat down".split()
    text = " ".join(join(a, b))
    assert text == "we went down to the old mill by the river and sat down"


def test_ignores_case_and_punctuation():
    a = "I saw Ann, and she smiled.".split()
    b = "And she smiled at me.".split()
    assert " ".join(join(a, b)) == "I saw Ann, and she smiled at me."


def test_refuses_to_guess_without_agreement():
    assert join("one two three".split(), "four five six".split()) is None
    assert join("one two three".split(), []) is None
