//! What Python's `str`, `re` and `unicodedata` say about characters (Unicode 15.0).
//!
//! The standard library has no categories and no decomposition, so data/unicode.txt holds them.

use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Letter,
    Digit,
    /// Other characters that count as numeric, such as "½".
    Number,
    /// A mark that takes no room (category Mn), such as an accent.
    Accent,
    /// Any other mark, symbol or punctuation.
    Symbol,
    Other,
}

struct Tables {
    /// First and last character of each run.
    kinds: Vec<(u32, u32, Kind)>,
    apart: HashMap<char, Vec<char>>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let (kinds, apart) =
        include_str!("../data/unicode.txt").split_once("\n\n").expect("two parts in unicode.txt");
    let hex = |s: &str| u32::from_str_radix(s, 16).expect("a hexadecimal number");
    let char = |c: u32| char::from_u32(c).expect("a character");
    // every entry is first.count.value
    let entry = |s: &'static str| {
        let mut parts = s.split('.');
        let mut next = || parts.next().expect("three parts in an entry");
        (hex(next()), hex(next()), next())
    };
    let kinds = kinds.split_whitespace().map(entry).map(|(first, count, kind)| {
        let kind = match kind {
            "L" => Kind::Letter,
            "D" => Kind::Digit,
            "N" => Kind::Number,
            "M" => Kind::Accent,
            _ => Kind::Symbol,
        };
        (first, first + count - 1, kind)
    });
    let mut all = HashMap::new();
    for (first, count, to) in apart.split_whitespace().map(entry) {
        let to: Vec<u32> = to.split(',').map(hex).collect();
        // in a run, each next character has the next target
        for k in 0..count {
            all.insert(char(first + k), to.iter().map(|&c| char(c + k)).collect());
        }
    }
    Tables { kinds: kinds.collect(), apart: all }
});

fn kind(c: char) -> Kind {
    let kinds = &TABLES.kinds;
    let at = kinds.partition_point(|&(_, last, _)| last < c as u32);
    match kinds.get(at) {
        Some(&(first, _, kind)) if first <= c as u32 => kind,
        _ => Kind::Other,
    }
}

/// `\w`
pub fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    matches!(kind(c), Kind::Letter | Kind::Digit | Kind::Number)
}

/// `\s`, and what `split()` splits at
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `\d`
pub fn is_digit(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_digit() } else { kind(c) == Kind::Digit }
}

/// The value of a digit in any script.
pub fn digit(c: char) -> Option<u8> {
    if !is_digit(c) {
        return None;
    }
    let runs = &TABLES.kinds;
    let run = runs.partition_point(|&(_, last, _)| last < c as u32);
    Some(((c as u32 - runs[run].0) % 10) as u8)
}

/// `isalpha()`
pub fn is_letter(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphabetic() } else { kind(c) == Kind::Letter }
}

pub fn is_accent(c: char) -> bool {
    !c.is_ascii() && kind(c) == Kind::Accent
}

/// Marks, symbols and punctuation, accents included.
pub fn is_symbol(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    matches!(kind(c), Kind::Accent | Kind::Symbol)
}

/// `split()`
pub fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|w| !w.is_empty())
}

/// The parts of every character (NFKD), except that several marks on one letter are not sorted.
/// Everything here drops marks or puts a space for them, so their order never shows.
pub fn take_apart(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let hangul = (c as u32).wrapping_sub(0xac00);
        if c.is_ascii() {
            out.push(c);
        } else if hangul < 11172 {
            let parts = [0x1100 + hangul / 588, 0x1161 + hangul % 588 / 28, 0x11a7 + hangul % 28];
            let count = if hangul.is_multiple_of(28) { 2 } else { 3 };
            out.extend(parts[..count].iter().filter_map(|&c| char::from_u32(c)));
        } else if let Some(parts) = TABLES.apart.get(&c) {
            out.extend(parts);
        } else {
            out.push(c);
        }
    }
    out
}

/// Every letter that repeats at once, once.
pub fn squeeze(text: &str) -> String {
    let mut last = None;
    text.chars().filter(|&c| last.replace(c) != Some(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_characters() {
        assert!(is_word('é') && is_word('½') && is_word('_') && !is_word('\u{301}'));
        assert!(is_space('\x1f') && is_space('\u{a0}') && !is_space('\u{200b}'));
        assert_eq!((digit('7'), digit('٣'), digit('x')), (Some(7), Some(3), None));
        assert!(is_symbol('€') && is_symbol('—') && !is_symbol('a'));
    }

    #[test]
    fn takes_characters_apart() {
        assert_eq!(take_apart("é ﬁ ½ ｗ"), "e\u{301} fi 1\u{2044}2 w");
        assert_eq!(take_apart("한가"), "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1161}");
    }
}
