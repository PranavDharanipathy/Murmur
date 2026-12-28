//! The answers must be those of the Python code this crate was translated from.
//!
//! python.json has invented cases with Python's answers. Distances are kept as the bits of the
//! number, so that not even the last digit may differ. WORDS_CASES can name a larger file of the
//! same form.

use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use serde_json::Value;
use words::correct;
use words::errors::{Edit, WordErrors, align};
use words::names::NameLists;
use words::names_step::{self, NameBook, NamesStep, ascii, ipa_sound};
use words::normalizer::normalize;
use words::sound_names::{Lookalikes, SoundNames, plain, ratio, sound};
use words::unicode::split;

struct Cases {
    all: Value,
    usual: HashSet<String>,
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn list(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    list(v).iter().map(|v| text(v).to_string()).collect()
}

impl Cases {
    fn load() -> Cases {
        let own = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/python.json");
        let path = std::env::var("WORDS_CASES").unwrap_or_else(|_| own.to_string());
        let all: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        Cases { usual: strings(&all["usual"]).into_iter().collect(), all }
    }

    fn is_usual(&self, word: &str) -> bool {
        self.usual.contains(&word.to_lowercase())
    }

    /// Checks every case of a kind and shows the first few that differ.
    fn check<T: PartialEq + std::fmt::Debug>(&self, kind: &str, test: impl Fn(&Value) -> (T, T)) {
        let cases = list(&self.all[kind]);
        assert!(!cases.is_empty());
        let mut wrong = 0;
        for case in cases {
            let (ours, python) = test(case);
            if ours != python {
                wrong += 1;
                if wrong <= 8 {
                    println!("{case:.300}\n   ours {ours:?}\n python {python:?}");
                }
            }
        }
        println!("{kind}: {} cases, {wrong} differ", cases.len());
        assert_eq!(wrong, 0, "{kind}: some answers differ from Python's");
    }
}

#[test]
fn sounds_are_the_same() {
    let cases = Cases::load();
    cases.check("words", |c| {
        let word = text(&c[0]);
        let ours = [plain(word), sound(word), names_step::sound(word)];
        (ours, [1, 2, 3].map(|i| text(&c[i]).to_string()))
    });
    cases.check("ipa", |c| (ipa_sound(text(&c[0])), text(&c[1]).to_string()));
    cases.check("ascii", |c| (ascii(text(&c[0])), text(&c[1]).to_string()));
    cases.check("ratio", |c| (ratio(text(&c[0]), text(&c[1])).to_bits(), c[2].as_u64().unwrap()));
}

#[test]
fn normalized_text_is_the_same() {
    Cases::load().check("norm", |c| (normalize(text(&c[0])), text(&c[1]).to_string()));
}

#[test]
fn word_errors_are_the_same() {
    Cases::load().check("align", |c| {
        let words = |i: usize| split(text(&c[i])).collect::<Vec<_>>();
        let pieces = align(&words(0), &words(1));
        let short = pieces.iter().map(|p| {
            let edit = match p.edit {
                Edit::Equal => 'E',
                Edit::Substitute => 'S',
                Edit::Delete => 'D',
                Edit::Insert => 'I',
            };
            format!("{edit}{}", p.reference.len().max(p.hypothesis.len()))
        });
        let n = WordErrors::count(&pieces);
        let counts = [n.hits, n.substitutions, n.deletions, n.insertions];
        let python: Vec<u64> = list(&c[3]).iter().map(|n| n.as_u64().unwrap()).collect();
        (
            (
                short.collect::<Vec<_>>().join(" "),
                counts.map(|n| n as u64).to_vec(),
                n.rate().to_bits(),
            ),
            (text(&c[2]).to_string(), python, c[4].as_u64().unwrap()),
        )
    });
}

type Names = Vec<(String, Vec<String>)>;

/// Names with all ways to say them, and with only those that are not in IPA.
fn names(group: &Value) -> (Names, Names) {
    let all: Names =
        list(&group["names"]).iter().map(|n| (text(&n[0]).into(), strings(&n[1]))).collect();
    let mut plain = all.clone();
    plain.iter_mut().for_each(|(_, ways)| ways.retain(|w| !w.starts_with('/')));
    (all, plain)
}

#[test]
fn names_are_put_in_the_same_places() {
    let cases = Cases::load();
    cases.check("groups", |group| {
        let (all, plain) = names(group);
        let listed: Vec<String> = all.iter().map(|n| n.0.clone()).collect();
        let sounds = SoundNames::new(&listed, &plain);
        let spelled = SoundNames::new(&listed, &[]);
        let step = NamesStep::new(&all, |w: &str| cases.is_usual(w));
        let like = Lookalikes::new(&listed, &plain, |w: &str| !cases.is_usual(w));
        let compared: Names = all.iter().map(|(n, ways)| (ascii(n), ways.clone())).collect();
        let book = NameBook::new(&compared);
        let mut wrong = vec![];
        for t in list(&group["texts"]) {
            let heard = text(&t[0]);
            let ours = [sounds.fix(heard), spelled.fix(heard), step.fix(heard)];
            if ours != [1, 2, 3].map(|i| text(&t[i]).to_string()) {
                wrong.push(format!("{heard:?}: {ours:?}, python {t}"));
            }
            let place = |at: usize| heard[..at].chars().count();
            let found = like.find(heard, 3);
            let found: Vec<Value> =
                found.iter().map(|&(a, b, n)| serde_json::json!([place(a), place(b), n])).collect();
            if found != *list(&t[4]) {
                wrong.push(format!("{heard:?}: {found:?}, python {}", t[4]));
            }
            if let Some(spans) = t[5].as_array() {
                let ours = book.spans(heard, 0.42, 4).into_iter().take(12);
                let ours: Vec<Value> = ours
                    .map(|p| serde_json::json!([p.distance.to_bits(), p.first, p.last, p.name]))
                    .collect();
                if ours != *spans {
                    wrong.push(format!("{heard:?}: {ours:?}, python {}", t[5]));
                }
            }
        }
        println!(
            "{} names: {} texts, {} differ",
            all.len(),
            list(&group["texts"]).len(),
            wrong.len()
        );
        wrong.truncate(4);
        (wrong, vec![])
    });
}

#[test]
fn scores_are_the_same() {
    let cases = Cases::load();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/murmur");
    let lists = NameLists::open(&folder).unwrap();
    cases.check("score", |c| {
        let (refs, hyps) = (strings(&c[1]), strings(&c[2]));
        let refs: Vec<&str> = refs.iter().map(String::as_str).collect();
        let hyps: Vec<&str> = hyps.iter().map(String::as_str).collect();
        let s = lists.score(text(&c[0]), &refs, &hyps, normalize, |w| cases.is_usual(w)).unwrap();
        let counts = [s.names_right, s.names_total, s.names_false, s.rare_right, s.rare_total];
        let python: Vec<u64> = list(&c[3]).iter().map(|n| n.as_u64().unwrap()).collect();
        ((counts.map(|n| n as u64).to_vec(), s.names_missed), (python, strings(&c[4])))
    });
}

/// cargo test --release -p words -- --ignored --nocapture
#[test]
#[ignore = "shows times, checks nothing"]
fn time_per_phrase() {
    let cases = Cases::load();
    for group in list(&cases.all["groups"]) {
        let (all, plain) = names(group);
        let listed: Vec<String> = all.iter().map(|n| n.0.clone()).collect();
        let step = NamesStep::new(&all, |w: &str| cases.is_usual(w));
        let like = Lookalikes::new(&listed, &plain, |w: &str| !cases.is_usual(w));
        let new = correct::Names::new(&all, |w: &str| cases.is_usual(w));
        let texts: Vec<&str> = list(&group["texts"]).iter().map(|t| text(&t[0])).collect();
        let time = |what: &str, run: &dyn Fn(&str)| {
            run(texts[0]);
            let start = Instant::now();
            texts.iter().for_each(|t| run(t));
            let each = start.elapsed().as_secs_f64() * 1e3 / texts.len() as f64;
            println!("{what}, {} names: {each:.4} ms a phrase", all.len());
        };
        time("Lookalikes", &|t| drop(std::hint::black_box(like.find(t, 3))));
        time("NamesStep", &|t| drop(std::hint::black_box(step.fix(t))));
        time("correct::Names", &|t| drop(std::hint::black_box(new.suggest(t))));
        let quiet = "The doctor asked my brother about the evening, and he said it was closed.";
        time("correct::Names, everyday words", &|_| drop(std::hint::black_box(new.suggest(quiet))));
        let rare = "The doctor asked my brother about the zymurgy, and he said it was obsolete.";
        time("correct::Names, two rare words", &|_| drop(std::hint::black_box(new.suggest(rare))));
        time("normalize", &|t| drop(std::hint::black_box(normalize(t))));
    }
}
