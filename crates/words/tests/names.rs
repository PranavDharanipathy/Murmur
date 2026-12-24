//! Ported from test_names_step.py and test_sound_names.py in lab/murmur, and tests of names.py.

use std::path::Path;

use words::errors::{WordErrors, align, equal_words};
use words::names::NameLists;
use words::names_step::{NamesStep, whole_words};
use words::normalizer::normalize;
use words::sound_names::{Lookalikes, SoundNames, plain, ratio, sound};

fn said(names: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    let ways = |ways: &[&str]| ways.iter().map(|w| w.to_string()).collect();
    names.iter().map(|(n, w)| (n.to_string(), ways(w))).collect()
}

fn list(names: &str) -> Vec<String> {
    names.split(' ').map(String::from).collect()
}

fn usual(word: &str) -> bool {
    "the road was closed all day we met at station had coffee with on tuesday first prize went to \
     again please install before you begin can ask about rain martha i john king fire out is"
        .split_whitespace()
        .any(|w| w == word.to_lowercase())
}

fn step() -> NamesStep<fn(&str) -> bool> {
    let names = said(&[
        ("Niamh", &["neev"]),
        ("Featherstonehaugh", &["fanshaw"]),
        ("Kasplo", &[]),
        ("Quillbrix", &[]),
        ("Reighn", &["rain"]),
        ("Němeček", &[]),
    ]);
    NamesStep::new(&names, usual)
}

#[test]
fn step_puts_the_name_in() {
    let step = step();
    for (heard, right) in [
        ("I had coffee with Neve on Tuesday.", "I had coffee with Niamh on Tuesday."),
        ("We met Fan Shaw at the station.", "We met Featherstonehaugh at the station."),
        ("Please install Casplow, before you begin.", "Please install Kasplo, before you begin."),
        ("We met quill bricks again.", "We met Quillbrix again."),
        ("The first prize went to Casplo's road.", "The first prize went to Kasplo's road."),
        ("We met Nemecek again.", "We met Němeček again."),
    ] {
        assert_eq!(step.fix(heard), right);
    }
}

#[test]
fn step_leaves_other_text_alone() {
    let step = step();
    for text in [
        "The rain was out again.",
        "Rain closed the road.",
        "I met Niamh on Tuesday.",
        "Can you ask John about the fire?",
        "",
        "The road was closed. All day.",
    ] {
        assert_eq!(step.fix(text), text);
    }
}

#[test]
fn step_leaves_two_names_that_sound_alike() {
    let step = NamesStep::new(&said(&[("Catherine", &[]), ("Katharine", &[])]), |_: &str| false);
    assert_eq!(step.fix("We met Cathryn again"), "We met Cathryn again");
}

#[test]
fn step_learns_from_what_was_written() {
    let mut step = NamesStep::new(&said(&[("Xochitl", &[])]), |_: &str| false);
    step.learn("Xochitl", "soh cheel");
    assert_eq!(step.fix("I met So Cheel again"), "I met Xochitl again");
}

#[test]
fn step_without_names_changes_nothing() {
    assert_eq!(NamesStep::new(&[], |_: &str| false).fix("Casplo left."), "Casplo left.");
}

#[test]
fn everyday_words_from_a_tokenizer() {
    let common = whole_words(|text| if text == " fire" { 1 } else { 2 });
    assert!(common("fire") && !common("casplo") && common("fire"));
}

#[test]
fn fixes_spelling() {
    let names = SoundNames::new(&list("Kaliko Randal Waverley Sydenham Ruggedo"), &[]);
    for (heard, right) in [
        ("Then Calico spoke.", "Then Kaliko spoke."),
        ("Mrs. Randall's house", "Mrs. Randal's house"),
        ("Miss Waverly, please", "Miss Waverley, please"),
        ("at Sidonham", "at Sydenham"),
    ] {
        assert_eq!(names.fix(heard), right);
    }
    for text in ["a calico dress", "The Rigid man", "I ran a mile. Every day."] {
        assert_eq!(names.fix(text), text);
    }
}

#[test]
fn skips_names_that_sound_the_same() {
    let both = SoundNames::new(&list("Catherine Katharine"), &[]);
    assert_eq!(both.fix("Cathryn left"), "Cathryn left");
}

#[test]
fn uses_pronunciations() {
    let ways = said(&[
        ("Cholmondeley", &["chumley"]),
        ("Featherstonehaugh", &["fan shaw", "fanshaw"]),
        ("Caoimhe", &["kweeva", "keeva"]),
    ]);
    let names = SoundNames::new(&list("Cholmondeley Featherstonehaugh Caoimhe"), &ways);
    for (heard, right) in [
        ("We stayed near Chumlee.", "We stayed near Cholmondeley."),
        ("Colonel Fanshaw left.", "Colonel Featherstonehaugh left."),
        ("Met Fan Shaw there.", "Met Featherstonehaugh there."),
        ("went to Kweva again", "went to Caoimhe again"),
    ] {
        assert_eq!(names.fix(heard), right);
    }
    for text in ["The Family left.", "Kevin and Eva", "a fan show"] {
        assert_eq!(names.fix(text), text);
    }
}

#[test]
fn lookalikes_filter_loses_nothing() {
    let names = list("Okonkwo Nguyen Snorpel Quillbrix Aoife Waverley Yundt");
    let ways = said(&[("Nguyen", &["win", "nwen"]), ("Aoife", &["eefa"])]);
    let find = Lookalikes::new(&names, &ways, |_: &str| true);
    let alike = |heard: &str, way: &str| {
        let (a, b) = (plain(heard), plain(way));
        (ratio(&a, &b) + ratio(&sound(&a), &sound(&b))) / 2.0
    };
    let mut some = 0;
    for heard in list("Ogonqua Wynn Norple QuillBricks Eva Jund tickets was very the") {
        let mut slow = vec![];
        for name in &names {
            let more = ways.iter().filter(|(n, _)| n == name).flat_map(|(_, ways)| ways);
            for way in std::iter::once(name).chain(more) {
                slow.push((alike(&heard, way), name.as_str()));
            }
        }
        slow.retain(|x| x.0 >= find.near);
        some += slow.len();
        assert_eq!(find.alike(&heard), slow);
    }
    assert!(some > 5);
}

#[test]
fn lookalikes_suggest_places_and_names() {
    let names = list("Okonkwo Snorpel");
    let find = Lookalikes::new(&names, &[], |_: &str| false);
    assert_eq!(find.find("The speech by Ogonqua was good.", 3), [(14, 21, "Okonkwo")]);
    assert_eq!(find.find("The speech by Okonkwo was good.", 3), []); // already right
    assert_eq!(find.find("they saw a norple there", 3), []); // an ordinary word stays
    let find = Lookalikes::new(&names, &[], |w: &str| w == "norple");
    assert_eq!(find.find("they saw a norple there", 3)[0], (11, 17, "Snorpel"));
}

#[test]
fn lookalikes_suggest_each_name_once() {
    let names = list("Grethel");
    let find = Lookalikes::new(&names, &[], |_: &str| false);
    assert_eq!(find.find("And Gretel saw Gretel and Gretel.", 3).len(), 1);
}

#[test]
fn reads_the_lists() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/murmur");
    let lists = NameLists::open(&folder).unwrap();
    assert_eq!(lists.spoken("names-final").unwrap()[0], "Niamh");
    assert_eq!(lists.spoken("tuning").unwrap()[0], "Beauregard");
    assert!(lists.spoken("nothing").is_err() && lists.spoken("names-nothing").is_err());
    let expected = lists.expected("names-final").unwrap();
    assert!(expected.is_sorted() && expected.contains(&"Ptolemy".to_string()));
    let ways = lists.pronunciations("names-final").unwrap();
    assert!(ways.contains(&("Niamh".to_string(), vec!["neev".to_string()])));
    assert!(NameLists::open(Path::new("no such folder")).is_err());

    let score = lists.score(
        "names-final",
        &["i met niamh and sean", "a quixotic day"],
        &["i met neve and sean ptolemy", "a quixotic day"],
        normalize,
        |w| w != "quixotic",
    );
    let score = score.unwrap();
    assert_eq!((score.names_right, score.names_total, score.names_false), (1, 2, 1));
    assert_eq!((score.rare_right, score.rare_total), (1, 1));
    assert_eq!(score.names_missed, ["niamh"]);
}

#[test]
fn counts_word_errors() {
    let words = |text: &'static str| text.split(' ').collect::<Vec<_>>();
    let pieces = align(&words("the cat sat on the mat"), &words("a cat sat the mat now"));
    assert_eq!(equal_words(&pieces), [(1, 1), (2, 2), (4, 3), (5, 4)]);
    let n = WordErrors::of([("the cat sat on the mat", "a cat sat the mat now"), ("", "x")]);
    assert_eq!((n.hits, n.substitutions, n.deletions, n.insertions), (4, 1, 1, 2));
    assert_eq!(n.rate(), 4.0 / 6.0);
    assert_eq!(WordErrors::of([("", "")]).rate(), 0.0);
}
