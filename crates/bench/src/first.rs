//! The time from the last sound to the first text, from the lines that the live runs write:
//! `{"set", "recording", "phrase", "engine", "run", "first_ms", "final_ms", "first_text_errors"}`.

use crate::stats::{largest, median, percentile};
use crate::util::Fallible;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Which engine names in the file stand for Murmur and for faster-whisper.
#[derive(Clone, Debug, Default)]
pub struct Roles {
    pub ours: Option<String>,
    pub base: Option<String>,
}

impl Roles {
    /// Guesses the names that are not given.
    fn complete(mut self, engines: &BTreeSet<String>) -> Roles {
        let one = |fits: &dyn Fn(&str) -> bool| {
            let mut found = engines.iter().filter(|e| fits(&e.to_lowercase()));
            found.next().filter(|_| found.next().is_none()).cloned()
        };
        let is_base = |e: &str| e.contains("whisper") || e == "fw";
        self.base = self.base.or_else(|| one(&is_base));
        self.ours = self.ours.or_else(|| one(&|e| !is_base(e)));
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
            let key = |name: &str| line[name].to_string();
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

/// Times per run and phrase. None if a single one is missing or impossible.
fn runs(times: &Value) -> Option<Vec<Vec<f64>>> {
    let run = |run: &Value| -> Option<Vec<f64>> {
        let times = run.as_array()?.iter().map(|x| x.as_f64().filter(|&ms| ms > 0.0));
        times.collect::<Option<Vec<f64>>>().filter(|run| !run.is_empty())
    };
    let all: Option<Vec<_>> = times.as_array()?.iter().map(run).collect();
    all.filter(|runs| !runs.is_empty())
}

/// For each phrase faster-whisper's quickest run over our slowest, or why that is not known.
fn gains(lines: &Lines, roles: &Roles) -> Fallible<Vec<f64>> {
    if lines.double > 0 {
        return Err("not measured, some phrases have two lines for the same run".into());
    }
    let of = |r: &Option<String>| runs(&lines.times(r.as_ref(), "first_ms"));
    let (Some(ours), Some(theirs)) = (of(&roles.ours), of(&roles.base)) else {
        return Err("not measured for both on every phrase".into());
    };
    let over = |runs: &[Vec<f64>], i: usize, pick: fn(f64, f64) -> f64| {
        runs.iter().map(|r| r[i]).reduce(pick).unwrap_or(f64::NAN)
    };
    let gain = |i| over(&theirs, i, f64::min) / over(&ours, i, f64::max);
    Ok((0..ours[0].len()).map(gain).collect())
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
        let name = |r: &Option<String>| r.clone().unwrap_or("none".into());
        let gain = match gains(&lines, &roles) {
            Ok(gains) => {
                let least = gains.iter().copied().fold(f64::INFINITY, f64::min);
                format!("typically {:.1}x, at least {least:.1}x", median(&gains))
            }
            Err(why) => why,
        };
        writeln!(
            out,
            "\nHow much sooner on each phrase, the slowest run of {} against the quickest of {}: \
             {gain}.",
            name(&roles.ours),
            name(&roles.base)
        )
        .unwrap();
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(engine: &str, phrase: usize, run: usize, ms: Value) -> Value {
        json!({"set": "x", "recording": "a", "phrase": phrase, "engine": engine, "run": run,
               "first_ms": ms, "final_ms": 90.0, "first_text_errors": 1})
    }

    fn lines(slowest: Value) -> Vec<Value> {
        let mut out = vec![];
        for run in 0..2 {
            out.push(line("faster-whisper", 0, run, json!(500 + run)));
            out.push(line("faster-whisper", 1, run, json!(600 + run)));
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
        assert!(good.contains("typically 8.8x, at least 7.5x."), "{good}");
        assert!(good.contains("4 in 4 texts"), "{good}");
        assert!(report(json!(101)).contains("at least 5.9x."));
        assert!(report(Value::Null).contains("not measured for both"));
        assert!(report(json!(0)).contains("not measured for both"));
    }

    #[test]
    fn a_missing_or_double_line_is_no_measurement() {
        let mut short = lines(json!(80));
        short.pop();
        assert!(report(&short, Roles::default()).unwrap().contains("not measured for both"));

        let mut unknown = lines(json!(80));
        unknown.last_mut().unwrap().as_object_mut().unwrap().remove("first_ms");
        assert!(report(&unknown, Roles::default()).unwrap().contains("not measured for both"));

        let mut double = lines(json!(80));
        double.push(double[0].clone());
        assert!(report(&double, Roles::default()).unwrap().contains("two lines for the same run"));
        assert!(report(&[json!({"x": 1})], Roles::default()).is_err());
    }

    #[test]
    fn engines_can_be_named() {
        let roles = Roles { ours: Some("faster-whisper".into()), base: Some("murmur".into()) };
        let report = report(&lines(json!(80)), roles).unwrap();
        assert!(report.contains("slowest run of faster-whisper against the quickest of murmur"));
        assert!(report.contains("at least 0.1x."), "{report}");
    }
}
