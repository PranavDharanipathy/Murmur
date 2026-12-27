//! Drafts of long phrases: where to cut the sound, and how to line up word pieces.
//!
//! A long phrase is cut at quiet moments. The decoder writes all parts side by side, and then
//! checks them while hearing the whole phrase. Nothing here changes the final text, only how
//! soon it is there.

use crate::gpu::{Error, Result};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// What the engine must know about word pieces: which ones differ only in capitals and spaces.
pub struct Pieces {
    same: Vec<u32>,
    small: Vec<u32>,
    kind: Vec<u8>,
    /// In small letters, with spaces.
    spoken: Vec<String>,
}

/// Short answers. A wrongly dropped one can change what a person said, so the guard against
/// made-up words is gentler with them.
const REPLIES: [&str; 13] = [
    "yes", "yeah", "yep", "yup", "ok", "okay", "no", "nope", "not", "never", "sure", "right", "don",
];
/// Nobody says more words in a second for long.
const FASTEST: f32 = 6.0;

/// What a check taught about a draft: the two pieces before, the one in the draft, and what the
/// model wants in its place.
pub type Lesson = ([u32; 2], u32, Vec<u32>);

const LETTERS: u8 = 1;
const WORD: u8 = 2; // letters or digits
const STOP: u8 = 4; // ends a sentence
const ALWAYS_BIG: u8 = 8; // "I"

impl Pieces {
    /// Reads the vocabulary of a tokenizer.json.
    pub fn load(path: &Path, count: usize) -> Result<Pieces> {
        let say = |e: String| Error(format!("{}: {e}", path.display()));
        let text = std::fs::read(path).map_err(|e| say(e.to_string()))?;
        let all: Value = serde_json::from_slice(&text).map_err(|e| say(e.to_string()))?;
        let mut names = vec![String::new(); count];
        for (name, id) in all["model"]["vocab"].as_object().into_iter().flatten() {
            if let Some(n) = id.as_u64().and_then(|i| names.get_mut(i as usize)) {
                n.clone_from(name);
            }
        }
        if names.iter().all(|n| n.is_empty()) {
            return Err(say("no vocabulary".into()));
        }
        Ok(Pieces::new(&names))
    }

    /// `names` as in the vocabulary, where the sign ▁ is a space.
    pub fn new(names: &[String]) -> Pieces {
        let ids: HashMap<&str, u32> =
            names.iter().enumerate().map(|(i, n)| (&**n, i as u32)).collect();
        let mut first = HashMap::new();
        let (mut same, mut small, mut kind) = (vec![], vec![], vec![]);
        for (i, name) in names.iter().enumerate() {
            let i = i as u32;
            let plain = name.replace('▁', "").to_lowercase();
            let key = if plain.is_empty() { name.clone() } else { plain };
            same.push(*first.entry(key).or_insert(i));
            small.push(ids.get(&*name.to_lowercase()).copied().unwrap_or(i));
            let bare = name.trim_start_matches('▁');
            let kinds = [
                (LETTERS, bare.contains(char::is_alphabetic)),
                (WORD, bare.contains(char::is_alphanumeric)),
                (STOP, bare.ends_with(['.', '!', '?'])),
                (ALWAYS_BIG, bare == "I" || bare.starts_with("I'")),
            ];
            kind.push(kinds.iter().filter(|k| k.1).map(|k| k.0).sum());
        }
        let spoken = names.iter().map(|n| n.replace('▁', " ").to_lowercase()).collect();
        Pieces { same, small, kind, spoken }
    }

    /// Whether taking one piece for the other after `before` only changes capitals, or one mark
    /// between words into another. A mark for a word is not enough, and neither is a mark after a
    /// digit, because it may be a part of the number.
    pub fn same_words(&self, before: Option<u32>, a: u32, b: u32) -> bool {
        let (Some(a), Some(b)) = (self.spoken.get(a as usize), self.spoken.get(b as usize)) else {
            return false;
        };
        let mark = |x: &str| matches!(x, "," | "." | "?" | "!" | ";" | ":");
        let before = before.and_then(|id| self.spoken.get(id as usize));
        let number = before.is_some_and(|x| x.ends_with(char::is_numeric));
        a == b || !number && mark(a) && mark(b)
    }

    /// Whether a short answer such as "yes" or "no" is among the words.
    pub fn replies(&self, ids: &[u32]) -> bool {
        let text: String =
            ids.iter().filter_map(|&i| self.spoken.get(i as usize)).map(String::as_str).collect();
        text.split(|c: char| !c.is_alphabetic()).any(|w| REPLIES.contains(&w))
    }

    /// Whether a draft is no use: the same pieces four times in a row, or too many words.
    pub fn runs_away(&self, ids: &[u32], seconds: f32) -> bool {
        let same = |a: &u32, b: &u32| self.same(*a) == self.same(*b);
        let again = |size: usize| {
            let mut run = 0;
            ids.iter().zip(&ids[size.min(ids.len())..]).any(|(a, b)| {
                run = if same(a, b) { run + 1 } else { 0 };
                run >= 3 * size
            })
        };
        let begins = |&&i: &&u32| self.spoken.get(i as usize).is_some_and(|w| w.starts_with(' '));
        let words = ids.iter().filter(begins).count();
        words > 3 && words as f32 > FASTEST * seconds || (1..=16).any(again)
    }

    fn same(&self, id: u32) -> u32 {
        self.same.get(id as usize).copied().unwrap_or(id)
    }

    fn is(&self, id: u32, kind: u8) -> bool {
        self.kind.get(id as usize).is_some_and(|k| k & kind != 0)
    }

    /// Where a part starts to repeat itself, or its length. Parts do not know where to stop,
    /// because their sentence goes on elsewhere, and then they repeat.
    pub fn repeats_at(&self, ids: &[u32]) -> usize {
        let mut pairs = HashSet::new();
        for (j, two) in ids.windows(2).enumerate() {
            let pair = (self.same(two[0]), self.same(two[1]));
            if pair.0 == pair.1 {
                return j + 1;
            }
            let letters = self.is(two[0], LETTERS) || self.is(two[1], LETTERS);
            if !pairs.insert(pair) && letters {
                return j;
            }
        }
        ids.len()
    }

    /// The parts as one text, with small letters where a sentence goes on. Neighbours hear a
    /// little of the same sound, so what both wrote is kept once.
    pub fn join(&self, parts: &[&[u32]]) -> Vec<u32> {
        self.join_from(parts).0
    }

    /// The same, and the part that each piece came from.
    pub fn join_from(&self, parts: &[&[u32]]) -> (Vec<u32>, Vec<usize>) {
        let (mut out, mut from): (Vec<u32>, Vec<usize>) = (vec![], vec![]);
        for (i, part) in parts.iter().enumerate() {
            let Some(&first) = part.first() else { continue };
            let (keep, skip) = self.overlap(&out, part);
            out.truncate(keep);
            from.truncate(keep);
            if skip > 0 {
                out.extend(&part[skip..]);
                from.resize(out.len(), i);
                continue;
            }
            let goes_on = out.last().is_some_and(|&l| !self.is(l, STOP));
            let lower = goes_on && !self.is(first, ALWAYS_BIG);
            out.push(if lower { self.small[first as usize] } else { first });
            out.extend(&part[1..]);
            from.resize(out.len(), i);
        }
        (out, from)
    }

    /// How much to keep of `a` and to skip of `b`, where the end of one is the start of the other.
    fn overlap(&self, a: &[u32], b: &[u32]) -> (usize, usize) {
        const FAR: usize = 8;
        let (mut best, mut found) = (1, (a.len(), 0)); // one word is only enough at the very seam
        for i in a.len().saturating_sub(FAR)..a.len() {
            for j in 0..b.len().min(FAR) {
                let pairs = a[i..].iter().zip(&b[j..]);
                let run = pairs.take_while(|(x, y)| self.same(**x) == self.same(**y)).count();
                let word = a[i..i + run].iter().any(|&x| self.is(x, WORD));
                // Pieces that would be lost: after the run in one, before it in the other
                let lost = (a.len() - i - run) + j;
                if word && 2 * run > best + lost {
                    (best, found) = (2 * run - lost, (i + run, j + run));
                }
            }
        }
        found
    }

    /// Where the draft may go on after what was just written, the likeliest places first.
    /// `near` is where it stopped to agree.
    pub fn meet(&self, guess: &[u32], near: usize, out: &[u32]) -> Vec<usize> {
        const BACK: usize = 6;
        const FAR: usize = 14;
        const MOST: usize = 4;
        let at_most = guess.len();
        let agree = |j: usize| self.agree(&guess[..j], out, 3);
        let window = near.saturating_sub(BACK)..(near + FAR).min(at_most) + 1;
        let mut places: Vec<(usize, usize, usize)> = window
            .filter(|&j| j < at_most)
            .map(|j| (3 - agree(j), j.abs_diff(near), j))
            .filter(|&(misses, _, _)| misses < 3)
            .collect();
        places.sort();
        let mut out: Vec<usize> = places.into_iter().map(|p| p.2).collect();
        // The new piece was put in before the draft's, or stands for it, or for two
        for j in [near, near + 1, near + 2] {
            if j < at_most && !out.contains(&j) {
                out.push(j);
            }
        }
        out.truncate(MOST);
        out
    }

    /// What the parts wrote after the same pieces as the last ones of `out`: other ways to go on,
    /// at most `most`, the longest agreement first. The joined draft may have lost them. Those that
    /// start like one of `begun` are left out.
    pub fn parts_after<'a>(
        &self,
        parts: &[&'a [u32]],
        out: &[u32],
        begun: &[&[u32]],
        most: usize,
    ) -> Vec<&'a [u32]> {
        const AGREE: usize = 5;
        const START: usize = 4;
        let mut found: Vec<(usize, usize, &[u32])> = vec![];
        for (i, part) in parts.iter().enumerate() {
            for j in 1..part.len() {
                let agree = self.agree(&part[..j], out, AGREE);
                if part[j - agree..j].iter().any(|&x| self.is(x, WORD)) {
                    found.push((agree, i, &part[j..]));
                }
            }
        }
        // Of equal ones the later part, because the text has passed the earlier ones
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let mut ways: Vec<&[u32]> = vec![];
        for (_, _, way) in found {
            let start = &way[..way.len().min(START)];
            if ways.len() < most && !begun.iter().chain(&ways).any(|w| w.starts_with(start)) {
                ways.push(way);
            }
        }
        ways
    }

    /// The place in the draft after the last pieces of `out`, when these did not come from it.
    pub fn again(&self, guess: &[u32], near: usize, out: &[u32]) -> usize {
        const BACK: usize = 6;
        const FAR: usize = 30;
        let window = near.saturating_sub(BACK).max(1)..(near + FAR).min(guess.len()) + 1;
        let agree = |j: usize| self.agree(&guess[..j], out, 4);
        let best = window.map(|j| (agree(j), Reverse(j.abs_diff(near)), j)).max();
        best.filter(|b| b.0 >= 2).map_or(near, |b| b.2)
    }

    /// How many of the last pieces are the same, at most `most`.
    fn agree(&self, a: &[u32], b: &[u32], most: usize) -> usize {
        let pairs = a.iter().rev().zip(b.iter().rev()).take(most);
        pairs.take_while(|(a, b)| self.same(**a) == self.same(**b)).count()
    }

    /// Corrects the draft after a check. `best[i]` is what the model would write in place of
    /// `trial[i]`, and `trial` stands in the draft at `at`. Where the two disagree after they
    /// agreed for a while, the model is most likely right, though it read a wrong piece before.
    /// Returns what was changed.
    pub fn repair(
        &self,
        guess: &mut Vec<u32>,
        at: usize,
        best: &[u32],
        good: usize,
        end: u32,
    ) -> Vec<Lesson> {
        let trial = guess[at..].to_vec();
        let mut lessons = vec![];
        let mut out = vec![];
        for (i, &ours) in trial.iter().enumerate() {
            let Some(&theirs) = best.get(i).filter(|&&b| b != end) else {
                out.extend(&trial[i..]);
                break;
            };
            let sure = i > good + 2 && (1..=2).all(|k| trial[i - k] == best[i - k]);
            if ours == theirs || !sure {
                out.push(ours);
                continue;
            }
            let from = out.len();
            if trial.get(i + 1) == Some(&theirs) {
                // left out
            } else {
                out.push(theirs);
                if !self.is(theirs, WORD) && self.is(ours, WORD) {
                    out.push(ours); // a comma goes before the word, not in its place
                }
            }
            lessons.push(([trial[i - 2], trial[i - 1]], ours, out[from..].to_vec()));
        }
        guess.truncate(at);
        guess.extend(out);
        lessons
    }

    /// Makes the same corrections in a draft that was joined again from longer parts.
    pub fn remember(&self, guess: &mut Vec<u32>, lessons: &[Lesson]) {
        for (before, ours, theirs) in lessons {
            let same = |w: &[u32]| w[..2] == before[..] && w[2] == *ours;
            if let Some(at) = guess.windows(3).position(same) {
                guess.splice(at + 2..at + 3, theirs.iter().copied());
            }
        }
    }
}

/// Where to cut a phrase into `count` parts: the quietest moments near even cuts, in samples.
pub fn quiet_cuts(audio: &[f32], count: usize) -> Vec<usize> {
    const STEP: usize = 160; // loudness of every 10 ms
    const LONG: usize = 10; // looked at in windows of 100 ms
    let power: Vec<f32> =
        audio.as_chunks::<STEP>().0.iter().map(|c| c.iter().map(|x| x * x).sum()).collect();
    if power.len() < LONG {
        return vec![];
    }
    let loud: Vec<f32> = power.windows(LONG).map(|w| w.iter().sum()).collect();
    let even = power.len() as f32 / count as f32;
    (1..count)
        .filter_map(|k| {
            let (middle, reach) = (k as f32 * even, 0.35 * even);
            let a = (middle - reach).max(0.0) as usize;
            let b = ((middle + reach) as usize).min(loud.len());
            let quiet = (a..b).min_by(|&i, &j| loud[i].total_cmp(&loud[j]))?;
            Some((quiet + LONG / 2) * STEP)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces() -> Pieces {
        let names = ["", "▁", "▁The", "▁the", "▁cat", "▁sat", ".", ",", "▁I", "the", "▁on"];
        Pieces::new(&names.map(String::from))
    }

    #[test]
    fn only_marks_and_capitals_leave_the_words_alone() {
        let names = ["▁the", "▁The", ",", ".", "▁cat", "the", "5", "'", "▁", "?"];
        let p = Pieces::new(&names.map(String::from));
        let same = |a: u32, b: u32| {
            assert_eq!(p.same_words(Some(4), a, b), p.same_words(Some(4), b, a));
            p.same_words(Some(4), a, b)
        };
        assert!(same(0, 1) && same(2, 3) && same(3, 9));
        // a mark for a word, another word, a word's middle, a digit, a sign inside a word, no text
        assert!(!same(2, 4) && !same(0, 4) && !same(0, 5) && !same(3, 6) && !same(2, 7));
        assert!(!same(2, 8) && !same(2, 99));
        // 1,500 is not 1.500
        assert!(!p.same_words(Some(6), 2, 3) && p.same_words(None, 2, 3));
    }

    #[test]
    fn parts_are_cut_where_they_repeat() {
        let p = pieces();
        assert_eq!(p.repeats_at(&[2, 4, 5, 6]), 4);
        assert_eq!(p.repeats_at(&[2, 4, 4]), 2);
        assert_eq!(p.repeats_at(&[2, 4, 5, 3, 4]), 3);
        assert_eq!(p.repeats_at(&[]), 0);
    }

    #[test]
    fn parts_join_with_small_letters() {
        let p = pieces();
        assert_eq!(p.join(&[&[2, 4], &[], &[2, 5, 6], &[2]]), [2, 4, 3, 5, 6, 2]);
        assert_eq!(p.join(&[&[4], &[8, 5]]), [4, 8, 5]);
        let (_, from) = p.join_from(&[&[2, 4, 5, 10], &[], &[5, 10, 3, 6], &[4]]);
        assert_eq!(from, [0, 0, 0, 0, 2, 2, 3]);
        assert!(p.join(&[]).is_empty());
    }

    #[test]
    fn parts_join_where_they_overlap() {
        let p = pieces();
        assert_eq!(p.join(&[&[2, 4, 5, 10], &[5, 10, 3, 6]]), [2, 4, 5, 10, 3, 6]);
        // Half a word at the seam is lost on both sides
        assert_eq!(p.join(&[&[2, 4, 5, 9], &[1, 4, 5, 6]]), [2, 4, 5, 6]);
        assert_eq!(p.join(&[&[4, 6], &[5, 6]]), [4, 6, 5, 6]); // a stop alone says nothing
    }

    #[test]
    fn drafts_are_found_again() {
        let p = pieces();
        let guess = [3, 4, 5, 10, 3, 4, 6];
        assert_eq!(p.meet(&guess, 0, &[2])[0], 1);
        assert_eq!(p.meet(&guess, 4, &[10, 2])[0], 5);
        assert_eq!(p.meet(&guess, 2, &[8]), [2, 3, 4]); // nowhere near
        assert!(p.meet(&[], 0, &[8]).is_empty());
        assert!(p.meet(&guess, 40, &[8]).is_empty());
    }

    #[test]
    fn parts_offer_what_the_draft_has_lost() {
        let p = pieces();
        let parts: [&[u32]; 3] = [&[3, 4, 5, 6], &[8, 5, 10, 3], &[5, 7, 3]];
        // after "cat sat": the first part agrees longest, then the last one with "sat"
        assert_eq!(p.parts_after(&parts, &[2, 4, 5], &[], 5), [&[6][..], &[7, 3], &[10, 3]]);
        assert_eq!(p.parts_after(&parts, &[2, 4, 5], &[&[6, 8]], 1), [&[7, 3]]);
        // a comma alone says nothing
        assert!(p.parts_after(&parts, &[8, 7], &[], 5).is_empty());
        assert!(p.parts_after(&parts, &[], &[], 5).is_empty());
        let guess = [2, 4, 5, 10, 3, 4, 6];
        assert_eq!(p.again(&guess, 1, &[10, 2, 4]), 6);
        assert_eq!(p.again(&guess, 1, &[8, 8]), 1);
        assert_eq!(p.again(&[], 0, &[4]), 0);
    }

    #[test]
    fn checks_repair_the_rest_of_a_draft() {
        let p = pieces();
        let repaired = |best: &[u32], good| {
            let mut guess = vec![5, 3, 4, 5, 10, 3, 4, 6];
            p.repair(&mut guess, 1, best, good, 99);
            guess
        };
        // Agrees, then has another word, or a comma
        assert_eq!(repaired(&[8, 4, 5, 10, 2, 4, 6], 0), [5, 3, 4, 5, 10, 2, 4, 6]);
        assert_eq!(repaired(&[8, 4, 5, 7, 3, 4, 6], 0), [5, 3, 4, 5, 7, 10, 3, 4, 6]);
        // A piece too many, answers that prove nothing, and an end that came too soon
        assert_eq!(repaired(&[8, 4, 5, 3, 3, 4, 6], 0), [5, 3, 4, 5, 3, 4, 6]);
        assert_eq!(repaired(&[8, 8, 8, 8, 8, 8, 8], 0), [5, 3, 4, 5, 10, 3, 4, 6]);
        assert_eq!(repaired(&[8, 4, 5, 99], 0), [5, 3, 4, 5, 10, 3, 4, 6]);
    }

    #[test]
    fn corrections_are_made_again_in_a_newer_draft() {
        let p = pieces();
        let mut guess = vec![5, 3, 4, 5, 10, 3, 4, 6];
        let lessons = p.repair(&mut guess, 1, &[8, 4, 5, 10, 2, 4, 6], 0, 99);
        assert_eq!(lessons, [([5, 10], 3, vec![2])]);
        let mut newer = vec![4, 5, 10, 3, 4, 6, 8];
        p.remember(&mut newer, &lessons);
        assert_eq!(newer, [4, 5, 10, 2, 4, 6, 8]);
        p.remember(&mut newer, &lessons); // nothing left to correct
        assert_eq!(newer, [4, 5, 10, 2, 4, 6, 8]);
        let mut short = vec![5, 10];
        p.remember(&mut short, &lessons);
        assert_eq!(short, [5, 10]);
    }

    #[test]
    fn cuts_fall_into_silence() {
        let mut audio = vec![0.5; 48000];
        audio[15000..18000].fill(0.0);
        let cuts = quiet_cuts(&audio, 2);
        assert!(cuts.len() == 1 && (15000..18000).contains(&cuts[0]), "{cuts:?}");
        assert!(quiet_cuts(&[0.0; 100], 3).is_empty());
        assert_eq!(quiet_cuts(&[f32::NAN; 32000], 2).len(), 1);
    }

    #[test]
    fn knows_short_answers_and_runaway_drafts() {
        let names = ["▁Yes", ",", "▁yes", "▁yester", "day", "▁don", "'", "t", "▁I", "▁go"];
        let p = Pieces::new(&names.map(String::from));
        assert!(p.replies(&[0, 1]) && p.replies(&[8, 5, 6, 7]));
        assert!(!p.replies(&[3, 4]) && !p.replies(&[]) && !p.replies(&[99]));
        // the same four times in a row, however it is written; three times is speech
        assert!(p.runs_away(&[8, 0, 1, 2, 1, 2, 1, 0, 1], 9.0));
        assert!(!p.runs_away(&[8, 0, 1, 2, 1, 2, 1, 9], 9.0));
        // too many words for the time
        let quick = [8, 9, 0, 3, 5, 8, 9];
        assert!(p.runs_away(&quick, 1.0) && !p.runs_away(&quick, 2.0));
        assert!(!p.runs_away(&[8, 9, 0], 0.1) && !p.runs_away(&[], 0.0));
    }
}
