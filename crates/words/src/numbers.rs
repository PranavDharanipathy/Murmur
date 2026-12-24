//! Spelled-out numbers to digits: Whisper's EnglishNumberNormalizer (MIT license, OpenAI).
//!
//! - removes any commas
//! - keeps suffixes such as `1960s`, `274th`, `32nd`
//! - puts currency signs before the number: `20 million dollars` -> `$20000000`
//! - writes `one` and `ones` as words
//! - reads single digits in a row as one number: `one oh one` -> `101`
//!
//! Its odd results are kept too, because scores are only comparable with the same rules.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::pattern::{Pattern, Rules};
use crate::unicode::{digit, split};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Zero,
    One(u32),
    OneEnd(u32, &'static str),
    Ten(u32),
    TenEnd(u32, &'static str),
    /// A power of ten, by its number of zeros.
    Power(usize),
    PowerEnd(usize, &'static str),
    Before(char),
    After(char),
    Per,
    Percent,
    And,
    Times(usize),
    Point,
}
use Kind::*;

static KINDS: LazyLock<HashMap<String, Kind>> = LazyLock::new(|| {
    let mut kinds = HashMap::new();
    let mut add = |word: &str, kind| kinds.insert(word.to_string(), kind);
    for word in ["o", "oh", "zero"] {
        add(word, Zero);
    }
    let ones = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen \
                fifteen sixteen seventeen eighteen nineteen";
    for (word, n) in ones.split(' ').zip(1..) {
        add(word, One(n));
        add(&if n == 6 { "sixes".to_string() } else { format!("{word}s") }, OneEnd(n, "s"));
        if n > 3 && n != 5 && n != 12 {
            let end = if word.ends_with('t') { "h" } else { "th" };
            add(&format!("{word}{end}"), OneEnd(n, "th"));
        }
    }
    for (word, n, end) in [
        ("zeroth", 0, "th"),
        ("first", 1, "st"),
        ("second", 2, "nd"),
        ("third", 3, "rd"),
        ("fifth", 5, "th"),
        ("twelfth", 12, "th"),
    ] {
        add(word, OneEnd(n, end));
    }
    let tens = "twenty thirty forty fifty sixty seventy eighty ninety";
    for (word, n) in tens.split(' ').zip(2..) {
        add(word, Ten(n * 10));
        add(&word.replace('y', "ies"), TenEnd(n * 10, "s"));
        add(&word.replace('y', "ieth"), TenEnd(n * 10, "th"));
    }
    let powers = "thousand million billion trillion quadrillion quintillion sextillion septillion \
                  octillion nonillion decillion";
    let powers = powers.split(' ').zip((3..).step_by(3));
    for (word, zeros) in std::iter::once(("hundred", 2)).chain(powers) {
        add(word, Power(zeros));
        add(&format!("{word}s"), PowerEnd(zeros, "s"));
        add(&format!("{word}th"), PowerEnd(zeros, "th"));
    }
    for (word, kind) in [
        ("minus", Before('-')),
        ("negative", Before('-')),
        ("plus", Before('+')),
        ("positive", Before('+')),
        ("pound", After('£')),
        ("pounds", After('£')),
        ("euro", After('€')),
        ("euros", After('€')),
        ("dollar", After('$')),
        ("dollars", After('$')),
        ("cent", After('¢')),
        ("cents", After('¢')),
        ("per", Per),
        ("percent", Percent),
        ("and", And),
        ("double", Times(2)),
        ("triple", Times(3)),
        ("point", Point),
    ] {
        add(word, kind);
    }
    kinds
});

fn kind(word: Option<&str>) -> Option<Kind> {
    KINDS.get(word?).copied()
}

/// A number read so far, in digits, so that it can have any length.
#[derive(Clone, PartialEq)]
enum Value {
    Whole(String),
    /// Digits as they were said, perhaps with a point or leading zeros.
    Text(String),
}
use Value::*;

impl Value {
    fn text(&self) -> &str {
        match self {
            Whole(s) | Text(s) => s,
        }
    }

    /// Adds a number below 100 if there is room for it, or else writes it behind.
    fn join(self, n: u32) -> Value {
        let room = if n < 10 { "0" } else { "00" };
        match self {
            Whole(s) if s == "0" => Whole(n.to_string()),
            Whole(s) if s.ends_with(room) => {
                Whole(format!("{}{n:0width$}", &s[..s.len() - room.len()], width = room.len()))
            }
            Whole(s) | Text(s) => Text(format!("{s}{n}")),
        }
    }

    /// The last three digits times a power of ten, plus the rest.
    fn grow(&self, zeros: usize) -> String {
        let digits = self.text();
        let (rest, last) = digits.split_at(digits.len().saturating_sub(3));
        let rest = if rest.is_empty() { String::new() } else { format!("{rest}000") };
        add(&rest, &format!("{last}{}", "0".repeat(zeros)))
    }

    /// A text times a power of ten, if it is a number and the result is whole.
    fn shift(&self, zeros: usize) -> Option<String> {
        let (whole, part) = self.text().split_once('.').unwrap_or((self.text(), ""));
        if whole.is_empty() && part.is_empty() {
            return None;
        }
        let part = digits(part)?;
        let part = part.trim_end_matches('0');
        let missing = zeros.checked_sub(part.len())?;
        Some(trim(&format!("{}{part}{}", digits(whole)?, "0".repeat(missing))))
    }
}

fn trim(digits: &str) -> String {
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() { "0".to_string() } else { digits.to_string() }
}

/// ASCII digits for digits of any script.
fn digits(text: &str) -> Option<String> {
    text.chars().map(|c| digit(c).map(|d| (b'0' + d) as char)).collect()
}

/// The sum of two whole numbers.
fn add(a: &str, b: &str) -> String {
    let mut out = vec![];
    let (mut a, mut b) = (a.bytes().rev(), b.bytes().rev());
    let mut carry = 0;
    loop {
        let (x, y) = (a.next(), b.next());
        if x.is_none() && y.is_none() && carry == 0 {
            break;
        }
        let sum = x.map_or(0, |x| x - b'0') + y.map_or(0, |y| y - b'0') + carry;
        out.push((b'0' + sum % 10) as char);
        carry = sum / 10;
    }
    trim(&out.into_iter().rev().collect::<String>())
}

/// Digits, perhaps with a point and more digits.
fn is_numeric(word: &str) -> bool {
    let all = |s: &str| !s.is_empty() && s.chars().all(|c| digit(c).is_some());
    word.split_once('.').map_or_else(|| all(word), |(a, b)| all(a) && all(b))
}

#[derive(Default)]
struct Output {
    words: Vec<String>,
    prefix: Option<char>,
    value: Option<Value>,
}

impl Output {
    fn put(&mut self, text: &str) {
        let prefix = self.prefix.take().map_or(String::new(), String::from);
        self.words.push(prefix + text);
        self.value = None;
    }

    /// Puts out the number read so far.
    fn flush(&mut self) {
        if let Some(value) = self.value.take() {
            self.put(value.text());
        }
    }

    /// Writes digits behind the number read so far; a zero before them is dropped.
    fn push(&mut self, digits: &str) {
        let before = self.value.take().filter(|v| *v != Whole("0".to_string()));
        self.value = Some(Text(before.as_ref().map_or("", Value::text).to_string() + digits));
    }
}

/// The number read so far with a word from one to nineteen.
fn with_one(value: Option<Value>, before: Option<Kind>, n: u32) -> Value {
    match value {
        None => Whole(n.to_string()),
        // twenty one: the last zero becomes the digit
        Some(Text(s)) if matches!(before, Some(Ten(_))) && n < 10 => {
            Text(format!("{}{n}", &s[..s.len() - 1]))
        }
        Some(Whole(s)) if matches!(before, Some(One(_))) => Text(format!("{s}{n}")),
        Some(value) => value.join(n),
    }
}

fn with_ten(value: Option<Value>, n: u32) -> Value {
    value.map_or_else(|| Whole(n.to_string()), |v| v.join(n))
}

fn power(zeros: usize) -> String {
    format!("1{}", "0".repeat(zeros))
}

fn process(words: &[&str]) -> Vec<String> {
    let mut out = Output::default();
    let mut skip = false;
    for (i, &word) in words.iter().enumerate() {
        if std::mem::take(&mut skip) {
            continue;
        }
        let before = kind(i.checked_sub(1).map(|i| words[i]));
        let next_word = words.get(i + 1).copied();
        let next = kind(next_word);
        let next_is_numeric = next_word.is_some_and(is_numeric);

        let number = word.trim_start_matches(['-', '+', '£', '€', '$', '¢']);
        let sign = word.chars().next().filter(|c| word.len() - number.len() == c.len_utf8());
        if (sign.is_some() || number.len() == word.len()) && is_numeric(number) {
            if let Some(Text(s)) = &mut out.value
                && s.ends_with('.')
            {
                s.push_str(word); // decimals, or parts of an internet address
                continue;
            }
            out.flush();
            out.prefix = sign.or(out.prefix);
            let text = Text(number.to_string());
            out.value = Some(text.shift(0).map_or(text, Whole));
            continue;
        }
        let Some(this) = kind(Some(word)) else {
            out.flush();
            out.put(word);
            continue;
        };
        match this {
            Zero => out.push("0"),
            One(n) => out.value = Some(with_one(out.value.take(), before, n)),
            OneEnd(n, end) => {
                let value = with_one(out.value.take(), before, n);
                out.put(&format!("{}{end}", value.text()));
            }
            Ten(n) => out.value = Some(with_ten(out.value.take(), n)),
            TenEnd(n, end) => {
                let value = with_ten(out.value.take(), n);
                out.put(&format!("{}{end}", value.text()));
            }
            Power(zeros) => {
                let new = match &out.value {
                    None => power(zeros),
                    Some(Whole(s)) if s != "0" => Whole(s.clone()).grow(zeros),
                    Some(value) => value.shift(zeros).unwrap_or_else(|| {
                        out.flush();
                        power(zeros)
                    }),
                };
                out.value = Some(Whole(new));
            }
            PowerEnd(zeros, end) => {
                let new = match &out.value {
                    None => power(zeros),
                    Some(value @ Whole(_)) => value.grow(zeros),
                    Some(value) => value.shift(zeros).unwrap_or_else(|| {
                        out.flush();
                        power(zeros)
                    }),
                };
                out.put(&format!("{new}{end}"));
            }
            Before(sign) => {
                out.flush();
                if next.is_some() || next_is_numeric {
                    out.prefix = Some(sign);
                } else {
                    out.put(word);
                }
            }
            After(sign) => {
                if out.value.is_some() {
                    out.prefix = Some(sign);
                    out.flush();
                } else {
                    out.put(word);
                }
            }
            Per | Percent => match out.value.take() {
                Some(value) if this == Percent || next_word == Some("cent") => {
                    out.put(&format!("{}%", value.text()));
                    skip = this == Per;
                }
                value => {
                    out.value = value;
                    out.flush();
                    out.put(word);
                }
            },
            // these mean something only before a number
            And | Times(_) | Point if next.is_none() && !next_is_numeric => {
                out.flush();
                out.put(word);
            }
            And => {
                // dropped after hundreds, thousands and so on
                if !matches!(before, Some(Power(_))) {
                    out.flush();
                    out.put(word);
                }
            }
            Times(count) => match next {
                Some(One(_) | Zero) => {
                    let n = if let Some(One(n)) = next { n } else { 0 };
                    out.push(&n.to_string().repeat(count));
                    skip = true;
                }
                _ => {
                    out.flush();
                    out.put(word);
                }
            },
            Point => {
                if next_is_numeric || matches!(next, Some(One(_) | Ten(_) | Zero)) {
                    out.push(".");
                }
            }
        }
    }
    out.flush();
    out.words
}

fn prepare(text: &str) -> String {
    static HALF: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"\band\s+a\s+half\b"));
    static EDGES: LazyLock<Rules> = LazyLock::new(|| {
        Rules::new(&[
            (r"([a-z])([0-9])", r"\1 \2"),
            (r"([0-9])([a-z])", r"\1 \2"),
            // but no space before what could be a suffix
            (r"([0-9])\s+(st|nd|rd|th|s)\b", r"\1\2"),
        ])
    });
    // "two and a half" is "two point five"
    let mut parts = vec![];
    let mut at = 0;
    while let Some((start, end)) = HALF.find(text, at).and_then(|s| s[0]) {
        if let Some(last) = split(&text[at..start]).last() {
            parts.push(&text[at..start]);
            let number = matches!(kind(Some(last)), Some(One(_) | Ten(_) | Zero | Power(_)));
            parts.push(if number { "point five" } else { "and a half" });
        }
        at = end;
    }
    if split(&text[at..]).next().is_some() {
        parts.push(&text[at..]);
    }
    EDGES.apply(parts.join(" "))
}

fn finish(text: &str) -> String {
    static WITH_CENTS: LazyLock<Pattern> =
        LazyLock::new(|| Pattern::new(r"([€£$])([0-9]+) (?:and )?¢([0-9]{1,2})\b"));
    static CENTS: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"[€£$]0.([0-9]{1,2})\b"));
    static ONES: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"\b1(s?)\b"));
    // "$2 and ¢7" is "$2.07", and "$0.07" is "¢7"
    let text =
        WITH_CENTS.replace_with(text, |group| format!("{}{}.{:0>2}", group(1), group(2), group(3)));
    let text = CENTS.replace_with(&text, |group| format!("¢{}", trim(group(1))));
    ONES.replace(&text, r"one\1").into_owned()
}

pub fn normalize(text: &str) -> String {
    let text = prepare(text);
    let words: Vec<&str> = split(&text).collect();
    finish(&process(&words).join(" "))
}
