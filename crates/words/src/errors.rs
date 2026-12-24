//! Word errors: the cheapest way to turn what was said into what was written.
//!
//! Often several ways are equally cheap but count differently: one word put in and one left out,
//! or two wrong words. The choice here is that of rapidfuzz, so the counts are those of jiwer.
//! For texts of thousands of words rapidfuzz works in parts and may choose another way.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Equal,
    Substitute,
    Delete,
    Insert,
}

/// A run of words with the same edit. One of the ranges is empty for `Delete` and `Insert`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub edit: Edit,
    pub reference: Range<usize>,
    pub hypothesis: Range<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordErrors {
    pub hits: usize,
    pub substitutions: usize,
    pub deletions: usize,
    pub insertions: usize,
}

impl WordErrors {
    pub fn count(pieces: &[Piece]) -> WordErrors {
        let mut out = WordErrors::default();
        for p in pieces {
            match p.edit {
                Edit::Equal => out.hits += p.reference.len(),
                Edit::Substitute => out.substitutions += p.reference.len(),
                Edit::Delete => out.deletions += p.reference.len(),
                Edit::Insert => out.insertions += p.hypothesis.len(),
            }
        }
        out
    }

    /// Of many texts together. Words are what is left between white space.
    pub fn of<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> WordErrors {
        let mut out = WordErrors::default();
        for (reference, hypothesis) in pairs {
            let words = |text| crate::unicode::split(text).collect::<Vec<_>>();
            let one = WordErrors::count(&align(&words(reference), &words(hypothesis)));
            out.hits += one.hits;
            out.substitutions += one.substitutions;
            out.deletions += one.deletions;
            out.insertions += one.insertions;
        }
        out
    }

    pub fn total(&self) -> usize {
        self.substitutions + self.deletions + self.insertions
    }

    /// Errors per reference word. Without reference words, the number of inserted words, as jiwer
    /// has it.
    pub fn rate(&self) -> f64 {
        let words = self.hits + self.substitutions + self.deletions;
        self.total() as f64 / words.max(1) as f64
    }
}

/// The edits from reference to hypothesis, in order.
pub fn align<T: PartialEq>(reference: &[T], hypothesis: &[T]) -> Vec<Piece> {
    let same = |(a, b): &(&T, &T)| a == b;
    let head = reference.iter().zip(hypothesis).take_while(same).count();
    let (a, b) = (&reference[head..], &hypothesis[head..]);
    let tail = a.iter().rev().zip(b.iter().rev()).take_while(same).count();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);

    // change[j][i]: how the distance grows with the i-th reference word, after j other words
    let width = a.len();
    let mut change = vec![1i8; width * (b.len() + 1)];
    let mut row: Vec<usize> = (0..=width).collect();
    for (j, word) in b.iter().enumerate() {
        let mut corner = row[0];
        row[0] = j + 1;
        for i in 0..width {
            let swapped = corner + usize::from(a[i] != *word);
            corner = row[i + 1];
            row[i + 1] = swapped.min(corner + 1).min(row[i] + 1);
            change[(j + 1) * width + i] = (row[i + 1] as isize - row[i] as isize) as i8;
        }
    }

    let mut edits = vec![Edit::Equal; tail];
    let (mut i, mut j) = (a.len(), b.len());
    while i > 0 && j > 0 {
        if change[j * width + i - 1] == 1 {
            i -= 1;
            edits.push(Edit::Delete);
            continue;
        }
        j -= 1;
        if j > 0 && change[j * width + i - 1] == -1 {
            edits.push(Edit::Insert);
            continue;
        }
        i -= 1;
        edits.push(if a[i] == b[j] { Edit::Equal } else { Edit::Substitute });
    }
    edits.extend(std::iter::repeat_n(Edit::Delete, i));
    edits.extend(std::iter::repeat_n(Edit::Insert, j));
    edits.extend(std::iter::repeat_n(Edit::Equal, head));

    let mut pieces: Vec<Piece> = vec![];
    let (mut i, mut j) = (0, 0);
    for edit in edits.into_iter().rev() {
        if pieces.last().is_none_or(|p| p.edit != edit) {
            pieces.push(Piece { edit, reference: i..i, hypothesis: j..j });
        }
        i += usize::from(edit != Edit::Insert);
        j += usize::from(edit != Edit::Delete);
        let piece = pieces.last_mut().unwrap();
        piece.reference.end = i;
        piece.hypothesis.end = j;
    }
    pieces
}

/// Places of the reference and hypothesis words that are the same word.
pub fn equal_words(pieces: &[Piece]) -> Vec<(usize, usize)> {
    let equal = pieces.iter().filter(|p| p.edit == Edit::Equal);
    equal.flat_map(|p| p.reference.clone().zip(p.hypothesis.clone())).collect()
}
