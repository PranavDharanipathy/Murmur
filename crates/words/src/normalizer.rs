//! Whisper's EnglishTextNormalizer (MIT license, OpenAI): text in the form in which word errors
//! are counted, so that spelling variants, punctuation and ways to write numbers don't count.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::numbers;
use crate::pattern::Rules;
use crate::unicode::{is_accent, is_symbol, split, take_apart};

static BEFORE: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(&[
        (r"[<\[][^>\]]*[>\]]", ""), // words between brackets
        (r"\(([^)]+?)\)", ""),      // words between parentheses
        (r"\b(hmm|mm|mhm|mmm|uh|um)\b", ""),
        (r"\s+'", "'"), // a space before an apostrophe
        // common contractions
        (r"\bwon't\b", "will not"),
        (r"\bcan't\b", "can not"),
        (r"\blet's\b", "let us"),
        (r"\bain't\b", "aint"),
        (r"\by'all\b", "you all"),
        (r"\bwanna\b", "want to"),
        (r"\bgotta\b", "got to"),
        (r"\bgonna\b", "going to"),
        (r"\bi'ma\b", "i am going to"),
        (r"\bimma\b", "i am going to"),
        (r"\bwoulda\b", "would have"),
        (r"\bcoulda\b", "could have"),
        (r"\bshoulda\b", "should have"),
        (r"\bma'am\b", "madam"),
        // titles
        (r"\bmr\b", "mister "),
        (r"\bmrs\b", "missus "),
        (r"\bst\b", "saint "),
        (r"\bdr\b", "doctor "),
        (r"\bprof\b", "professor "),
        (r"\bcapt\b", "captain "),
        (r"\bgov\b", "governor "),
        (r"\bald\b", "alderman "),
        (r"\bgen\b", "general "),
        (r"\bsen\b", "senator "),
        (r"\brep\b", "representative "),
        (r"\bpres\b", "president "),
        (r"\brev\b", "reverend "),
        (r"\bhon\b", "honorable "),
        (r"\basst\b", "assistant "),
        (r"\bassoc\b", "associate "),
        (r"\blt\b", "lieutenant "),
        (r"\bcol\b", "colonel "),
        (r"\bjr\b", "junior "),
        (r"\bsr\b", "senior "),
        (r"\besq\b", "esquire "),
        // perfect tenses
        (r"'d been\b", " had been"),
        (r"'s been\b", " has been"),
        (r"'d gone\b", " had gone"),
        (r"'s gone\b", " has gone"),
        (r"'d done\b", " had done"),
        (r"'s got\b", " has got"),
        // general contractions
        (r"n't\b", " not"),
        (r"'re\b", " are"),
        (r"'s\b", " is"),
        (r"'d\b", " would"),
        (r"'ll\b", " will"),
        (r"'t\b", " not"),
        (r"'ve\b", " have"),
        (r"'m\b", " am"),
        (r"(\d),(\d)", r"\1\2"),   // commas between digits
        (r"\.([^0-9]|$)", r" \1"), // periods not followed by numbers
    ])
});

static AFTER: LazyLock<Rules> = LazyLock::new(|| {
    Rules::new(&[
        // signs that don't belong to a number
        (r"[.$¢€£]([^0-9])", r" \1"),
        (r"([^0-9])%", r"\1 "),
        (r"\s+", " "),
    ])
});

/// British to American spelling.
static SPELLING: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/english.json")).expect("a table of spellings")
});

/// Letters that Unicode does not take apart. The text is in lower case by now, but some
/// characters give capitals when they are taken apart.
fn plain_letters(c: char) -> Option<&'static str> {
    Some(match c {
        'œ' => "oe",
        'Œ' => "OE",
        'ø' => "o",
        'Ø' => "O",
        'æ' => "ae",
        'Æ' => "AE",
        'ß' => "ss",
        'ẞ' => "SS",
        'đ' | 'ð' => "d",
        'Đ' | 'Ð' => "D",
        'þ' | 'Þ' => "th",
        'ł' => "l",
        'Ł' => "L",
        _ => return None,
    })
}

/// Drops accents and puts a space for every other mark, except the signs of numbers.
fn remove_symbols(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in take_apart(text).chars() {
        if ".%$¢€£".contains(c) {
            out.push(c);
        } else if let Some(letters) = plain_letters(c) {
            out.push_str(letters);
        } else if is_symbol(c) {
            if !is_accent(c) {
                out.push(' ');
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn normalize(text: &str) -> String {
    let text = remove_symbols(&BEFORE.apply(text.to_lowercase()));
    let text = numbers::normalize(&text);
    let words: Vec<&str> =
        split(&text).map(|w| SPELLING.get(w).map_or(w, String::as_str)).collect();
    AFTER.apply(words.join(" "))
}
