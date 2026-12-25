//! Puts expected names into finished text, where the engine agrees that the sound fits them.
//!
//! `Names::fix` is the one entry point. It takes the text and a scoring function: the log
//! probability of each given text for the same sound (the engine's `fit`). Text rules only
//! suggest names; the score decides, also about words that sound just like a name. The rules:
//!
//! - A capital that a word has only because a sentence starts there says nothing. An everyday
//!   word there is never a name ("And" is not Andi), and neither are only everyday words in a row
//!   ("She won" is not Siobhan).
//! - Everyday words without a capital only belong to a name that sounds just like all the words.
//! - An everyday word with a capital in mid-sentence ("Doctor Win") must sound just like the name.
//! - A rare word with a capital in mid-sentence ("met Casplow") need only be roughly like a name.
//!   Without such a capital it must be more alike: rare words are in every other sentence.
//! - Words in a row are joined only over a space or a hyphen, and never with numbers, titles,
//!   "I" or contractions.
//! - A common name that the engine wrote ("Miller") only gives way to a listed one ("Milner") that
//!   sounds nearly the same, and with a better score than usual. If both sound just the same
//!   ("Alexander", "Aleksandar") the listed one is as welcome as ever. See `Names::keep_known`.
//! - Of two names with the same consonants (Catherine, Katharine) that fit a place equally well,
//!   neither is put in: the score would only tell which spelling is more common.
//!
//! The text around a name stays as it is, white space included.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Mutex;

use crate::names_step::{Limits, NameBook, Place, ascii, codes, ipa_letters, is_title, sound};
use crate::sound_names::{Lookalikes, Said, plain, ratio, sound as consonants};
use crate::unicode::{is_accent, is_letter, is_space, is_word};

/// Most words in a row that are compared with one name, by sound and by letters.
const MOST: usize = 4;
const MOST_ALIKE: usize = 2;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// How much lower the score may be with a name that sounds nearly the same as the words. A
    /// rare spelling always looks less likely to the engine than a common one. Each place has
    /// this for itself.
    pub give: f32,
    /// The same for a name that is only roughly like the words. All such places of a text share
    /// this, so that many doubtful changes can't add up.
    pub give_loose: f32,
    /// The same as `give`, where the words sound just like a way to say the name that the person
    /// gave: "Chumley" for Cholmondeley.
    pub give_told: f32,
    /// The same as `give`, where the engine wrote another common name.
    pub give_known: f32,
    /// How alike the letters of a place must be at least, from 0 to 1, if the engine wrote it like
    /// a name, and otherwise.
    pub alike_name: f64,
    pub alike_other: f64,
    /// Most suggestions for one text. The score is asked once, for one text more than this.
    pub most: usize,
    /// How far apart the sounds of a close name may be.
    pub limits: Limits,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            give: 12.0,
            give_loose: 12.0,
            give_told: f32::INFINITY, // the score knows the usual spelling, not the sound
            give_known: 6.0,          // from 6 to 8 the fewest wrong words on the tuning sets
            alike_name: 0.55,
            alike_other: 0.7,
            most: 7,
            limits: Limits::default(),
        }
    }
}

/// A name that may belong in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// The words it would replace, in bytes of the text.
    pub at: Range<usize>,
    pub name: String,
    /// The words sound nearly the same as the name.
    pub close: bool,
    /// Only accents, capitals or a hyphen differ. This needs no score.
    pub same: bool,
    /// The words sound just like a way to say the name that the person gave.
    pub told: bool,
    /// The words are another common name, which should stay unless the score is clear.
    pub known: bool,
    /// From 0 to 1; for the order.
    pub likeness: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The place in the text that was given, in bytes.
    pub at: Range<usize>,
    pub heard: String,
    pub name: String,
    /// How much lower the text scored with the name; none if no score was needed.
    pub loss: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    pub text: String,
    /// In the order of the text.
    pub changes: Vec<Change>,
}

struct Word {
    /// Without a final 's.
    at: Range<usize>,
    /// In ASCII letters.
    letters: String,
    sounds: Vec<u8>,
    /// Has a capital that does not come from the start of a sentence.
    capital: bool,
    usual: bool,
    /// Can't be a part of a name, or is a listed name already.
    out: bool,
    /// Can be joined with the next word.
    joins: bool,
}

impl Word {
    /// Everyday words alone are no reason to look for a name.
    fn is_notable(&self) -> bool {
        self.capital || !self.usual
    }
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}')
}

/// Where the words of a text are: letters and digits, with apostrophes only between them.
fn word_places(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    let mut mark = None; // an apostrophe right after the last word
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        if is_word(c) || is_accent(c) {
            match out.last_mut() {
                Some(word) if word.end == at || mark == Some(at) => word.end = end,
                _ => out.push(at..end),
            }
        } else if is_apostrophe(c) && out.last().is_some_and(|w| w.end == at) {
            mark = Some(end);
        }
    }
    out
}

/// The part of a word before its last apostrophe, and the part after it.
fn ending(word: &str) -> Option<(&str, &str)> {
    let (at, c) = word.char_indices().rev().find(|&(_, c)| is_apostrophe(c))?;
    Some((&word[..at], &word[at + c.len_utf8()..]))
}

/// "don't", "we'll" and so on, but not "O'Brien".
fn is_contraction(word: &str) -> bool {
    ending(word).is_some_and(|(_, end)| {
        ["t", "ll", "re", "ve", "d", "m"].contains(&end.to_lowercase().as_str())
    })
}

/// Whether a sentence, or speech in quotes, starts after a word and the characters between.
fn starts_after(word: &str, between: &str) -> bool {
    let abbreviation = is_title(word) || word.chars().count() == 1 && word != "I";
    let stop = |c: char| "?!\u{2026}:\n".contains(c) || c == '.' && !abbreviation;
    between.contains(stop) || between.ends_with(['"', '\'', '(', '\u{201c}', '\u{2018}'])
}

/// How a listed name fits some words.
struct Fit {
    name: usize,
    /// The distance of the sounds; 1 if they are far apart.
    far: f64,
    /// How alike the letters are; 0 if not enough.
    likeness: f64,
    same: bool,
    /// The words sound just like a way to say it that the person gave.
    told: bool,
    close: bool,
    /// Near enough by the sounds, whatever the letters say.
    near: bool,
}

/// Whether the engine wrote these words like a name.
fn is_like_name(span: &[Word]) -> bool {
    span.iter().any(|w| w.capital) && !span.iter().any(|w| w.usual && !w.capital)
}

struct Name {
    written: String,
    /// The words of the name in lower case, and the text they come from.
    words: Vec<String>,
    core: Range<usize>,
    /// The part that is compared with the text. The rest is no sound: 's, the stop of "Jr.", digits.
    spoken: Range<usize>,
    /// How much is taken off the limits, because few sounds are often alike by chance.
    short: usize,
    /// Consonant sounds and letters of every way to say it.
    ways: Vec<(String, String)>,
    /// Those that the person gave and that sound unlike the spelling.
    told: Vec<(String, String)>,
}

type Known = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// The names a person expects, with ways to say them. `is_usual` tells whether a word is an
/// everyday one, see `everyday_words`.
pub struct Names<C> {
    names: Vec<Name>,
    places: HashMap<String, usize>,
    book: NameBook,
    alike: Lookalikes<fn(&str) -> bool>,
    is_usual: C,
    /// Answers of `is_usual`: asking a tokenizer costs more than everything else here.
    seen: Mutex<HashMap<String, bool>>,
    known: Option<Known>,
    pub settings: Settings,
}

impl Name {
    /// Whether two names have the same consonant sounds, such as Catherine and Katharine.
    fn is_twin(&self, other: &Name) -> bool {
        self.ways.iter().any(|a| other.ways.iter().any(|b| a.0 == b.0))
    }
}

/// The words of a name without a final 's, in bytes of the name.
fn name_places(name: &str) -> Vec<Range<usize>> {
    let bare = |at: Range<usize>| at.start..at.start + base(&name[at.clone()]).len();
    word_places(name).into_iter().map(bare).collect()
}

/// From the start of the first to the end of the last.
fn around(places: &[Range<usize>]) -> Range<usize> {
    places.first().map_or(0, |p| p.start)..places.last().map_or(0, |p| p.end)
}

fn has_only_letters(word: &str) -> bool {
    word.chars().all(|c| is_letter(c) || is_accent(c) || is_apostrophe(c))
}

/// A text in ASCII letters. `names_step::ascii` leaves out letters that are no other letter with
/// an accent, as Python does, and turns Łukasz into ukasz.
fn latin(text: &str) -> String {
    const LETTERS: [(char, &str); 15] = [
        ('Æ', "Ae"),
        ('æ', "ae"),
        ('Œ', "Oe"),
        ('œ', "oe"),
        ('Ø', "O"),
        ('Ł', "L"),
        ('Đ', "D"),
        ('đ', "d"),
        ('Ð', "D"),
        ('ð', "d"),
        ('Þ', "Th"),
        ('þ', "th"),
        ('ß', "ss"),
        ('ẞ', "SS"),
        ('ı', "i"),
    ];
    if text.is_ascii() {
        return text.to_string();
    }
    let known = |c: char| LETTERS.iter().find(|l| l.0 == c).map_or(c.into(), |l| l.1.to_string());
    ascii(&text.chars().map(known).collect::<String>())
}

/// Whether `latin` finds something for every letter.
fn is_latin(text: &str) -> bool {
    text.chars().all(|c| !is_letter(c) || !latin(c.encode_utf8(&mut [0; 4])).is_empty())
}

/// How many bytes at the start of the text are these characters.
fn begins(text: &str, part: &str) -> usize {
    let length: usize = text.chars().take(part.chars().count()).map(char::len_utf8).sum();
    if compared(&text[..length]) == compared(part) { length } else { 0 }
}

/// The same for the end of the text.
fn ends(text: &str, part: &str) -> usize {
    let length: usize = text.chars().rev().take(part.chars().count()).map(char::len_utf8).sum();
    if compared(&text[text.len() - length..]) == compared(part) { length } else { 0 }
}

fn compared(text: &str) -> String {
    text.to_lowercase().replace('\u{2019}', "'")
}

/// A word without a final 's.
fn base(word: &str) -> &str {
    match ending(word) {
        Some((before, end)) if end.eq_ignore_ascii_case("s") => before,
        _ => word,
    }
}

impl<C: Fn(&str) -> bool> Names<C> {
    /// A way to say a name is a respelling in plain letters ("shivawn"), or IPA between slashes.
    pub fn new(names: &Said, is_usual: C) -> Names<C> {
        let mut out = Names {
            names: vec![],
            places: HashMap::new(),
            book: NameBook::default(),
            alike: Lookalikes::new(&[], &[], |_| true),
            is_usual,
            seen: Mutex::default(),
            known: None,
            settings: Settings::default(),
        };
        for (name, ways) in names {
            out.learn(name, name);
            ways.iter().for_each(|way| out.learn(name, way));
        }
        out
    }

    /// Protects common names that the engine wrote, see the rules at the top.
    pub fn keep_known(&mut self, is_known: impl Fn(&str) -> bool + Send + Sync + 'static) {
        self.known = Some(Box::new(is_known));
    }

    /// Adds a name, a way to say it, or what the engine wrote when it was said.
    pub fn learn(&mut self, name: &str, heard: &str) {
        let name = name.trim();
        if !name.contains(is_word) {
            return; // an empty line of a list would take words out
        }
        if !self.places.contains_key(name) {
            self.places.insert(name.to_string(), self.names.len());
            let places = name_places(name);
            let mut spoken = places.clone();
            spoken.retain(|at| has_only_letters(&name[at.clone()]));
            self.names.push(Name {
                written: name.to_string(),
                words: places.iter().map(|at| compared(&name[at.clone()])).collect(),
                core: around(&places),
                spoken: around(&spoken),
                short: 6usize.saturating_sub(sound(&latin(name)).len()),
                ways: vec![],
                told: vec![],
            });
        }
        let way = if heard.starts_with('/') { ipa_letters(heard) } else { latin(heard) };
        let letters = plain(&way);
        if letters.is_empty() {
            return;
        }
        self.book.learn(name, if heard.starts_with('/') { heard } else { &way });
        self.alike.learn(name, &way);
        let way = (consonants(&letters), letters);
        let entry = &mut self.names[self.places[name]];
        if entry.ways.first().is_some_and(|spelled| *spelled != way) {
            entry.told.push(way.clone());
        }
        entry.ways.push(way);
    }

    /// Everyday words, and forms of them such as "blanks", which the tokenizer may split.
    fn is_usual(&self, word: &str) -> bool {
        let mut seen = self.seen.lock().unwrap();
        if let Some(&usual) = seen.get(word) {
            return usual;
        }
        if seen.len() > 50_000 {
            seen.clear();
        }
        let usual = self.has_usual_form(word);
        seen.insert(word.to_string(), usual);
        usual
    }

    fn has_usual_form(&self, word: &str) -> bool {
        let lower = word.to_lowercase();
        let known = |stem: &str| stem.len() > 3 && (self.is_usual)(stem);
        let form = |end| {
            let stem = lower.strip_suffix(end)?;
            // "smiling" from "smile"
            Some(known(stem) || end != "s" && known(&format!("{stem}e")))
        };
        (self.is_usual)(&lower)
            || (self.is_usual)(word)
            || ["s", "es", "d", "ed", "ing", "ly"].into_iter().filter_map(form).any(|x| x)
    }

    fn words(&self, text: &str) -> Vec<Word> {
        let places = word_places(text);
        let mut words: Vec<Word> = vec![];
        for (i, at) in places.iter().enumerate() {
            let whole = &text[at.clone()];
            let bare = base(whole);
            let next = places.get(i + 1).map_or(text.len(), |next| next.start);
            let start = match i.checked_sub(1).map(|k| places[k].clone()) {
                Some(last) => starts_after(&text[last.clone()], &text[last.end..at.start]),
                None => true,
            };
            let letters = latin(bare);
            words.push(Word {
                at: at.start..at.start + bare.len(),
                capital: !start && bare.starts_with(char::is_uppercase),
                usual: self.is_usual(bare),
                out: !has_only_letters(bare)
                    || bare == "I"
                    || is_title(bare)
                    || is_contraction(whole),
                joins: bare.len() == whole.len() && joins(&text[at.end..next]),
                sounds: vec![],
                letters,
            });
        }
        self.leave_names(text, &mut words);
        for w in &mut words {
            w.out |= !w.letters.contains(|c: char| c.is_ascii_alphabetic());
            if !w.out {
                w.sounds = codes(&sound(&w.letters));
            }
        }
        words
    }

    /// Takes out the words that are a listed name already.
    fn leave_names(&self, text: &str, words: &mut [Word]) {
        let lower: Vec<String> = words.iter().map(|w| compared(&text[w.at.clone()])).collect();
        for name in &self.names {
            let count = name.words.len();
            for i in 0..(lower.len() + 1).saturating_sub(count.max(1)) {
                if count > 0 && lower[i] == name.words[0] && lower[i..i + count] == name.words {
                    let written = &text[words[i].at.start..words[i + count - 1].at.end];
                    // "Jean Luc" is not yet "Jean-Luc"
                    if compared(written) == compared(&name.written[name.core.clone()]) {
                        words[i..i + count].iter_mut().for_each(|w| w.out = true);
                    }
                }
            }
        }
    }

    /// How far the sounds of a place may be from a name; often less than nothing.
    fn limit(&self, span: &[Word], name: &Name) -> f64 {
        let limits = &self.settings.limits;
        let top = if !span.iter().any(|w| w.capital) {
            limits.lower.max(limits.first)
        } else if is_like_name(span) && !span.iter().all(|w| w.usual) {
            limits.capital
        } else {
            limits.usual
        };
        top - limits.more * (span.len() - 1) as f64 - limits.short * name.short as f64
    }

    /// Whether the words have the same consonant sounds as a name and similar letters.
    fn sounds_same(&self, letters: &str, name: &Name) -> bool {
        Self::sounds_like(letters, &name.ways)
    }

    fn sounds_like(letters: &str, ways: &[(String, String)]) -> bool {
        let letters = plain(letters);
        let sounds = consonants(&letters);
        let same = |(s, l): &(String, String)| *s == sounds && ratio(&letters, l) >= 0.7;
        ways.iter().any(same)
    }

    /// Names that may belong in the text, the likeliest first. No score is needed for this.
    pub fn suggest(&self, text: &str) -> Vec<Suggestion> {
        let words = self.words(text);
        let mut found = vec![];
        let mut from = 0;
        while from < words.len() {
            // words that may be joined, up to a stop, a number, a listed name...
            let mut to = from;
            while !words[to].out && words[to].joins && to + 1 < words.len() && !words[to + 1].out {
                to += 1;
            }
            let run = &words[from..=to];
            if !run[0].out && run.iter().any(Word::is_notable) {
                self.suggest_in(text, run, &mut found);
            }
            from = to + 1;
        }
        let order = |s: &Suggestion| (s.same, s.close);
        found.sort_by(|a, b| {
            let first = order(b).cmp(&order(a)).then(b.likeness.total_cmp(&a.likeness));
            first.then(a.at.start.cmp(&b.at.start)).then(a.at.end.cmp(&b.at.end))
        });
        let mut out: Vec<Suggestion> = vec![];
        for s in found {
            let done = |x: &Suggestion| x.same && x.at.start < s.at.end && s.at.start < x.at.end;
            // two names a place at most
            if !out.iter().any(done) && out.iter().filter(|x| x.at.start == s.at.start).count() < 2
            {
                out.push(s);
            }
        }
        out.truncate(self.settings.most);
        out
    }

    fn suggest_in(&self, text: &str, run: &[Word], found: &mut Vec<Suggestion>) {
        let gap = self.settings.limits.gap;
        let notable = |span: &Range<usize>| run[span.clone()].iter().any(Word::is_notable);
        let near = self.near(run);
        let mut loose: Vec<(usize, usize, usize, f64)> = vec![];
        for first in 0..run.len() {
            let mut heard = String::new();
            for last in first..run.len().min(first + MOST_ALIKE) {
                heard += &run[last].letters;
                let span = first..last + 1;
                let weak = |w: &Word| w.usual && !w.capital;
                if run[span.clone()].iter().any(weak) || heard.len() < 3 {
                    continue;
                }
                let settings = &self.settings;
                let least = if is_like_name(&run[span]) {
                    settings.alike_name
                } else {
                    settings.alike_other
                };
                let alike = self.alike.alike(&heard).into_iter().filter(|a| a.0 >= least);
                loose.extend(alike.map(|(x, name)| (first, last + 1, self.places[name], x)));
            }
        }
        let mut places: Vec<(usize, usize)> = near.iter().map(|p| (p.first, p.last)).collect();
        places.extend(loose.iter().map(|p| (p.0, p.1)));
        places.sort();
        places.dedup();
        for (first, last) in places {
            let span = &run[first..last];
            if !notable(&(first..last)) {
                continue;
            }
            // name, distance of the sounds, likeness
            let mut names: Vec<(usize, f64, f64)> = vec![];
            for p in near.iter().filter(|p| (p.first, p.last) == (first, last)) {
                names.push((self.places[&p.name], p.distance, 0.0));
            }
            for &(.., name, x) in loose.iter().filter(|p| (p.0, p.1) == (first, last)) {
                match names.iter_mut().find(|n| n.0 == name) {
                    Some(n) => n.2 = x.max(n.2),
                    None => names.push((name, 1.0, x)),
                }
            }
            let heard: String = span.iter().map(|w| w.letters.as_str()).collect();
            let place = span[0].at.start..span[span.len() - 1].at.end;
            let usual = span.iter().all(|w| w.usual);
            let written = !usual && text[span[0].at.start..].starts_with(char::is_uppercase);
            let like_name = !usual && is_like_name(span);
            let spelled = |s: &str| s.to_lowercase().replace([' ', '-', '\''], "");
            let fits = names.into_iter().map(|(name, far, likeness)| {
                let n = &self.names[name];
                let said = &n.written[n.spoken.clone()];
                let same = written
                    && spelled(&heard) == spelled(&latin(said))
                    && is_latin(said)
                    && is_latin(&text[place.clone()])
                    && self.whole_place(text, &place, n).1;
                let limit = self.limit(span, n);
                // an everyday word may be one too, if the engine wrote it like a name: "met Beaver"
                let told = span.iter().all(|w| w.capital) && Self::sounds_like(&heard, &n.told);
                let close =
                    same || told || far <= limit / 2.0 || like_name && self.sounds_same(&heard, n);
                Fit { name, far, likeness, same, told, close, near: close || far <= limit }
            });
            let fits: Vec<Fit> = fits.collect();
            for f in &fits {
                let twin = |o: &Fit| {
                    o.name != f.name
                        && o.near
                        && o.same >= f.same
                        && (o.far - f.far).abs() < gap
                        && self.names[o.name].is_twin(&self.names[f.name])
                };
                if f.near && fits.iter().any(twin) || !f.near && (usual || f.likeness == 0.0) {
                    continue;
                }
                let at = self.whole_place(text, &place, &self.names[f.name]).0;
                if text[at.clone()] == self.names[f.name].written {
                    continue;
                }
                let known = !f.same
                    && !self.sounds_same(&heard, &self.names[f.name])
                    && self.known.as_ref().is_some_and(|is| is(&text[place.clone()]));
                if known && !f.close {
                    continue;
                }
                found.push(Suggestion {
                    at,
                    name: self.names[f.name].written.clone(),
                    close: f.close,
                    same: f.same,
                    told: f.told,
                    known,
                    likeness: f.likeness.max(1.0 - f.far),
                });
            }
        }
    }

    /// The place with what the name has around its spoken part, as far as the text has it too, so
    /// that "Casplow's" does not become "Kasplo's's". And whether the name adds no letter or digit.
    fn whole_place(&self, text: &str, at: &Range<usize>, name: &Name) -> (Range<usize>, bool) {
        let (head, tail) = (&name.written[..name.spoken.start], &name.written[name.spoken.end..]);
        let (before, after) = (ends(&text[..at.start], head), begins(&text[at.end..], tail));
        let adds = |part: &str, there: usize| there == 0 && part.contains(is_word);
        (at.start - before..at.end + after, !adds(head, before) && !adds(tail, after))
    }

    /// Names close to the words around the notable ones.
    fn near(&self, run: &[Word]) -> Vec<Place> {
        let limits = &self.settings.limits;
        let mut out = vec![];
        let mut ask = (0..run.len()).filter(|&i| run[i].is_notable()).peekable();
        while let Some(start) = ask.next() {
            let mut end = start;
            while let Some(i) = ask.next_if(|&i| i - end < 2 * MOST) {
                end = i;
            }
            // Further off never matters. Most rare words have no capital, and then this is quick.
            let top = if run[start..=end].iter().any(|w| w.capital) {
                limits.capital
            } else {
                limits.lower.max(limits.first)
            };
            let starts = end + 1;
            let (start, end) = (start.saturating_sub(MOST - 1), run.len().min(end + MOST));
            let sounds: Vec<&Vec<u8>> = run[start..end].iter().map(|w| &w.sounds).collect();
            for p in self.book.near(&sounds, starts - start, top + limits.gap, MOST) {
                out.push(Place { first: p.first + start, last: p.last + start, ..p });
            }
        }
        out
    }

    /// The text with the names that the sound agrees with, and what was changed.
    ///
    /// `fit` gives the log probability of every text it gets, for the sound the text came from.
    /// It is called once at most, and not at all for most texts. If it fails, nothing is changed.
    pub fn fix<E>(
        &self,
        text: &str,
        fit: impl FnOnce(&[String]) -> Result<Vec<f32>, E>,
    ) -> Result<Fixed, E> {
        let mut all = self.suggest(text);
        let ask: Vec<Suggestion> = all.extract_if(.., |s| !s.same).collect();
        let mut losses = vec![];
        if !ask.is_empty() {
            let mut texts = vec![text.to_string()];
            texts.extend(ask.iter().map(|s| put(text, &[(&s.at, &s.name)])));
            let scores = fit(&texts)?;
            // a score that is missing or no number never lets a name in
            let score = |i: usize| scores.get(i).copied().unwrap_or(f32::NAN);
            losses.extend((1..texts.len()).map(|i| score(0) - score(i)));
        }
        Ok(self.choose(text, &all, &ask, &losses))
    }

    /// The changes, given how much lower the text scores with each suggestion of `ask`.
    fn choose(&self, text: &str, same: &[Suggestion], ask: &[Suggestion], losses: &[f32]) -> Fixed {
        let mut taken: Vec<Change> = vec![];
        let mut add = |s: &Suggestion, loss: Option<f32>| {
            let free = taken.iter().all(|c| s.at.end <= c.at.start || c.at.end <= s.at.start);
            if free {
                let heard = text[s.at.clone()].to_string();
                taken.push(Change { at: s.at.clone(), heard, name: s.name.clone(), loss });
            }
            free
        };
        for s in same {
            add(s, None);
        }
        let mut order: Vec<(&Suggestion, f32)> = ask.iter().zip(losses.iter().copied()).collect();
        order.retain(|x| x.1.is_finite());
        order.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut left = self.settings.give_loose;
        for (s, loss) in order {
            let give = match s {
                s if s.told => self.settings.give_told,
                s if s.known => self.settings.give_known,
                _ => self.settings.give,
            };
            if s.close && loss <= give {
                add(s, Some(loss));
            } else if !s.close && loss <= left && add(s, Some(loss)) {
                left -= loss.max(0.0);
            }
        }
        taken.sort_by_key(|c| c.at.start);
        let new: Vec<(&Range<usize>, &str)> =
            taken.iter().map(|c| (&c.at, c.name.as_str())).collect();
        Fixed { text: put(text, &new), changes: taken }
    }
}

/// Whether two words with this between them may be one name.
fn joins(between: &str) -> bool {
    between == "-" || !between.is_empty() && between.chars().all(|c| is_space(c) && c != '\n')
}

/// The text with names in these places, which must be in order.
fn put(text: &str, names: &[(&Range<usize>, &str)]) -> String {
    let (mut out, mut from) = (String::new(), 0);
    for (at, name) in names {
        out += &text[from..at.start];
        out += name;
        from = at.end;
    }
    out + &text[from..]
}

/// The test for everyday words that `Names::new` needs, from the engine's own tokenizer, which
/// keeps them in one piece. `count` gives the number of pieces of a text. Some tokenizers want a
/// space before a word and others add it themselves, so "the" shows how this one has it. None if
/// it is never one piece: then every word would look like a rare one, and like a name.
pub fn everyday_words(count: impl Fn(&str) -> usize) -> Option<impl Fn(&str) -> bool> {
    let space = [" ", ""].into_iter().find(|space| count(&format!("{space}the")) == 1)?;
    Some(move |word: &str| count(&format!("{space}{word}")) == 1)
}

/// What an engine can score in one step.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// Word pieces of one text.
    pub longest: usize,
    pub texts: usize,
    /// Word pieces of all texts, and what each text needs besides.
    pub pieces: usize,
    pub extra: usize,
}

/// Scores texts, for `Names::fix`, with an engine that takes word pieces and only so many at
/// once. A text that is too long gets the lowest score, so no name is put in.
pub fn score_in_steps<E>(
    texts: &[String],
    room: Room,
    encode: impl Fn(&str) -> Vec<u32>,
    mut fit: impl FnMut(&[&[u32]]) -> Result<Vec<f32>, E>,
) -> Result<Vec<f32>, E> {
    let pieces: Vec<Vec<u32>> = texts.iter().map(|t| encode(t)).collect();
    let needs: Vec<usize> = pieces.iter().map(|p| p.len() + room.extra).collect();
    let fits = |i: usize| pieces[i].len() <= room.longest && needs[i] <= room.pieces;
    let mut scores = vec![f32::NEG_INFINITY; texts.len()];
    if texts.is_empty() || !fits(0) {
        return Ok(scores); // nothing to compare with
    }
    let mut wait = (0..texts.len()).filter(|&i| fits(i)).peekable();
    while wait.peek().is_some() {
        let (mut step, mut used) = (vec![], 0);
        while let Some(i) =
            wait.next_if(|&i| step.len() < room.texts && used + needs[i] <= room.pieces)
        {
            used += needs[i];
            step.push(i);
        }
        let texts: Vec<&[u32]> = step.iter().map(|&i| &pieces[i][..]).collect();
        for (i, score) in step.into_iter().zip(fit(&texts)?) {
            scores[i] = score;
        }
    }
    Ok(scores)
}
