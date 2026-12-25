//! The time from the last sound to the first text, from the lines that the live runs write:
//! `{"set", "recording", "phrase", "engine", "run", "first_ms", "final_ms", "first_text_errors"}`.

use crate::rules::{FIRST_TEXT_GOAL, judge_first_text, over_runs, runs};
use crate::stats::{largest, median, percentile};
use crate::util::{Fallible, python_json};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Which engine names in the file stand for Rust Murmur, faster-whisper and the Python Murmur.
#[derive(Clone, Debug, Default)]
pub struct Roles {
    pub ours: Option<String>,
    pub base: Option<String>,
    pub python: Option<String>,
}

impl Roles {
    /// Guesses the names that are not given.
    fn complete(mut self, engines: &BTreeSet<String>) -> Roles {
        let one = |fits: &dyn Fn(&str) -> bool| {
            let mut found = engines.iter().filter(|e| fits(&e.to_lowercase()));
            found.next().filter(|_| found.next().is_none()).cloned()
        };
        let is_base = |e: &str| e.contains("whisper") || e == "fw";
        let is_python = |e: &str| e.contains("python") || e == "murmur-nano";
        self.base = self.base.or_else(|| one(&is_base));
        self.python = self.python.or_else(|| one(&is_python));
        self.ours = self.ours.or_else(|| one(&|e| !is_base(e) && !is_python(e)));
        self
    }
}

type Place = (String, String); // recording and phrase, as written in the file

/// One set: every engine's lines by run and place.
struct Lines<'a> {
    places: BTreeSet<Place>,
    runs: BTreeMap<&'a str, BTreeMap<String, BTreeMap<Place, &'a Value>>>,
    /// Lines for a phrase that already had one.
    double: usize,
}

impl<'a> Lines<'a> {
    fn new(lines: impl Iterator<Item = &'a Value>) -> Lines<'a> {
        let mut out = Lines { places: BTreeSet::new(), runs: BTreeMap::new(), double: 0 };
        for line in lines {
            let key = |name: &str| python_json(&line[name], false);
            let place = (key("recording"), key("phrase"));
            out.places.insert(place.clone());
            let engine = out.runs.entry(line["engine"].as_str().unwrap_or("?")).or_default();
            out.double +=
                usize::from(engine.entry(key("run")).or_default().insert(place, line).is_some());
        }
        out
    }

    /// Times per run and phrase; null where one is missing, so that it can never pass.
    fn times(&self, engine: Option<&String>, key: &str) -> Value {
        let Some(runs) = engine.and_then(|e| self.runs.get(&e[..])) else { return Value::Null };
        let time = |run: &BTreeMap<Place, &Value>, place| {
            run.get(place).map_or(Value::Null, |line| line[key].clone())
        };
        let run = |run| self.places.iter().map(|p| time(run, p)).collect::<Vec<Value>>();
        runs.values().map(run).collect()
    }
}

fn sets(lines: &[Value]) -> Fallible<BTreeMap<&str, Vec<&Value>>> {
    let mut out: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    // a phrase without first_ms is a missing time, not a line of another kind
    let is_phrase = |l: &Value| l.get("first_ms").is_some() || l.get("phrase").is_some();
    for (i, line) in lines.iter().enumerate().filter(|(_, l)| is_phrase(l)) {
        let set = line["set"].as_str().ok_or(format!("line {} names no set", i + 1))?;
        out.entry(set).or_default().push(line);
    }
    if out.is_empty() { Err("no lines with first_ms".into()) } else { Ok(out) }
}

/// The times of the three engines on one set, in the form `rules::judge` takes them:
/// ours, faster-whisper, the Python Murmur.
pub fn times(lines: &[Value], set: &str, roles: Roles) -> Fallible<[Value; 3]> {
    let sets = sets(lines)?;
    let lines = Lines::new(sets.get(set).ok_or(format!("no live runs of {set}"))?.iter().copied());
    if lines.double > 0 {
        return Err(format!("{} phrases were measured twice in the same run", lines.double));
    }
    let engines = lines.runs.keys().map(|e| e.to_string()).collect();
    let roles = roles.complete(&engines);
    Ok([&roles.ours, &roles.base, &roles.python].map(|r| lines.times(r.as_ref(), "first_ms")))
}

/// The recordings of a set that have live times.
pub fn recordings(lines: &[Value], set: &str) -> BTreeSet<String> {
    let own = lines.iter().filter(|l| l["set"] == set);
    own.filter_map(|l| l["recording"].as_str()).map(String::from).collect()
}

/// The first-text table for every set in the file.
pub fn report(lines: &[Value], roles: Roles) -> Fallible<String> {
    let mut out = String::new();
    for (set, lines) in sets(lines)? {
        let lines = Lines::new(lines.into_iter());
        let engines: BTreeSet<String> = lines.runs.keys().map(|e| e.to_string()).collect();
        let roles = roles.clone().complete(&engines);
        writeln!(
            out,
            "## {set}, from the last sound to the first text\n\n{} phrases. Milliseconds over all \
             runs.\n\n\
             | Engine | Runs | Typical | Slowest 5% | Slowest | Final text, typical / slowest 5% | \
             Wrong words in first texts | Missing |\n|---|---|---|---|---|---|---|---|",
            lines.places.len()
        )
        .unwrap();
        for (engine, runs) in &lines.runs {
            let all = |key: &str| -> Vec<f64> {
                let of = runs.values().flat_map(|r| r.values()).filter_map(|l| l[key].as_f64());
                of.filter(|&x| x > 0.0 || key == "first_text_errors").collect()
            };
            let (first, last, wrong) = (all("first_ms"), all("final_ms"), all("first_text_errors"));
            let show = |x: f64| if x.is_nan() { "-".into() } else { format!("{x:.0}") };
            let wrong = match wrong.len() {
                0 => "not known".into(),
                n => format!("{} in {n} texts", wrong.iter().sum::<f64>()),
            };
            writeln!(
                out,
                "| {engine} | {} | {} | {} | {} | {} / {} | {wrong} | {} |",
                runs.len(),
                show(median(&first)),
                show(percentile(&first, 95.0)),
                show(largest(&first)),
                show(median(&last)),
                show(percentile(&last, 95.0)),
                (runs.len() * lines.places.len()).saturating_sub(first.len())
            )
            .unwrap();
        }
        let [ours, base, python] = [&roles.ours, &roles.base, &roles.python]
            .map(|r| json!({"first_ms": lines.times(r.as_ref(), "first_ms")}));
        writeln!(
            out,
            "\n| Goal, for every phrase in every run | Worst phrase | Phrases that miss it | Met? |\n\
             |---|---|---|---|"
        )
        .unwrap();
        let double = lines.double > 0;
        let mut row = |goal: &str, ours: &Value, other: &Value, need: f64| {
            // our slowest run of each phrase against the other's quickest
            let gains = runs(ours).zip(runs(other)).filter(|(a, b)| a[0].len() == b[0].len());
            let gains = gains.filter(|_| !double).map(|(a, b)| -> Vec<f64> {
                let (a, b) = (over_runs(&a, f64::max), over_runs(&b, f64::min));
                b.iter().zip(&a).map(|(b, a)| b / a).collect()
            });
            let Some(gains) = gains else {
                writeln!(out, "| {goal} | - | - | not measured |").unwrap();
                return;
            };
            // quicker than the Python Murmur means more than 1x, not just as fast
            let misses = |g: &&f64| if need > 1.0 { **g < need } else { **g <= 1.0 };
            let short = gains.iter().filter(misses).count();
            let worst = gains.iter().copied().fold(f64::INFINITY, f64::min);
            let met = if short == 0 { "yes" } else { "no" };
            writeln!(out, "| {goal} | {worst:.2}x | {short} of {} | {met} |", gains.len()).unwrap();
        };
        let goal = format!("First text {FIRST_TEXT_GOAL}x sooner than faster-whisper");
        row(&goal, &ours, &base, FIRST_TEXT_GOAL);
        row("First text sooner than the Python Murmur", &ours, &python, 1.0);
        let (_, reason) = judge_first_text(&ours, &base, Some(&python));
        let name = |r: &Option<String>| r.clone().unwrap_or("none".into());
        writeln!(
            out,
            "\nRust Murmur: {}, faster-whisper: {}, Python Murmur: {}. By the rules: {}.",
            name(&roles.ours),
            name(&roles.base),
            name(&roles.python),
            if double {
                "not measured, some phrases have two lines for the same run"
            } else if reason.is_empty() {
                "met"
            } else {
                &reason
            }
        )
        .unwrap();
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(engine: &str, phrase: usize, run: usize, ms: Value) -> Value {
        json!({"set": "x", "recording": "a", "phrase": phrase, "engine": engine, "run": run,
               "first_ms": ms, "final_ms": 90.0, "first_text_errors": 1})
    }

    fn lines(slowest: Value) -> Vec<Value> {
        let mut out = vec![];
        for run in 0..2 {
            out.push(line("faster-whisper", 0, run, json!(500 + run)));
            out.push(line("faster-whisper", 1, run, json!(600 + run)));
            out.push(line("python-murmur", 0, run, json!(90)));
            out.push(line("python-murmur", 1, run, json!(91)));
            out.push(line("murmur", 0, run, json!(50)));
        }
        out.push(line("murmur", 1, 0, json!(60)));
        out.push(line("murmur", 1, 1, slowest));
        out
    }

    #[test]
    fn every_phrase_in_every_run_counts() {
        let report = |slowest| report(&lines(slowest), Roles::default()).unwrap();
        let good = report(json!(80));
        assert!(good.contains("| 7.50x | 0 of 2 | yes |"), "{good}");
        assert!(good.contains("By the rules: met."), "{good}");
        assert!(good.contains("4 in 4 texts"), "{good}");
        let one_slow = report(json!(101));
        assert!(one_slow.contains("| 5.94x | 1 of 2 | no |"), "{one_slow}");
        assert!(one_slow.contains("under 6x on 1 phrases"), "{one_slow}");
        // just as fast as the Python Murmur is not quicker
        assert!(report(json!(91)).contains("| 1.00x | 1 of 2 | no |"));
        let missing = report(Value::Null);
        assert_eq!(missing.matches("| not measured |").count(), 2, "{missing}");
    }

    #[test]
    fn a_missing_or_double_line_is_no_measurement() {
        let mut short = lines(json!(80));
        short.pop();
        let [ours, base, _] = times(&short, "x", Roles::default()).unwrap();
        assert!(ours[1][1].is_null() && base[1][1] == 601);
        let (_, reason) =
            judge_first_text(&json!({"first_ms": ours}), &json!({"first_ms": base}), None);
        assert_eq!(reason, "first text not measured");

        let mut unknown = lines(json!(80));
        unknown.last_mut().unwrap().as_object_mut().unwrap().remove("first_ms");
        assert!(report(&unknown, Roles::default()).unwrap().contains("first text not measured"));

        let mut double = lines(json!(80));
        double.push(double[0].clone());
        assert!(times(&double, "x", Roles::default()).is_err());
        assert!(report(&double, Roles::default()).unwrap().contains("two lines for the same run"));
        assert!(times(&double, "y", Roles::default()).is_err());
        assert!(report(&[json!({"x": 1})], Roles::default()).is_err());
    }

    #[test]
    fn engines_can_be_named() {
        let roles = Roles { ours: Some("python-murmur".into()), ..Roles::default() };
        let [ours, ..] = times(&lines(json!(80)), "x", roles).unwrap();
        assert_eq!(ours[0][0], 90);
    }
}
