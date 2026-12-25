//! Word errors and names in finished texts.

use crate::sets::Lists;
use std::collections::HashSet;
use words::errors::{Edit, WordErrors, align};
use words::normalizer::normalize;

pub struct Score {
    pub errors: WordErrors,
    /// Wrong words and spoken words of every recording.
    pub by_recording: Vec<(usize, usize)>,
    /// None: no name list for this set. False names in it are netted over a recording.
    pub names: Option<words::names::Score>,
}

impl Score {
    /// Percent of the spoken words, with two decimals as in all earlier results.
    pub fn wer(&self) -> f64 {
        crate::util::round(100.0 * self.errors.rate(), 2)
    }

    pub fn words(&self) -> usize {
        self.errors.hits + self.errors.substitutions + self.errors.deletions
    }
}

/// Scores one normalized text per recording.
pub fn score(lists: &Lists, set: &str, refs: &[String], hyps: &[String]) -> Score {
    let mut errors = WordErrors::default();
    let mut by_recording = vec![];
    for (r, h) in refs.iter().zip(hyps) {
        let one = WordErrors::of([(&r[..], &h[..])]);
        by_recording.push((one.total(), one.hits + one.substitutions + one.deletions));
        errors.hits += one.hits;
        errors.substitutions += one.substitutions;
        errors.deletions += one.deletions;
        errors.insertions += one.insertions;
    }
    let [r, h] = [refs, hyps].map(|x| x.iter().map(|t| &t[..]).collect::<Vec<_>>());
    let names = lists.names.score(set, &r, &h, normalize, |w| lists.is_whole(w)).ok();
    Score { errors, by_recording, names }
}

/// How many listed names stand in each phrase without having been said there. Over a whole
/// recording a name put in at one place could be hidden by the same name missed at another.
///
/// The texts have to be normalized. What was said in a phrase is not marked in the references,
/// so it is taken from the word alignment. Words missed between two phrases count for both.
pub fn false_names(reference: &str, phrases: &[String], listed: &HashSet<String>) -> Vec<usize> {
    let r: Vec<&str> = reference.split_whitespace().collect();
    let h: Vec<&str> = phrases.iter().flat_map(|p| p.split_whitespace()).collect();
    // the spoken word that belongs to each written one
    let mut said_at = vec![None; h.len()];
    for p in align(&r, &h) {
        if matches!(p.edit, Edit::Equal | Edit::Substitute) {
            p.hypothesis.zip(p.reference).for_each(|(j, i)| said_at[j] = Some(i));
        }
    }
    let mut start = 0;
    let count = |words: &[&str], name: &str| words.iter().filter(|w| **w == name).count();
    let phrase = |text: &String| {
        let end = start + text.split_whitespace().count();
        let first = said_at[..start].iter().rev().find_map(|x| *x).map_or(0, |i| i + 1);
        let last = said_at[end..].iter().find_map(|x| *x).unwrap_or(r.len());
        let (written, said) = (&h[start..end], &r[first..last]);
        start = end;
        let names: HashSet<&str> =
            written.iter().copied().filter(|w| listed.contains(*w)).collect();
        names.iter().map(|n| count(written, n).saturating_sub(count(said, n))).sum()
    };
    phrases.iter().map(phrase).collect()
}

/// Words written twice in a row more often than the speaker said them twice.
pub fn doubled(refs: &[String], hyps: &[String]) -> usize {
    let pairs = |texts: &[String]| {
        let of = |t: &String| {
            let words: Vec<&str> = t.split_whitespace().collect();
            words.windows(2).filter(|w| w[0] == w[1]).count()
        };
        texts.iter().map(of).sum::<usize>()
    };
    pairs(hyps).saturating_sub(pairs(refs))
}

/// Which spoken words are right, as recording and place.
pub fn right_words(refs: &[String], hyps: &[String]) -> HashSet<(usize, usize)> {
    let mut out = HashSet::new();
    for (n, (r, h)) in refs.iter().zip(hyps).enumerate() {
        let [r, h] = [r, h].map(|t| t.split_whitespace().collect::<Vec<_>>());
        for p in align(&r, &h).into_iter().filter(|p| p.edit == Edit::Equal) {
            out.extend(p.reference.map(|i| (n, i)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|t| t.to_string()).collect()
    }

    fn falses(reference: &str, phrases: &[&str]) -> Vec<usize> {
        let listed = texts(&["niamh", "kasplo"]).into_iter().collect();
        false_names(reference, &texts(phrases), &listed)
    }

    #[test]
    fn a_missed_name_does_not_hide_a_false_one() {
        let said = "i met a leaf on monday and then we saw niamh again";
        assert_eq!(
            falses(said, &["i met a niamh on monday", "and then we saw neve again"]),
            [1, 0]
        );
        assert_eq!(
            falses(said, &["i met a leaf on monday", "and then we saw niamh again"]),
            [0, 0]
        );
        assert_eq!(falses(said, &["", "kasplo i met niamh niamh"]), [0, 2]);
    }

    #[test]
    fn a_name_at_the_edge_of_a_phrase_is_not_false() {
        // it is not known which of the two phrases the spoken name belongs to
        assert_eq!(falses("we met niamh on monday", &["we met niamh", "on monday"]), [0, 0]);
        assert_eq!(falses("we met niamh on monday", &["we met", "niamh monday"]), [0, 0]);
        assert_eq!(falses("", &["niamh"]), [1]);
    }

    #[test]
    fn doubled_and_right_words() {
        let refs = texts(&["very very good day"]);
        assert_eq!(doubled(&refs, &texts(&["very very good good day day"])), 2);
        assert_eq!(doubled(&refs, &texts(&["good"])), 0);
        let right = right_words(&refs, &texts(&["very good night"]));
        assert_eq!(right.len(), 2);
    }
}
