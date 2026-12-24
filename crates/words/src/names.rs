//! Names and rare words: the lists of expected names, and separate scores for them.
//!
//! A name counts as right only if it is spelled exactly as in the reference, at the right
//! place. A name from the list that nobody said counts as a false name. The list given to an
//! engine always contains decoys that never occur, as a real contact list would.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use serde_json::Value;

use crate::errors::{align, equal_words};
use crate::unicode::{is_letter, split};

/// The contents of names.json and rare_words.json.
pub struct NameLists {
    names: Value,
    rare: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Score {
    pub names_right: usize,
    pub names_total: usize,
    pub names_false: usize,
    pub rare_right: usize,
    pub rare_total: usize,
    /// In alphabetical order.
    pub names_missed: Vec<String>,
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|v| v.as_str().map(String::from)).collect()
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + &chars.as_str().to_lowercase()
}

impl NameLists {
    /// Reads the lists from the folder that has both files.
    pub fn open(folder: &Path) -> Result<NameLists, String> {
        let load = |file: &str| {
            let path = folder.join(file);
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))
        };
        Ok(NameLists { names: load("names.json")?, rare: load("rare_words.json")? })
    }

    /// Names that occur in a set: tuning, final and so on, or names-tuning or names-final.
    pub fn spoken(&self, dataset: &str) -> Result<Vec<String>, String> {
        let names = if let Some(part) = dataset.strip_prefix("names-") {
            let rows = self.names[part].as_array();
            rows.and_then(|rows| rows.iter().map(|r| r[0].as_str().map(String::from)).collect())
        } else {
            self.rare[dataset].as_str().map(|text| split(text).map(capitalize).collect())
        };
        names.ok_or_else(|| format!("no names for the set {dataset}"))
    }

    fn decoys(&self) -> Result<Vec<String>, String> {
        strings(&self.names["decoys"]).ok_or_else(|| "names.json has no decoys".to_string())
    }

    /// The names of a set and the decoys, in alphabetical order.
    pub fn expected(&self, dataset: &str) -> Result<Vec<String>, String> {
        let names: BTreeSet<String> =
            self.spoken(dataset)?.into_iter().chain(self.decoys()?).collect();
        Ok(names.into_iter().collect())
    }

    /// Pronunciations for the expected names that have one.
    pub fn pronunciations(&self, dataset: &str) -> Result<Vec<(String, Vec<String>)>, String> {
        let said = |name: String| {
            let ways = match self.names["said"].get(&name)? {
                Value::String(way) => vec![way.clone()],
                ways => strings(ways)?,
            };
            Some((name, ways))
        };
        Ok(self.expected(dataset)?.into_iter().filter_map(said).collect())
    }

    /// Scores normalized texts. `norm` normalizes a name in the same way, and `is_whole` tells
    /// whether Whisper's tokenizer keeps a word in one piece (see `names_step::whole_words`).
    pub fn score(
        &self,
        dataset: &str,
        refs: &[&str],
        hyps: &[&str],
        norm: impl Fn(&str) -> String,
        is_whole: impl Fn(&str) -> bool,
    ) -> Result<Score, String> {
        let names: HashSet<String> = self.spoken(dataset)?.iter().map(|n| norm(n)).collect();
        let mut listed = names.clone();
        listed.extend(self.decoys()?.iter().map(|n| norm(n)));
        let rare = rare_words(refs, &names, is_whole);
        let mut score = Score::default();
        for (reference, hypothesis) in refs.iter().zip(hyps) {
            let r: Vec<&str> = split(reference).collect();
            let h: Vec<&str> = split(hypothesis).collect();
            let right: HashSet<usize> =
                equal_words(&align(&r, &h)).into_iter().map(|(i, _)| i).collect();
            for (i, &word) in r.iter().enumerate() {
                let is_right = right.contains(&i);
                if names.contains(word) {
                    score.names_total += 1;
                    score.names_right += usize::from(is_right);
                    if !is_right {
                        score.names_missed.push(word.to_string());
                    }
                }
                if rare.contains(word) {
                    score.rare_total += 1;
                    score.rare_right += usize::from(is_right);
                }
            }
            for name in &listed {
                let count = |words: &[&str]| words.iter().filter(|w| *w == name).count();
                score.names_false += count(&h).saturating_sub(count(&r));
            }
        }
        score.names_missed.sort();
        Ok(score)
    }
}

/// Words that Whisper's tokenizer has to split, apart from names.
pub fn rare_words<'a>(
    refs: &[&'a str],
    names: &HashSet<String>,
    is_whole: impl Fn(&str) -> bool,
) -> HashSet<&'a str> {
    let words: HashSet<&str> = refs.iter().flat_map(|r| split(r)).collect();
    let rare = |w: &&str| w.chars().all(is_letter) && !names.contains(*w) && !is_whole(w);
    words.into_iter().filter(rare).collect()
}
