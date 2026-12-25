//! What an experiment has to state before it runs, and what counts as a success.
//!
//! Be bold, on the record: every round needs at least one idea that will probably fail but would
//! be a big win. Each idea states its hypothesis, expected speedup, chance and stop condition
//! before it runs. "Risk" means that the idea may fail, never risk to the computer or to files.

use crate::util::{Fallible, Fields, round};
use serde_json::{Value, json};
use std::cmp::Ordering;

/// A high-risk idea must aim at least this far beyond the current best.
pub const BOLD_GAIN: f64 = 1.5;
/// Times faster than faster-whisper, on the typical phrase and on the slowest 5 percent.
pub const GOAL: f64 = 8.0;
/// From the last sound to the first text. For every phrase in every run, and every phrase must
/// also beat the Python Murmur.
pub const FIRST_TEXT_GOAL: f64 = 6.0;
/// The goal also needs fewer word errors than faster-whisper. An idea up to this many points
/// worse is kept as a building block, but never counts as a success.
pub const MAX_WER_LOSS: f64 = 1.0;

/// The number of the round after those that have ended.
pub fn next_round(log: &[Value]) -> u64 {
    let ended = log.iter().filter(|e| e["event"] == "summary");
    ended.filter_map(|e| e["round"].as_u64()).max().unwrap_or(0) + 1
}

/// Refuses a round that breaks the principle.
pub fn check(plan: &Value, log: &[Value]) -> Fallible<()> {
    let ideas = plan["ideas"].as_array().map_or(&[][..], |x| x);
    let states = |value: &Value| value.as_str().is_some_and(|text| !text.is_empty());
    for idea in ideas {
        let named = idea["name"].as_str().unwrap_or("without a name");
        let missing = |key| Err(format!("idea '{named}' must state '{key}'"));
        for key in ["name", "risk", "hypothesis", "stop_condition", "config"] {
            if !states(&idea[key]) {
                return missing(key);
            }
        }
        for key in ["expected_speedup", "chance_of_success", "stop_below_speedup"] {
            if !idea[key].is_number() {
                return missing(key);
            }
        }
        if !["low", "medium", "high"].contains(&idea["risk"].as_str().unwrap()) {
            return Err(format!("unknown risk {}", idea["risk"]));
        }
        let chance = number(idea, "chance_of_success").unwrap();
        if chance <= 0.0 || chance >= 1.0 {
            return Err("chance_of_success must be between 0 and 1".into());
        }
    }
    let far = |i: &&Value| number(i, "expected_speedup").unwrap() >= BOLD_GAIN;
    let bold: Vec<&Value> = ideas.iter().filter(|i| i["risk"] == "high").filter(far).collect();
    if bold.is_empty() {
        return Err(format!("no high-risk idea aiming for {BOLD_GAIN}x or more: add a bolder one"));
    }
    if bold.iter().any(|i| number(i, "chance_of_success").unwrap() > 0.5) {
        return Err("an idea more likely than not to work is not high-risk".into());
    }
    let mut names: Vec<&str> = ideas.iter().filter_map(|i| i["name"].as_str()).collect();
    names.sort();
    names.dedup();
    if names.len() != ideas.len() {
        return Err("idea names must be unique".into());
    }
    let next = next_round(log);
    if number(plan, "round") != Some(next as f64) {
        return Err(format!("next round is {next}, not {}", plan["round"]));
    }
    if next > 1 && !states(&plan["learned"]) {
        return Err("state in 'learned' what the previous round taught".into());
    }
    if !states(&plan["baseline"]) {
        return Err("every round needs the faster-whisper 'baseline' config".into());
    }
    Ok(())
}

pub fn number(from: &Value, key: &str) -> Option<f64> {
    from[key].as_f64()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub verdict: &'static str,
    pub reason: String,
    pub scores: Vec<(&'static str, f64)>,
}

impl Verdict {
    pub fn score(&self, name: &str) -> Option<f64> {
        self.scores.iter().find(|s| s.0 == name).map(|s| s.1)
    }

    pub fn kept(&self) -> bool {
        ["promising", "goal met"].contains(&self.verdict)
    }

    pub fn fields(&self) -> Fields {
        let mut out = vec![("verdict", json!(self.verdict)), ("reason", json!(self.reason))];
        for &(name, x) in &self.scores {
            let is_count = name == "first_text_behind_python";
            out.push((name, if is_count { json!(x as u64) } else { json!(x) }));
        }
        out
    }
}

/// Times per run and phrase. None if a single one is missing or impossible.
pub fn runs(result: &Value) -> Option<Vec<Vec<f64>>> {
    let run = |run: &Value| -> Option<Vec<f64>> {
        let times = run.as_array()?.iter().map(|x| x.as_f64().filter(|&ms| ms > 0.0));
        times.collect::<Option<Vec<f64>>>().filter(|run| !run.is_empty())
    };
    let all: Option<Vec<_>> = result["first_ms"].as_array()?.iter().map(run).collect();
    all.filter(|runs| !runs.is_empty())
}

/// Each phrase's largest or smallest time over the runs.
pub fn over_runs(runs: &[Vec<f64>], pick: fn(f64, f64) -> f64) -> Vec<f64> {
    (0..runs[0].len()).map(|i| runs.iter().map(|r| r[i]).reduce(pick).unwrap()).collect()
}

type Scores = Vec<(&'static str, f64)>;

/// Scores, and what is missing. `first_ms` holds one list per run, a time per phrase.
pub fn judge_first_text(result: &Value, base: &Value, python: Option<&Value>) -> (Scores, String) {
    let (Some(ours), Some(theirs)) = (runs(result), runs(base)) else {
        return (vec![], "first text not measured".into());
    };
    let phrases = ours[0].len();
    if ours.iter().chain(&theirs).any(|run| run.len() != phrases) {
        return (vec![], "first text not measured on the same phrases".into());
    }
    let slowest = over_runs(&ours, f64::max); // our worst run of each phrase
    let quickest = over_runs(&theirs, f64::min); // against their best
    let gains: Vec<f64> = quickest.iter().zip(&slowest).map(|(t, o)| t / o).collect();
    let worst = gains.iter().copied().fold(f64::INFINITY, f64::min);
    let mut scores = vec![("first_text_worst", round(worst, 2))];
    let short = gains.iter().filter(|&&g| g < FIRST_TEXT_GOAL).count();
    if short > 0 {
        return (scores, format!("first text under {FIRST_TEXT_GOAL}x on {short} phrases"));
    }
    let old = python.and_then(runs).filter(|old| old.iter().all(|run| run.len() == phrases));
    let Some(old) = old else {
        return (scores, "first text not compared with the Python Murmur".into());
    };
    let old = over_runs(&old, f64::min);
    let behind = slowest.iter().zip(&old).filter(|(o, p)| o >= p).count();
    scores.push(("first_text_behind_python", behind as f64));
    let reason = format!("slower than the Python Murmur on {behind}");
    (scores, if behind > 0 { reason } else { String::new() })
}

pub fn judge(idea: &Value, result: &Value, base: &Value, python: Option<&Value>) -> Verdict {
    let failed = |reason: String, scores| Verdict { verdict: "failed", reason, scores };
    if let Some(error) = result.get("error") {
        return failed(error.as_str().unwrap_or("unknown error").into(), vec![]);
    }
    let mut measured = [[0.0; 2]; 3];
    for (key, values) in ["ms_median", "ms_p95", "wer"].iter().zip(&mut measured) {
        for (value, from) in values.iter_mut().zip([base, result]) {
            match number(from, key) {
                Some(x) if x > 0.0 || *key == "wer" && x >= 0.0 => *value = x,
                _ => return failed(format!("{key} not measured"), vec![]),
            }
        }
    }
    let [speed, tail] = [0, 1].map(|i| measured[i][0] / measured[i][1]);
    let loss = measured[2][1] - measured[2][0];
    let mut scores = vec![
        ("speedup", round(speed, 2)),
        ("speedup_p95", round(tail, 2)),
        ("wer_loss", round(loss, 2)),
    ];
    if loss > MAX_WER_LOSS {
        return failed("too many extra word errors".into(), scores);
    }
    if number(idea, "stop_below_speedup").is_some_and(|least| speed < least) {
        let reason = idea["stop_condition"].as_str().unwrap_or_default().into();
        return Verdict { verdict: "stopped", reason, scores };
    }
    let mut missing = vec![];
    if speed < GOAL || tail < GOAL {
        missing.push(format!("not yet {GOAL}x"));
    }
    let (first, reason) = judge_first_text(result, base, python);
    scores.extend(first);
    if !reason.is_empty() {
        missing.push(reason);
    }
    if loss >= 0.0 {
        missing.push("not more accurate than faster-whisper".into());
    }
    let verdict = if missing.is_empty() { "goal met" } else { "promising" };
    Verdict { verdict, reason: missing.join(", "), scores }
}

/// More parts of the goal met is better, then fewer word errors. Not speed alone.
pub fn rank(v: &Verdict) -> (usize, f64) {
    let least = |name, goal| v.score(name).is_some_and(|x| x >= goal);
    let loss = v.score("wer_loss").unwrap_or(f64::INFINITY);
    let parts = [
        least("speedup", GOAL),
        least("speedup_p95", GOAL),
        loss < 0.0,
        least("first_text_worst", FIRST_TEXT_GOAL),
        v.score("first_text_behind_python") == Some(0.0),
    ];
    (parts.into_iter().filter(|&met| met).count(), -loss)
}

pub fn compare_ranks(a: (usize, f64), b: (usize, f64)) -> Ordering {
    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
}
