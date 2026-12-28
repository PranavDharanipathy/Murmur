//! Corrects the spelling of expected names after transcription, by how they sound.
//!
//! Whisper often hears a name correctly but spells it another way (Calico for Kaliko, Randall
//! for Randal). Here the finished text is left alone, except that a capitalized word is replaced
//! by a listed name when both have the same consonant sounds and similar letters. A name that
//! shares its sounds with another listed name is skipped, because there is no way to choose.
//!
//! A name whose spelling is far from its sound (Cholmondeley, said "chumley") needs a
//! pronunciation: how it is said, in plain letters. Then the text is compared with that instead
//! of the spelling. Pronunciations may be two words ("fan shaw"), so two words in a row are tried
//! as well.
//!
//! `SoundNames` and `Lookalikes::find` are earlier ways, with the same answers as the Python code that
//! this crate was translated from, mistakes included. Tests compare with them. Programs should use
//! `correct::Names`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::pattern::{Pattern, Rules};
use crate::unicode::squeeze;

static PLAIN: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(&[
        (r"qu", "kw"),
        (r"ck|c(?![eiyh])", "k"),
        (r"ph", "f"),
        (r"ee|ea|ie|ey$|y$", "i"),
        (r"oo|ou", "u"),
        (r"aw|au", "o"),
    ])
});

static SOUND: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(&[
        (r"^(kn|gn|pn)", "n"),
        (r"^wr", "r"),
        (r"ph", "f"),
        (r"gh", ""),
        (r"tch|ch", "X"),
        (r"sch|sh", "S"),
        (r"ck|q|c(?![eiy])", "k"),
        (r"c", "s"),
        (r"x", "ks"),
        (r"z", "s"),
        (r"th", "0"),
    ])
});

static CAPITALIZED: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"\b[A-Z][a-z]+\b"));
static TWO_WORDS: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"[A-Z][a-z]+[ -][A-Za-z][a-z]+\b"));

/// Names with the ways to say them, in plain letters.
pub type Said = [(String, Vec<String>)];

fn letters(word: &str) -> String {
    word.to_lowercase().chars().filter(char::is_ascii_lowercase).collect()
}

/// Letters with common ways of writing one sound made equal, to compare by ear.
pub fn plain(word: &str) -> String {
    squeeze(&PLAIN.apply(letters(word)))
}

/// Consonant sounds of a word, plus a mark if it starts with a vowel.
pub fn sound(word: &str) -> String {
    let w = SOUND.apply(letters(word));
    let mut chars = w.chars();
    let Some(first) = chars.next() else { return String::new() };
    let mut out = String::from(if "aeiou".contains(first) { 'A' } else { first });
    out.extend(chars.filter(|&c| !"aeiouyhw".contains(c)));
    squeeze(&out)
}

/// The total length of the common pieces: the longest first, then left and right of it.
fn shared<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let (mut size, mut at) = (0, (0, 0));
    for i in 0..a.len() {
        for j in 0..b.len() {
            if a.len() - i <= size || b.len() - j <= size {
                break;
            }
            let run = a[i..].iter().zip(&b[j..]).take_while(|(x, y)| x == y).count();
            if run > size {
                (size, at) = (run, (i, j));
            }
        }
    }
    if size == 0 {
        return 0;
    }
    let (i, j) = at;
    size + shared(&a[..i], &b[..j]) + shared(&a[i + size..], &b[j + size..])
}

/// How alike two strings are, from 0 to 1: `ratio()` of Python's difflib.SequenceMatcher.
/// For a second string of 200 characters or more difflib differs: it ignores common characters.
pub fn ratio(a: &str, b: &str) -> f64 {
    let (same, length) = if a.is_ascii() && b.is_ascii() {
        (shared(a.as_bytes(), b.as_bytes()), a.len() + b.len())
    } else {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        (shared(&a, &b), a.len() + b.len())
    };
    if length == 0 { 1.0 } else { 2.0 * same as f64 / length as f64 }
}

fn lower_set(names: &[String]) -> HashSet<String> {
    names.iter().map(|n| n.to_lowercase()).collect()
}

struct Way {
    letters: String,
    sounds: String,
    name: String,
}

impl Way {
    fn new(way: &str, name: &str) -> Way {
        let letters = plain(way);
        Way { sounds: sound(&letters), letters, name: name.to_string() }
    }
}

pub struct SoundNames {
    known: HashSet<String>,
    min_letters: f64,
    said: Vec<Way>,
    by_sound: HashMap<String, String>,
}

impl SoundNames {
    pub fn new(names: &[String], said: &Said) -> SoundNames {
        SoundNames::with_limits(names, said, 3, 0.6)
    }

    /// `min_sounds`: names with fewer sounds are left out. `min_letters`: how alike the letters
    /// must be, from 0 to 1.
    pub fn with_limits(
        names: &[String],
        said: &Said,
        min_sounds: usize,
        min_letters: f64,
    ) -> SoundNames {
        let mut groups: HashMap<String, Vec<&String>> = HashMap::new();
        for n in names {
            groups.entry(sound(n)).or_default().push(n);
        }
        groups.retain(|sounds, names| names.len() == 1 && sounds.len() >= min_sounds);
        SoundNames {
            known: lower_set(names),
            min_letters,
            said: said.iter().flat_map(|(n, ways)| ways.iter().map(|w| Way::new(w, n))).collect(),
            by_sound: groups.into_iter().map(|(s, n)| (s, n[0].clone())).collect(),
        }
    }

    fn named(&self, heard: &str) -> Option<&str> {
        if self.known.contains(&heard.to_lowercase()) {
            return None;
        }
        let heard = Way::new(heard, "");
        let fits = |w: &&Way| w.sounds == heard.sounds && ratio(&heard.letters, &w.letters) >= 0.7;
        self.said.iter().find(fits).map(|w| w.name.as_str())
    }

    /// Replaces words, or two words in a row, that match a pronunciation.
    fn pronounced(&self, text: &str) -> String {
        let (mut out, mut at) = (String::new(), 0);
        while let Some(spans) = CAPITALIZED.find(text, at) {
            let one = spans[0].unwrap();
            let two = TWO_WORDS.match_at(text, one.0).and_then(|s| s[0]);
            let found = [two, Some(one)]
                .into_iter()
                .flatten()
                .find_map(|(a, b)| self.named(&text[a..b]).map(|name| (name, b)));
            let (name, end) = found.unwrap_or((&text[one.0..one.1], one.1));
            out += &text[at..one.0];
            out += name;
            at = end;
        }
        out + &text[at..]
    }

    pub fn fix(&self, text: &str) -> String {
        let text = if self.said.is_empty() { text.to_string() } else { self.pronounced(text) };
        let fixed = CAPITALIZED.replace_with(&text, |group| {
            let word = group(0);
            let lower = word.to_lowercase();
            match self.by_sound.get(&sound(word)) {
                Some(name)
                    if !self.known.contains(&lower)
                        && ratio(&lower, &name.to_lowercase()) >= self.min_letters =>
                {
                    name.clone()
                }
                _ => word.to_string(),
            }
        });
        fixed.into_owned()
    }
}

/// How often each character occurs.
type Counts = [u16; 128];

fn counts(word: &str) -> Counts {
    let mut out = [0; 128];
    word.bytes().for_each(|b| out[b as usize & 127] += 1);
    out
}

/// The most two words can be alike, given the letters they share. Quick to count, so that few
/// names are left for the slow comparison.
fn most_alike(a: &Counts, a_length: usize, b: &Counts, b_length: usize) -> f64 {
    let shared: u16 = a.iter().zip(b).map(|(&x, &y)| x.min(y)).sum();
    f64::from(shared) / (a_length + b_length).max(1) as f64
}

/// Words, or two words in a row, that sound roughly like a listed name.
///
/// Only suggestions: the caller must check them against the sound. `is_rare(word)` tells
/// whether a word is unusual enough to be a misheard name when it has no capital letter.
pub struct Lookalikes<R> {
    pub near: f64,
    is_rare: R,
    known: HashSet<String>,
    ways: Vec<(Way, Counts, Counts)>,
}

impl<R: Fn(&str) -> bool> Lookalikes<R> {
    pub fn new(names: &[String], said: &Said, is_rare: R) -> Lookalikes<R> {
        let said: HashMap<&String, &Vec<String>> = said.iter().map(|(n, w)| (n, w)).collect();
        let mut out = Lookalikes { near: 0.55, is_rare, known: lower_set(names), ways: vec![] };
        for n in names {
            for way in [n].into_iter().chain(said.get(n).into_iter().copied().flatten()) {
                out.learn(n, way);
            }
        }
        out
    }

    /// Adds a way a name is said, in plain letters.
    pub fn learn(&mut self, name: &str, way: &str) {
        let way = Way::new(way, name);
        let (letters, sounds) = (counts(&way.letters), counts(&way.sounds));
        self.ways.push((way, letters, sounds));
    }

    /// Likeness and name of every listed name that sounds roughly like the text.
    pub fn alike(&self, heard: &str) -> Vec<(f64, &str)> {
        let heard = Way::new(heard, "");
        let (letters, sounds) = (counts(&heard.letters), counts(&heard.sounds));
        let mut found = vec![];
        for (way, way_letters, way_sounds) in &self.ways {
            let most = most_alike(way_letters, way.letters.len(), &letters, heard.letters.len())
                + most_alike(way_sounds, way.sounds.len(), &sounds, heard.sounds.len());
            // the margin is for rounding
            if most < self.near - 1e-9 {
                continue;
            }
            let x = ratio(&heard.letters, &way.letters);
            let y = ratio(&heard.sounds, &way.sounds);
            if (x + y) / 2.0 >= self.near {
                found.push(((x + y) / 2.0, way.name.as_str()));
            }
        }
        found
    }

    /// Start, end (in bytes) and name of the likeliest replacements, best first.
    ///
    /// Every name is suggested once at most, and every place gets two names at most.
    pub fn find(&self, text: &str, most: usize) -> Vec<(usize, usize, &str)> {
        let mut words: Vec<(usize, usize)> = vec![];
        for (at, _) in text.bytes().enumerate().filter(|(_, b)| b.is_ascii_alphabetic()) {
            match words.last_mut() {
                Some(word) if word.1 == at => word.1 = at + 1,
                _ => words.push((at, at + 1)),
            }
        }
        words.retain(|&(a, b)| !text[a..b].eq_ignore_ascii_case("s"));
        let known = |&(a, b): &(usize, usize)| self.known.contains(&text[a..b].to_lowercase());
        let mut found = vec![];
        for (i, span) in words.iter().enumerate() {
            let &(a, b) = span;
            let word = &text[a..b];
            if known(span) || word.len() < 3 {
                continue;
            }
            let capital = i > 0 && word.starts_with(|c: char| c.is_ascii_uppercase());
            if !capital && !(self.is_rare)(word) {
                continue;
            }
            let two = words
                .get(i + 1)
                .filter(|next| !known(next) && matches!(&text[b..next.0], " " | "-"));
            for end in [Some(b), two.map(|next| next.1)].into_iter().flatten() {
                found.extend(self.alike(&text[a..end]).into_iter().map(|(x, n)| (x, a, end, n)));
            }
        }
        found.sort_by(|x, y| y.partial_cmp(x).unwrap());
        let mut out: Vec<(usize, usize, &str)> = vec![];
        for (_, a, b, name) in found {
            let new = out.iter().all(|x| x.2 != name);
            if new && out.iter().filter(|x| x.0 == a).count() < 2 {
                out.push((a, b, name));
            }
        }
        out.truncate(most);
        out
    }
}
