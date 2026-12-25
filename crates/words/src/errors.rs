//! Word errors: the cheapest way to turn what was said into what was written.
//!
//! Often several ways are equally cheap but count differently: one word put in and one left out,
//! or two wrong words. The choice here is that of rapidfuzz, so the counts are those of jiwer.
//! For texts of thousands of words rapidfuzz first cuts the task in two, which may lead to another
//! way; `align` cuts at the same places.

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
    let mut edits = vec![];
    add_edits(reference, hypothesis, usize::MAX, &mut edits);
    let mut pieces: Vec<Piece> = vec![];
    let (mut i, mut j) = (0, 0);
    for edit in edits {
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

/// Rapidfuzz cuts a task in two if its table would take more bytes than this.
const TABLE: usize = 1 << 20;

/// `most` is a distance that the two are known not to exceed.
fn add_edits<T: PartialEq>(a: &[T], b: &[T], most: usize, edits: &mut Vec<Edit>) {
    let same = |(a, b): &(&T, &T)| a == b;
    let head = a.iter().zip(b).take_while(same).count();
    let (a, b) = (&a[head..], &b[head..]);
    let tail = a.iter().rev().zip(b.iter().rev()).take_while(same).count();
    let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
    edits.extend(std::iter::repeat_n(Edit::Equal, head));
    let most = most.min(a.len().max(b.len()));
    let band = a.len().min(2 * most + 1);
    if 2 * band * b.len() / 8 < TABLE || a.len() < 65 || b.len() < 10 {
        add_table_edits(a, b, edits);
    } else {
        let middle = b.len() / 2;
        let (left, right) = b.split_at(middle);
        let before = distances(a.iter(), left.iter(), a.len());
        let mut after = distances(a.iter().rev(), right.iter().rev(), a.len());
        after.reverse();
        // the first of the cheapest places to cut
        let cost = |&i: &usize| before[i] + after[i];
        let cut = (0..=a.len()).min_by_key(cost).unwrap();
        add_edits(&a[..cut], left, before[cut], edits);
        add_edits(&a[cut..], right, after[cut], edits);
    }
    edits.extend(std::iter::repeat_n(Edit::Equal, tail));
}

/// The distances of all beginnings of `a` to the whole of `b`.
fn distances<'a, T: PartialEq + 'a>(
    a: impl Iterator<Item = &'a T> + Clone,
    b: impl Iterator<Item = &'a T>,
    width: usize,
) -> Vec<usize> {
    let mut row: Vec<usize> = (0..=width).collect();
    for (j, word) in b.enumerate() {
        let mut corner = row[0];
        row[0] = j + 1;
        for (i, x) in a.clone().enumerate() {
            let swapped = corner + usize::from(x != word);
            corner = row[i + 1];
            row[i + 1] = swapped.min(corner + 1).min(row[i] + 1);
        }
    }
    row
}

fn add_table_edits<T: PartialEq>(a: &[T], b: &[T], out: &mut Vec<Edit>) {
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

    let mut edits = vec![];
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
    out.extend(edits.into_iter().rev());
}

/// Places of the reference and hypothesis words that are the same word.
pub fn equal_words(pieces: &[Piece]) -> Vec<(usize, usize)> {
    let equal = pieces.iter().filter(|p| p.edit == Edit::Equal);
    equal.flat_map(|p| p.reference.clone().zip(p.hypothesis.clone())).collect()
}
