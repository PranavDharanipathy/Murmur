//! Scores the texts in result files again, also those of the Python version, and compares the
//! scores with the saved ones.

use crate::score::{Score, doubled, score};
use crate::sets::{Lists, Set};
use crate::stats::{largest, median, percentile};
use crate::util::{Fallible, round};
use serde_json::{Value, json};
use std::fmt::Write;
use words::normalizer::normalize;

fn strings(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|x| x.as_str().map(String::from)).collect()
}

fn normal(texts: &[String]) -> Vec<String> {
    texts.iter().map(|t| normalize(t)).collect()
}

/// What was compared, and every difference.
#[derive(Default)]
pub struct Checked {
    pub rows: usize,
    pub scores: usize,
    pub differences: Vec<String>,
    pub skipped: Vec<String>,
}

impl Checked {
    fn compare(&mut self, label: &str, key: &str, saved: &Value, ours: Value) {
        if saved.is_null() {
            return;
        }
        self.scores += 1;
        if saved.as_f64().zip(ours.as_f64()).map_or(*saved != ours, |(a, b)| a != b) {
            // names are words from the recordings, so only their count is told
            let show = |v: &Value| match v {
                Value::Array(items) => format!("{} names", items.len()),
                other => other.to_string(),
            };
            self.differences.push(format!(
                "{label}: {key} was {}, now {}",
                show(saved),
                show(&ours)
            ));
        }
    }

    /// Compares one line of a result file. `find` opens a set by its name.
    pub fn line(&mut self, label: &str, row: &Value, lists: &Lists, set: Option<&Set>) {
        let set_name = row["set"].as_str().unwrap_or_default();
        self.percentiles(label, row);
        let Some(hyps) = strings(&row["hyps"]) else {
            self.skipped.push(format!("{label}: no texts"));
            return;
        };
        let refs = strings(&row["refs"])
            .or_else(|| set.map(|s| s.recordings.iter().map(|r| r.text.clone()).collect()));
        let Some(refs) = refs.filter(|r| r.len() == hyps.len()) else {
            self.skipped.push(format!("{label}: no reference texts for {set_name}"));
            return;
        };
        self.rows += 1;
        let s = score(lists, set_name, &normal(&refs), &normal(&hyps));
        self.compare(label, "wer", &row["wer"], json!(s.wer()));
        self.compare(label, "words", &row["words"], json!(s.words()));
        if let Some(n) = &s.names {
            self.compare(label, "names_right", &row["names_right"], json!(n.names_right));
            self.compare(label, "names_total", &row["names_total"], json!(n.names_total));
            self.compare(label, "names_false", &row["names_false"], json!(n.names_false));
            self.compare(label, "names_missed", &row["names_missed"], json!(n.names_missed));
            self.compare(label, "rare_right", &row["rare_right"], json!(n.rare_right));
            self.compare(label, "rare_total", &row["rare_total"], json!(n.rare_total));
        }
    }

    /// Live runs keep the time of every phrase, and three numbers made from them.
    fn percentiles(&mut self, label: &str, row: &Value) {
        let of = |list: &str, key: &str| -> Vec<f64> {
            row[list].as_array().into_iter().flatten().filter_map(|p| p[key].as_f64()).collect()
        };
        for key in ["first_ms", "settled_ms", "noticed_ms", "stuck_ms", "writing_ms"] {
            for list in ["detail", "by_phrase"] {
                let (ms, saved) = (of(list, key), &row[key]);
                if ms.is_empty() || Some(ms.len()) != row[list].as_array().map(Vec::len) {
                    continue;
                }
                let ours = [median(&ms), percentile(&ms, 95.0), largest(&ms)];
                for (i, ours) in ours.into_iter().enumerate() {
                    self.compare(label, key, &saved[i], json!(round(ours, 1)));
                }
            }
        }
    }
}

/// One line for every kind of text in a row: what is wrong with it.
pub fn describe(label: &str, row: &Value, lists: &Lists, set: Option<&Set>) -> Fallible<String> {
    let mut out = String::new();
    let refs = strings(&row["refs"])
        .or_else(|| set.map(|s| s.recordings.iter().map(|r| r.text.clone()).collect()))
        .ok_or(format!("{label}: no reference texts"))?;
    let refs = normal(&refs);
    for (key, what) in [
        ("first_texts", "first text"),
        ("own_texts", "without the corrector"),
        ("hyps", "finished text"),
    ] {
        let Some(hyps) = strings(&row[key]).filter(|h| h.len() == refs.len()) else { continue };
        let hyps = normal(&hyps);
        let s: Score = score(lists, row["set"].as_str().unwrap_or_default(), &refs, &hyps);
        write!(
            out,
            "{label:40} {what:22} {:4} wrong of {} = {:.2}%  doubled {}",
            s.errors.total(),
            s.words(),
            s.wer(),
            doubled(&refs, &hyps)
        )
        .unwrap();
        if let Some(n) = s.names {
            write!(
                out,
                "  names {}/{}  false {}  rare {}/{}",
                n.names_right, n.names_total, n.names_false, n.rare_right, n.rare_total
            )
            .unwrap();
        }
        out.push('\n');
    }
    Ok(out)
}
