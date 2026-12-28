//! `correct::Names`, above all where it differs from the Python on purpose. The scores are made up.

use std::convert::Infallible;

use words::correct::{Fixed, Names, Room, everyday_words, score_in_steps};
use words::known::KnownNames;
use words::names_step::NamesStep;
use words::sound_names::{Lookalikes, SoundNames};

type Said = Vec<(String, Vec<String>)>;

fn said(names: &[(&str, &[&str])]) -> Said {
    let ways = |ways: &[&str]| ways.iter().map(|w| w.to_string()).collect();
    names.iter().map(|(n, w)| (n.to_string(), ways(w))).collect()
}

fn usual(word: &str) -> bool {
    "a again all and are at blank be came can day doctor fan first go had he i in is it left luc may met \
     not of on out road said saw see she spoke the then there they to two was we well went \
     while will win with won you"
        .split_whitespace()
        .any(|w| w == word)
}

fn names(list: &[(&str, &[&str])]) -> Names<fn(&str) -> bool> {
    Names::new(&said(list), usual)
}

/// Every name costs this much.
fn fix(names: &Names<fn(&str) -> bool>, text: &str, loss: f32) -> Fixed {
    let score = |texts: &[String]| {
        assert_eq!(texts[0], text);
        assert!(texts.len() > 1 && texts.len() <= names.settings.most + 1);
        Ok::<_, Infallible>((0..texts.len()).map(|i| if i == 0 { -20.0 } else { -20.0 - loss }))
    };
    let Ok(fixed) = names.fix(text, |t| score(t).map(Iterator::collect));
    fixed
}

fn check(names: &Names<fn(&str) -> bool>, cases: &[(&str, &str)]) {
    for (heard, right) in cases {
        assert_eq!(fix(names, heard, 5.0).text, *right);
    }
}

/// These must not even be suggested.
fn check_quiet(names: &Names<fn(&str) -> bool>, texts: &[&str]) {
    for text in texts {
        assert_eq!(names.suggest(text), [], "{text}");
    }
}

#[test]
fn puts_names_in() {
    let names = names(&[
        ("Nguyen", &["win"]),
        ("Featherstonehaugh", &["fan shaw"]),
        ("Siobhan", &["/ʃɪvˈɔn/"]),
        ("Kasplo", &[]),
        ("Quillbrix", &[]),
    ]);
    check(
        &names,
        &[
            ("We met Casplow, then left.", "We met Kasplo, then left."),
            ("Casplo's road is there.", "Kasplo's road is there."),
            ("Then Doctor Win spoke.", "Then Doctor Nguyen spoke."),
            ("Dr. Win will see you.", "Dr. Nguyen will see you."),
            ("They met Fan Shaw there.", "They met Featherstonehaugh there."),
            ("They saw Fan-Shaw.", "They saw Featherstonehaugh."),
            ("We met quill bricks again.", "We met Quillbrix again."),
            ("We went with Shivonne.", "We went with Siobhan."),
        ],
    );
    let fixed = fix(&names, "He saw Casplow and Quilbricks.", 5.0);
    let told: Vec<_> =
        fixed.changes.iter().map(|c| (c.at.clone(), &*c.heard, &*c.name, c.loss)).collect();
    assert_eq!(
        told,
        [(7..14, "Casplow", "Kasplo", Some(5.0)), (19..29, "Quilbricks", "Quillbrix", Some(5.0))]
    );
}

#[test]
fn a_name_must_fit_the_sound() {
    // `SoundNames` puts it in without asking
    let list = ["Kaliko".to_string()];
    assert_eq!(SoundNames::new(&list, &[]).fix("Then Calico spoke."), "Then Kaliko spoke.");
    let names = names(&[("Kaliko", &[])]);
    assert_eq!(fix(&names, "Then Calico spoke.", 40.0).text, "Then Calico spoke.");
    assert_eq!(fix(&names, "Then Calico spoke.", 5.0).text, "Then Kaliko spoke.");
}

#[test]
fn everyday_words_at_a_sentence_start_are_no_names() {
    let list = said(&[("Shiuan", &["she won"]), ("Andi", &[]), ("Wendt", &[])]);
    let listed: Vec<String> = list.iter().map(|n| n.0.clone()).collect();
    // the earlier ways put names there
    assert_eq!(SoundNames::new(&listed, &list).fix("She won it."), "Shiuan it.");
    let old = Lookalikes::new(&listed, &list, |w: &str| !usual(&w.to_lowercase()));
    assert_eq!(old.find("We left. And we won.", 3)[0].2, "Andi");

    let names = Names::new(&list, usual as fn(&str) -> bool);
    check_quiet(
        &names,
        &["She won it.", "We left. And we won.", "He said, \"And you?\"", "All day... Went out!"],
    );
    // with a capital that means something it may be one
    assert_eq!(fix(&names, "We met She Won.", 5.0).text, "We met Shiuan.");
}

#[test]
fn forms_of_everyday_words_are_everyday_words() {
    let names = names(&[("Blanx", &["blanks"])]);
    check_quiet(&names, &["Blanks are out.", "He blanks.", "Blanking again."]);
    assert_eq!(fix(&names, "We met Blanks.", 5.0).text, "We met Blanx.");
}

#[test]
fn contractions_and_i_are_no_names() {
    let names = names(&[("Welle", &[]), ("Kant", &[]), ("Aymar", &["eye mar"]), ("Dawn", &[])]);
    check_quiet(&names, &["Then We'll go.", "They Can't see.", "You Don’t see it."]);
    assert_eq!(fix(&names, "He said I Mar it.", 5.0).text, "He said I Aymar it.");
    // `Lookalikes` sees "Can" and "t"
    let old = Lookalikes::new(&["Kant".to_string()], &[], |_: &str| true);
    assert!(!old.find("they Can't see", 3).is_empty());
}

#[test]
fn accented_letters_belong_to_words() {
    let list = names(&[("Němeček", &[]), ("Zoë", &[]), ("Zoey", &[]), ("José", &[])]);
    // only accents differ, so nothing has to be scored
    let nothing = |_: &[String]| -> Result<Vec<f32>, String> { panic!("no score is needed") };
    for (heard, right) in [
        ("We met Nemecek again.", "We met Němeček again."),
        ("We met Nemeček again.", "We met Němeček again."),
        ("Zoe's road", "Zoë's road"),
        ("There was Jose\u{301}.", "There was José."),
    ] {
        let fixed = list.fix(heard, nothing).unwrap();
        assert_eq!((fixed.text.as_str(), fixed.changes[0].loss), (right, None));
    }
    check_quiet(&list, &["We met Němeček again.", "Zoë's road", "We saw ZOEY."]);
    // an accented letter does not part a word
    let names = names(&[("Mészáros", &["mesarosh"])]);
    assert_eq!(fix(&names, "He met Mészarosz.", 5.0).text, "He met Mészáros.");
}

#[test]
fn numbers_and_titles_stay() {
    let list = [("Kasplo", &[] as &[&str])];
    // the earlier way took the number away
    let old = NamesStep::new(&said(&list), |w: &str| w == "3");
    assert_eq!(old.fix("We saw 3 casplo there."), "We saw Kasplo there.");
    check(
        &names(&list),
        &[
            ("We saw 3 casplo there.", "We saw 3 Kasplo there."),
            ("We saw Casplo 3 there.", "We saw Kasplo 3 there."),
            ("We saw Mr. Casplow.", "We saw Mr. Kasplo."),
        ],
    );
}

#[test]
fn the_rest_of_the_text_stays_as_it_is() {
    check(
        &names(&[("Kasplo", &[])]),
        &[
            (
                "  He met\t“Casplow”  and\n\nCasplow’s fan ",
                "  He met\t“Kasplo”  and\n\nKasplo’s fan ",
            ),
            ("(Casplow)—Casplow/Casplow…", "(Kasplo)—Kasplo/Kasplo…"),
        ],
    );
}

#[test]
fn words_are_not_joined_over_a_stop() {
    let names = names(&[("Quillbrix", &[])]);
    assert_eq!(names.suggest("a Quill Bricks")[0].at, 2..14);
    for text in ["a Quill. Bricks", "a Quill, Bricks", "a Quill\nBricks", "a Quill 2 Bricks"] {
        assert!(names.suggest(text).iter().all(|s| s.at == (2..7) || s.at.end == text.len()));
        assert!(names.suggest(text).iter().all(|s| s.at != (2..text.len())));
    }
}

#[test]
fn names_of_several_words() {
    let names = names(&[("Mary Ann", &[]), ("Jean-Luc", &[]), ("O'Brien", &[])]);
    check_quiet(&names, &["We met Mary Ann.", "Then Jean-Luc's day", "with O’Brien", "o'brien"]);
    check(
        &names,
        &[
            ("We met Jean Luc.", "We met Jean-Luc."),
            ("We met Merry Anne.", "We met Mary Ann."),
            ("We met O'Brian.", "We met O'Brien."),
        ],
    );
}

#[test]
fn names_that_sound_alike_stay_apart() {
    let names = names(&[("Catherine", &[]), ("Katharine", &[])]);
    assert_eq!(fix(&names, "We met Cathryn again", 0.0).text, "We met Cathryn again");
}

#[test]
fn doubtful_names_share_one_allowance() {
    let mut names = names(&[("Okonkwo", &[]), ("Snorpel", &[]), ("Kasplo", &[])]);
    let text = "We saw Gonga and Norfel there.";
    assert!(names.suggest(text).iter().all(|s| !s.close), "{:?}", names.suggest(text));
    assert_eq!(fix(&names, text, 5.0).text, "We saw Okonkwo and Snorpel there.");
    // Python allowed 12 in each round
    assert_eq!(fix(&names, text, 7.0).changes.len(), 1);
    // names that sound nearly the same have it for themselves
    assert_eq!(fix(&names, "We saw Casplow and Casplo.", 7.0).changes.len(), 2);
    (names.settings.give, names.settings.give_loose) = (6.0, 6.0);
    assert_eq!(fix(&names, "We saw Casplow and Casplo.", 7.0).changes.len(), 0);
}

#[test]
fn the_best_score_gets_the_place() {
    let names = names(&[("Marlow", &[]), ("Barlow", &[])]);
    let Ok(fixed) = names.fix("We met Harlow.", |texts| {
        Ok::<_, Infallible>(
            texts.iter().map(|t| if t.contains("Barlow") { -8.0 } else { -9.0 }).collect(),
        )
    });
    assert_eq!(fixed.text, "We met Barlow.");
}

#[test]
fn missing_or_broken_scores_change_nothing() {
    let names = names(&[("Kasplo", &[])]);
    let text = "We met Casplow.";
    for scores in [
        vec![],
        vec![-5.0],
        vec![-5.0, f32::NAN],
        vec![f32::NAN, -5.0],
        vec![f32::NEG_INFINITY, -5.0],
        vec![f32::NEG_INFINITY; 2],
    ] {
        assert_eq!(names.fix(text, |_| Ok::<_, String>(scores)).unwrap().text, text);
    }
    assert_eq!(names.fix(text, |_| Err("no engine")), Err("no engine"));
}

#[test]
fn ordinary_text_is_not_scored() {
    let names = names(&[("Kasplo", &[]), ("Niamh", &["neev"])]);
    for text in ["", " ", "Then he went out. She may win!", "Kasplo left.", "3 + 4 = 7", "한가 ł"]
    {
        let fixed = names.fix(text, |_| -> Result<Vec<f32>, Infallible> { panic!("{text}") });
        assert_eq!(fixed, Ok(Fixed { text: text.to_string(), changes: vec![] }));
    }
    let empty = Names::new(&[], |_: &str| false);
    assert_eq!(empty.suggest("We met Casplow."), []);
}

#[test]
fn learns_what_the_engine_wrote() {
    let mut names = names(&[("Xochitl", &[])]);
    assert!(names.suggest("We met So Cheel.").iter().all(|s| s.likeness < 1.0));
    names.learn("Xochitl", "soh cheel");
    names.learn("Kasplo", "Cass Blow");
    check(
        &names,
        &[("We met so cheel.", "We met Xochitl."), ("We met Cass Blow.", "We met Kasplo.")],
    );
}

#[test]
fn scores_in_steps() {
    let texts: Vec<String> = ["aaa", "bb", "cccccc", "dd", "e"].map(String::from).to_vec();
    let encode = |t: &str| t.bytes().map(u32::from).collect::<Vec<_>>();
    let run = |room| {
        let mut steps = vec![];
        let scores = score_in_steps(&texts, room, encode, |t| {
            steps.push(t.len());
            Ok::<_, Infallible>(t.iter().map(|t| t.len() as f32).collect())
        });
        (scores.unwrap(), steps)
    };
    let room = Room { longest: 5, texts: 3, pieces: 100, extra: 1 };
    let no = f32::NEG_INFINITY;
    assert_eq!(run(room), (vec![3.0, 2.0, no, 2.0, 1.0], vec![3, 1]));
    assert_eq!(run(Room { pieces: 7, ..room }).1, [2, 2]);
    assert_eq!(run(Room { longest: 2, ..room }), (vec![no; 5], vec![]));
    assert_eq!(score_in_steps(&texts, room, encode, |_| Err("no")), Err("no"));
}

#[test]
fn everyday_words_with_any_tokenizer() {
    // one wants a space before the word, the other puts one there itself, as Nano's does
    let whisper = |t: &str| if matches!(t, " the" | " and") { 1 } else { 2 };
    let nano = |t: &str| if matches!(t, "the" | "and") { 1 } else { 2 };
    let is_usual = everyday_words(whisper).unwrap();
    assert!(is_usual("and") && !is_usual("casplow"));
    let is_usual = everyday_words(nano).unwrap();
    assert!(is_usual("and") && !is_usual("casplow"));
    // with this one every word would look like a name
    assert!(everyday_words(|_: &str| 2).is_none());
}

#[test]
fn what_a_name_has_around_it_is_not_doubled() {
    let list = names(&[("Kasplo's", &[]), ("Snorpel Jr.", &[]), ("Quillbrix 3", &[])]);
    check(
        &list,
        &[
            ("We went to Casplow's again.", "We went to Kasplo's again."),
            ("We went to Casplow’s again.", "We went to Kasplo's again."),
            ("We met Snorpal Jr. again.", "We met Snorpel Jr. again."),
            ("We saw Quilbricks 3 there.", "We saw Quillbrix 3 there."),
        ],
    );
    check_quiet(&list, &["We met Snorpel Jr. again.", "At Kasplo’s, then", "a Quillbrix 3"]);
    check_quiet(&names(&[("3 Snorpel", &[])]), &["Take E3 Snorpel."]);
    // a digit that the text lacks is never put in without a score
    assert!(list.suggest("We saw Quillbrix there.").iter().all(|s| !s.same));
}

#[test]
fn letters_that_are_not_ascii_count() {
    let names = names(&[("Łukasz", &[]), ("Ægir", &[]), ("Þorgil", &[]), ("Жor", &[])]);
    for (heard, right) in [("We met Lukasz.", "We met Łukasz."), ("We met Aegir.", "We met Ægir.")]
    {
        assert_eq!(fix(&names, heard, 5.0).text, right);
    }
    assert_eq!(fix(&names, "We met Thorgil.", 5.0).text, "We met Þorgil.");
    // these differ in more than an accent, so the sound must be asked
    for text in ["We met Gir.", "We met Orgil.", "We met Or."] {
        assert!(names.suggest(text).iter().all(|s| !s.same), "{text}");
    }
}

#[test]
fn a_name_without_letters_is_ignored() {
    check_quiet(&names(&[(" ", &["casplow"]), ("...", &["casplow"])]), &["We met Casplow."]);
}

#[test]
fn leaves_common_names_alone() {
    let mut names = names(&[("Milner", &[]), ("Aleksandar", &[]), ("Niamh", &["neev"])]);
    let text = "I saw Miller on the road.";
    assert_eq!(fix(&names, text, 8.0).text, "I saw Milner on the road.");
    let known = KnownNames::common();
    names.keep_known(move |name| known.has(name));
    assert_eq!(fix(&names, text, 8.0).text, text);
    // a clear score still wins
    assert_eq!(fix(&names, text, 1.0).text, "I saw Milner on the road.");
    // the sound can't tell these apart, so the list decides
    let text = "I saw Alexander on the road.";
    assert_eq!(fix(&names, text, 8.0).text, "I saw Aleksandar on the road.");
    // a hard name that was heard as a common one can still be put right
    let text = "I saw Neve on the road.";
    assert_eq!(fix(&names, text, 1.0).text, "I saw Niamh on the road.");
    // and a word that is no common name is put right as before
    assert_eq!(fix(&names, "I saw Milnor on the road.", 8.0).text, "I saw Milner on the road.");
}

#[test]
fn knows_common_names() {
    let known = KnownNames::common();
    for name in ["Miller", "anna", "Anna Miller", "Smith-Jones"] {
        assert!(known.has(name), "{name}");
    }
    for name in ["", " ", "Quillbrix", "Anna Quillbrix"] {
        assert!(!known.has(name), "{name}");
    }
}

#[test]
fn a_way_to_say_it_counts_more_than_the_spelling() {
    let names = names(&[("Cholmondeley", &["chumley"]), ("Belvoir", &["beever"]), ("Milner", &[])]);
    // the engine finds such spellings very unlikely, but the person said how the name sounds
    let text = "We stayed near Chumley for a week.";
    assert_eq!(fix(&names, text, 34.0).text, "We stayed near Cholmondeley for a week.");
    // also an everyday word, if it was written like a name; without a capital it stays
    assert_eq!(fix(&names, "I met Beaver today.", 34.0).text, "I met Belvoir today.");
    assert_eq!(fix(&names, "I met a beaver today.", 34.0).text, "I met a beaver today.");
    // a name that is only spelled still needs the score
    assert_eq!(fix(&names, "I saw Milnor today.", 34.0).text, "I saw Milnor today.");
}
