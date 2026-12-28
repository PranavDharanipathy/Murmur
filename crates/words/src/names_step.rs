//! Puts listed names into finished text, by how they sound.
//!
//! Text in, text out: no model, no audio, no word probabilities, so it runs after any engine.
//! The user's names come with optional ways to say them: a respelling, or IPA between slashes.
//! Every run of one to four words is compared with every name.
//!
//! A match counts when it is close enough. How close depends on how the engine wrote the words:
//! names come out capitalized, so lower-case words must match almost exactly, and so must the
//! first word of a sentence. A second name that fits nearly as well means no change.
//!
//! `common` says whether a word is an everyday one (see `whole_words`). Everyday words are left
//! alone unless they are capitalized in mid-sentence and sound just like the name ("Doctor Win"
//! for Nguyen). So a name that sounds like an everyday word stays wrong when the engine writes
//! that word in lower case: text alone can't tell "ask Rain" from "ask rain".
//!
//! `NamesStep` is an earlier way, with the same answers as the Python code that this crate was
//! translated from, mistakes included. Tests compare with it. Programs should use `correct::Names`.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use crate::pattern::{Pattern, Rules};
use crate::sound_names::Said;
use crate::unicode::{is_space, is_word, split, squeeze, take_apart};

/// Letters to rough sounds. Upper case marks sounds that have no single letter.
static SOUND: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(&[
        (r"^kn|^gn|^pn", "n"),
        (r"^wr", "r"),
        (r"^ps", "s"),
        (r"^x", "z"),
        (r"^pt", "t"),
        (r"^wh", "w"),
        (r"^mb", "mb"),
        (r"tch", "C"),
        (r"sch(?=[lmnw])", "S"),
        (r"sch", "sk"),
        (r"ch(?=r)", "k"),
        (r"ch", "C"),
        (r"sh", "S"),
        (r"[st]ion", "Sun"),
        (r"[ct]ia", "Sa"),
        (r"ph", "f"),
        (r"th", "T"),
        (r"gh(?=[aeiou])", "g"),
        (r"(?<=[aeiou])gh(?=t|$)", ""),
        (r"gh", "g"),
        (r"dg(?=[eiy])", "J"),
        (r"dj", "J"),
        (r"ck", "k"),
        (r"cc(?=[eiy])", "ks"),
        (r"c(?=[eiy])", "s"),
        (r"c", "k"),
        (r"qu", "kw"),
        (r"q", "k"),
        (r"x", "ks"),
        (r"j", "J"),
        (r"g(?=e$)", "J"),
        (r"zh", "J"),
        (r"ng(?=$|[^aeiou])", "N"),
        (r"mb$", "m"),
        (r"ll", "l"),
        (r"([bdfgklmnprstvz])\1", r"\1"),
        (r"(?<=[aeiouy][bcdfgklmnpstvzCSTJ])e$", ""),
        (r"(?<=[aeiouy][bcdfgklmnpstvzCSTJ])es$", "s"),
        (r"igt", "It"),
        (r"h(?![aeiouy])", ""),
        (r"ee|ea|ie|ei(?!r)|^i$|y$|ey$", "I"),
        (r"ay|ai", "A"),
        (r"oo|ou(?!r)|ew|ue|ui", "U"),
        (r"ow|oa|oe", "O"),
        (r"aw|au", "o"),
        (r"oy|oi", "OI"),
        (r"(?<=[aeiouAIOU])w", ""),
        (r"^y(?=[aeiou])", "Y"),
        (r"y", "i"),
    ])
});

const IPA: [(&str, &str); 36] = [
    ("tʃ", "C"),
    ("dʒ", "J"),
    ("oʊ", "O"),
    ("əʊ", "O"),
    ("eɪ", "A"),
    ("aɪ", "i"),
    ("aʊ", "O"),
    ("ɔɪ", "OI"),
    ("ju", "YU"),
    ("ʃ", "S"),
    ("ʒ", "J"),
    ("θ", "T"),
    ("ð", "T"),
    ("ŋ", "N"),
    ("ɡ", "g"),
    ("ɹ", "r"),
    ("ɾ", "t"),
    ("j", "Y"),
    ("i", "I"),
    ("ɪ", "i"),
    ("u", "U"),
    ("ʊ", "U"),
    ("ɛ", "e"),
    ("ɜ", "er"),
    ("ɝ", "er"),
    ("ɚ", "er"),
    ("ə", "a"),
    ("ʌ", "u"),
    ("ɐ", "a"),
    ("æ", "a"),
    ("ɑ", "o"),
    ("ɔ", "o"),
    ("ɒ", "o"),
    ("x", "k"),
    ("ɫ", "l"),
    ("ʔ", ""),
];

/// Rough sounds of a word or phrase, one character per sound.
pub fn sound(text: &str) -> String {
    let text = text.to_lowercase().replace('\'', "");
    let words = text.split(|c: char| !c.is_ascii_lowercase()).filter(|w| !w.is_empty());
    squeeze(&words.map(|w| SOUND.apply(w.to_string())).collect::<String>())
}

/// Rough sounds of a pronunciation in IPA, such as "ʃɪvˈɔn".
pub fn ipa_sound(text: &str) -> String {
    let text: String = text.chars().filter(|&c| !"ˈˌː./".contains(c) && !is_space(c)).collect();
    let (mut out, mut rest) = (String::new(), text.as_str());
    while let Some(c) = rest.chars().next() {
        if let Some((ipa, sounds)) = IPA.iter().find(|(ipa, _)| rest.starts_with(ipa)) {
            out += sounds;
            rest = &rest[ipa.len()..];
        } else {
            if "abdefghklmnoprstvwz".contains(c) {
                out.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    squeeze(&out)
}

/// How to write the sounds that have no letter, for `ipa_letters`.
const READ: [(char, &str); 10] = [
    ('C', "ch"),
    ('J', "j"),
    ('O', "oh"),
    ('A', "ay"),
    ('I', "ee"),
    ('U', "oo"),
    ('S', "sh"),
    ('T', "th"),
    ('N', "ng"),
    ('Y', "y"),
];

/// A pronunciation in IPA as plain letters.
pub fn ipa_letters(text: &str) -> String {
    let letters = |c: char| READ.iter().find(|r| r.0 == c).map_or(c.into(), |r| r.1.to_string());
    ipa_sound(text).chars().map(letters).collect()
}

const SOUNDS: &str = "abcdefghijklmnopqrstuvwxyzAIOUSCJTNY";
const VOWELS: &str = "aeiouAIOU";
const GROUPS: [&str; 16] = [
    "pb", "td", "kg", "fv", "szJCST", "mnN", "lr", "wv", "Tfd", "IiY", "IeiA", "uUO", "aoOu",
    "aeu", "Uw", "rw",
];

/// What it costs to hear one sound for another.
fn swap(a: char, b: char) -> f32 {
    if a == b {
        return 0.0;
    }
    if GROUPS.iter().any(|g| g.contains(a) && g.contains(b)) {
        return 0.3;
    }
    match (VOWELS.contains(a), VOWELS.contains(b)) {
        (true, true) => 0.45,
        (false, false) => 1.0,
        _ => 1.2,
    }
}

/// What it costs to miss a sound, or to hear one too many.
fn skip(c: char) -> f32 {
    match c {
        'h' => 0.35,
        _ if VOWELS.contains(c) => 0.35,
        'r' | 'l' | 'w' | 'Y' => 0.6,
        _ => 0.8,
    }
}

struct Costs {
    skip: [f32; 36],
    swap: [[f32; 36]; 36],
}

static COSTS: LazyLock<Costs> = LazyLock::new(|| {
    let all: Vec<char> = SOUNDS.chars().collect();
    Costs {
        skip: std::array::from_fn(|a| skip(all[a])),
        swap: std::array::from_fn(|a| std::array::from_fn(|b| swap(all[a], all[b]))),
    }
});

/// Sounds as places in `SOUNDS`.
pub(crate) fn codes(sounds: &str) -> Vec<u8> {
    sounds.chars().map(|c| SOUNDS.find(c).expect("a known sound") as u8).collect()
}

struct Form {
    name: String,
    sounds: String,
    codes: Vec<u8>,
    /// The cost of missing the first 0, 1, 2... sounds.
    skips: Vec<f32>,
}

/// A place that sounds like a name: words `first..last`. The distance is a weighted edit
/// distance per sound: 0 is the same, 1 is unrelated.
#[derive(Clone, Debug, PartialEq, PartialOrd)]
pub struct Place {
    pub distance: f64,
    pub first: usize,
    pub last: usize,
    pub name: String,
}

#[derive(Default)]
pub struct NameBook {
    forms: Vec<Form>,
}

impl NameBook {
    /// Names with the ways to say them. The spelling itself is always tried too.
    pub fn new(names: &Said) -> NameBook {
        let mut book = NameBook::default();
        for (name, ways) in names {
            book.learn(name, name);
            ways.iter().for_each(|way| book.learn(name, way));
        }
        book
    }

    /// Adds a way the name is said ("shivawn", or IPA as "/ʃɪvˈɔn/"), or what the model wrote
    /// when it was said.
    pub fn learn(&mut self, name: &str, heard: &str) {
        let sounds = if heard.starts_with('/') { ipa_sound(heard) } else { sound(heard) };
        if sounds.is_empty() || self.forms.iter().any(|f| f.name == name && f.sounds == sounds) {
            return;
        }
        let codes = codes(&sounds);
        let mut skips = vec![0.0];
        for &c in &codes {
            skips.push(skips[skips.len() - 1] + COSTS.skip[c as usize]);
        }
        self.forms.push(Form { name: name.to_string(), sounds, codes, skips });
    }

    /// Places in the text nearer than `limit` to a name, closest first, of at most `most` words.
    pub fn spans(&self, text: &str, limit: f64, most: usize) -> Vec<Place> {
        let words: Vec<Vec<u8>> = split(text).map(|w| codes(&sound(w))).collect();
        self.near(&words.iter().collect::<Vec<_>>(), words.len(), limit, most)
    }

    /// Only places that start in the first `starts` words.
    pub(crate) fn near(
        &self,
        words: &[&Vec<u8>],
        starts: usize,
        limit: f64,
        most: usize,
    ) -> Vec<Place> {
        let longest = 2 * self.forms.iter().map(|f| f.codes.len()).max().unwrap_or(0);
        let mut found = vec![];
        let mut row = vec![];
        for first in 0..starts {
            // the sounds that follow this word, and where each word ends
            let (mut run, mut ends) = (vec![], vec![]);
            for (k, word) in words[first..].iter().take(most).enumerate() {
                run.extend_from_slice(word);
                if !word.is_empty() && run.len() <= longest {
                    ends.push((run.len(), first + k + 1));
                }
            }
            for form in &self.forms {
                // Longer runs are too far away: each sound too many costs at least this.
                const LEAST: f64 = 0.35;
                let size = form.codes.len() as f64;
                let far = |e: &&(usize, usize)| (e.0 as f64 - size) * LEAST > limit * e.0 as f64;
                let Some(&(length, _)) = ends.iter().rev().find(|e| e.0 as f64 <= size || !far(e))
                else {
                    continue;
                };
                row.clear();
                row.extend_from_slice(&form.skips);
                let mut ends = ends.iter().peekable();
                // Distances only grow, so past this no end can be near. The margin is for rounding.
                let hopeless = (limit * form.codes.len().max(length) as f64) as f32 + 0.01;
                for (step, &c) in run[..length].iter().enumerate() {
                    if hear(&mut row, form, c as usize) > hopeless {
                        break;
                    }
                    if let Some(&(_, last)) = ends.next_if(|e| e.0 == step + 1) {
                        let size = form.codes.len();
                        let distance = f64::from(row[size]) / size.max(step + 1) as f64;
                        if distance < limit {
                            found.push((distance, first, last, form.name.as_str()));
                        }
                    }
                }
            }
        }
        found.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // a name with several forms counts once a place, with the closest
        let mut seen = HashSet::new();
        found.retain(|&(_, first, last, name)| seen.insert((first, last, name)));
        let place = |(distance, first, last, name): (f64, usize, usize, &str)| Place {
            distance,
            first,
            last,
            name: name.to_string(),
        };
        found.into_iter().map(place).collect()
    }
}

/// One step of the edit distance: `row[k]` is the distance of the sounds so far to the first k of
/// the form. The order of the additions matters: Python's numbers are rounded the same way.
/// Returns the smallest distance.
fn hear(row: &mut [f32], form: &Form, c: usize) -> f32 {
    let (missed, swaps) = (COSTS.skip[c], &COSTS.swap[c]);
    let mut left = row[0];
    row[0] += missed;
    let mut least = row[0];
    let mut nearest = row[0];
    for ((d, &skips), &sound) in row[1..].iter_mut().zip(&form.skips[1..]).zip(&form.codes) {
        let here = (*d + missed).min(left + swaps[sound as usize]);
        left = *d;
        least = least.min(here - skips);
        *d = least + skips;
        nearest = nearest.min(*d);
    }
    nearest
}

const TITLES: [&str; 6] = ["dr", "mr", "mrs", "ms", "st", "prof"];

/// A name in ASCII letters, as it is compared.
pub fn ascii(name: &str) -> String {
    let name = name.replace('ł', "l").replace('ø', "o");
    take_apart(&name).chars().filter(char::is_ascii).collect()
}

/// An everyday-word test from an engine's own tokenizer, which keeps such words in one piece.
/// `count` gives the number of tokens of a text.
pub fn whole_words(count: impl Fn(&str) -> usize) -> impl Fn(&str) -> bool {
    let seen = Mutex::new(HashMap::new());
    move |word| {
        if let Some(&whole) = seen.lock().unwrap().get(word) {
            return whole;
        }
        let whole = count(&format!(" {word}")) == 1;
        seen.lock().unwrap().insert(word.to_string(), whole);
        whole
    }
}

/// How far apart the sounds may be, 0 to 1.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// A capitalized word.
    pub capital: f64,
    /// The first word of a sentence.
    pub first: f64,
    /// A lower-case word.
    pub lower: f64,
    /// A capitalized everyday word.
    pub usual: f64,
    /// What each extra word takes off.
    pub more: f64,
    /// What each sound short of six takes off.
    pub short: f64,
    /// How much closer than the next name it must be.
    pub gap: f64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            capital: 0.30,
            first: 0.10,
            lower: 0.08,
            usual: 0.07,
            more: 0.03,
            short: 0.03,
            gap: 0.03,
        }
    }
}

/// What the rules need to know about a word of the text.
struct Word {
    /// Without punctuation and without a final 's.
    bare: String,
    sounds: Vec<u8>,
    capital: bool,
    usual: bool,
    title: bool,
    /// "I", or "I" with an ending.
    me: bool,
    /// Ends a sentence.
    stop: bool,
    /// Ends in a mark that separates words, such as a comma.
    pause: bool,
    /// Is a listed name already.
    right: bool,
}

fn bare(word: &str) -> String {
    let word = word.strip_suffix("'s").unwrap_or(word);
    word.chars().filter(|&c| is_word(c) || c == '\'').collect()
}

pub(crate) fn is_title(word: &str) -> bool {
    TITLES.contains(&word.to_lowercase().as_str())
}

pub struct NamesStep<C> {
    /// Names as compared, and as written.
    write: HashMap<String, String>,
    book: NameBook,
    listed: HashSet<String>,
    common: C,
    limits: Limits,
}

impl<C: Fn(&str) -> bool> NamesStep<C> {
    pub fn new(names: &Said, common: C) -> NamesStep<C> {
        NamesStep::with_limits(names, common, Limits::default())
    }

    pub fn with_limits(names: &Said, common: C, limits: Limits) -> NamesStep<C> {
        let mut compared: Vec<(String, Vec<String>)> = vec![];
        for (name, ways) in names {
            // of names that are the same in ASCII, the last one counts
            let name = ascii(name);
            match compared.iter_mut().find(|(n, _)| *n == name) {
                Some(before) => before.1 = ways.clone(),
                None => compared.push((name, ways.clone())),
            }
        }
        NamesStep {
            write: names.iter().map(|(n, _)| (ascii(n), n.clone())).collect(),
            book: NameBook::new(&compared),
            listed: names.iter().map(|(n, _)| n.to_lowercase()).collect(),
            common,
            limits,
        }
    }

    /// Adds what the engine wrote when this name was said.
    pub fn learn(&mut self, name: &str, heard: &str) {
        self.write.entry(ascii(name)).or_insert_with(|| name.to_string());
        self.listed.insert(name.to_lowercase());
        self.book.learn(&ascii(name), heard);
    }

    fn word(&self, word: &str) -> Word {
        let bare = bare(word);
        let lower = bare.to_lowercase();
        let marks: &[char] = &['.', ',', '?', '!', ';', ':', '"', '\''];
        let name = word.trim_matches(marks).to_lowercase();
        let end = word.trim_end_matches(['"', '\'', ')', ']']);
        Word {
            sounds: codes(&sound(word)),
            capital: bare.starts_with(char::is_uppercase),
            usual: !bare.is_empty() && ((self.common)(&lower) || (self.common)(&bare)),
            title: is_title(&bare),
            me: bare == "I" || bare.starts_with("I'"),
            stop: end.ends_with(['.', '?', '!']) && !is_title(word.trim_matches('.')),
            pause: word.ends_with([',', ';', ':']),
            right: self.listed.contains(name.strip_suffix("'s").unwrap_or(&name)),
            bare,
        }
    }

    /// How far the sounds of a place may be from the name; negative for never.
    fn allowed(&self, words: &[Word], place: &Place) -> f64 {
        let limits = &self.limits;
        let span = &words[place.first..place.last];
        // never across a stop
        if span[..span.len() - 1].iter().any(|w| w.stop || w.pause) {
            return -1.0;
        }
        if span.iter().any(|w| w.bare.is_empty() || w.me || w.title) {
            return -1.0;
        }
        let first = place.first == 0 || words[place.first - 1].stop;
        let usual = span.iter().all(|w| w.usual);
        let top = if !span[first as usize..].iter().any(|w| w.capital) {
            // nothing but the sentence's own capital
            match (usual, first) {
                (true, _) => -1.0,
                (_, true) => limits.first,
                _ => limits.lower,
            }
        } else if usual || span.iter().any(|w| w.usual && !w.capital) {
            limits.usual // "Machine never" is not a name
        } else {
            limits.capital
        };
        let short = 6usize.saturating_sub(sound(&place.name).len());
        top - limits.more * (span.len() - 1) as f64 - limits.short * short as f64
    }

    /// Close names around the words that could be one. Everyday words alone never are, so most
    /// text costs nothing.
    fn near(&self, words: &[Word]) -> Vec<Place> {
        const MOST: usize = 4;
        let possible = |&i: &usize| {
            let w = &words[i];
            !w.bare.is_empty() && (i > 0 && w.capital || !w.usual)
        };
        let mut ask = (0..words.len()).filter(possible).peekable();
        // further off never matters
        let reach = self.limits.capital + self.limits.gap;
        let mut out = vec![];
        while let Some(start) = ask.next() {
            let mut end = start;
            while let Some(i) = ask.next_if(|&i| i - end < 2 * MOST) {
                end = i;
            }
            let (start, end) = (start.saturating_sub(MOST - 1), words.len().min(end + MOST));
            let sounds: Vec<&Vec<u8>> = words[start..end].iter().map(|w| &w.sounds).collect();
            for place in self.book.near(&sounds, sounds.len(), reach, MOST) {
                out.push(Place { first: place.first + start, last: place.last + start, ..place });
            }
        }
        out.sort_by(|a, b| a.partial_cmp(b).unwrap());
        out
    }

    /// The places to change, closest first.
    pub fn matches(&self, text: &str) -> Vec<Place> {
        let words: Vec<Word> = split(text).map(|w| self.word(w)).collect();
        let near = self.near(&words);
        let mut used: Vec<Place> = vec![];
        for p in &near {
            if words[p.first..p.last].iter().any(|w| w.right)
                || p.distance > self.allowed(&words, p)
            {
                continue;
            }
            // they are sorted, so the first other name here is the closest one
            let rival =
                near.iter().find(|x| x.name != p.name && x.first < p.last && p.first < x.last);
            if rival.map_or(1.0, |x| x.distance) - p.distance < self.limits.gap {
                continue;
            }
            if used.iter().all(|u| p.first >= u.last || p.last <= u.first) {
                used.push(p.clone());
            }
        }
        used
    }

    /// The text with the names put in, and single spaces between the words.
    pub fn fix(&self, text: &str) -> String {
        static TAIL: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"('s)?[^\w]*$"));
        let mut places = self.matches(text);
        places.sort_by_key(|p| std::cmp::Reverse(p.first));
        let mut words: Vec<String> = split(text).map(str::to_string).collect();
        for p in places {
            let (first, last) = (&words[p.first], &words[p.last - 1]);
            let head = &first[..first.find(is_word).unwrap_or(first.len())];
            let tail = TAIL.find(last, 0).and_then(|s| s[0]).map_or("", |(a, b)| &last[a..b]);
            let new = format!("{head}{}{tail}", self.write[&p.name]);
            words.splice(p.first..p.last, [new]);
        }
        words.join(" ")
    }
}
