//! Rounds of experiments: the plan is logged first, then every result, failures included.
//!
//! Settings are chosen on tuning speech. Only a round's winner is then measured on final speech.

use crate::rules::{Verdict, check, compare_ranks, judge, number, rank};
use crate::util::{Fallible, Fields, clean, now, python_json, python_line, read_lines, sha256};
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};

/// What a round needs from outside. Tests give invented results.
pub trait Lab {
    fn log(&self) -> Fallible<Vec<Value>>;
    fn append(&mut self, entry: Fields) -> Fallible<()>;
    /// Times these configurations side by side. A failed one is a result with an `error`.
    fn measure(&mut self, configs: &[&str], set: &str, repeats: u64, limit_s: u64) -> Vec<Value>;
}

/// The log of all rounds, one JSON object per line.
pub struct Log(pub PathBuf);

impl Log {
    pub fn read(&self) -> Fallible<Vec<Value>> {
        if self.0.exists() { read_lines(&self.0) } else { Ok(vec![]) }
    }

    pub fn append(&self, mut entry: Fields) -> Fallible<()> {
        entry.push(("time", json!(now(false))));
        let line = python_line(&entry) + "\n";
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&self.0);
        let written = file.and_then(|mut f| f.write_all(line.as_bytes()));
        written.map_err(|e| format!("the result could not be logged: {e}"))
    }
}

pub fn plan_hash(plan: &Value) -> String {
    sha256(python_json(plan, true).as_bytes())[..16].to_string()
}

fn show(label: &str, r: &Value) {
    if let Some(error) = r["error"].as_str() {
        println!("  {label:44} ERROR {error}");
        return;
    }
    let x = |key| number(r, key).unwrap_or(f64::NAN);
    println!(
        "  {label:44} median {:6.1}  p95 {:6.1} ms  WER {:5.2}%  retried {}  GPU {} MB",
        x("ms_median"),
        x("ms_p95"),
        x("wer"),
        r["retried"].as_str().unwrap_or("-"),
        r["gpu_mb"]
    );
}

fn text<'a>(from: &'a Value, key: &str) -> &'a str {
    from[key].as_str().unwrap_or_default()
}

pub fn run(plan: &Value, lab: &mut impl Lab) -> Fallible<()> {
    check(plan, &lab.log()?)?;
    let (round, hash) = (&plan["round"], plan_hash(plan));
    let event = |name: &str| vec![("event", json!(name)), ("round", round.clone())];
    let with = |name: &str, more: Fields| [event(name), more].concat();
    lab.append(with("plan", vec![("plan_hash", json!(hash)), ("plan", plan.clone())]))?;
    let set = plan["tuning_set"].as_str().unwrap_or("tuning");
    let repeats = plan["repeats"].as_u64().unwrap_or(3);
    let limit = plan["limit_s"].as_u64().unwrap_or(180);
    let one = |lab: &mut dyn FnMut(&[&str]) -> Vec<Value>, config: &str| {
        lab(&[config]).pop().unwrap_or_else(|| json!({"error": "no result"}))
    };
    let base = one(&mut |c| lab.measure(c, set, repeats, limit), text(plan, "baseline"));
    show("faster-whisper baseline", &base);
    if let Some(error) = base["error"].as_str() {
        let reason = format!("baseline failed, round not started: {error}");
        lab.append(with("aborted", vec![("reason", json!(reason))]))?;
        return Err(reason);
    }
    lab.append(with("baseline", vec![("result", base.clone())]))?;

    let gate = &plan["gate"];
    if gate.is_object() {
        // a cheap first test that must pass before the ideas are tried
        let first = one(&mut |c| lab.measure(c, set, repeats, limit), text(gate, "config"));
        show(&format!("[gate] {}", text(gate, "name")), &first);
        let most = number(&base, "wer").zip(number(gate, "max_ratio")).map(|(w, r)| w * r);
        let passed = number(&first, "wer").zip(most).is_some_and(|(wer, most)| wer <= most);
        lab.append(with("gate", vec![("passed", json!(passed)), ("result", first)]))?;
        if !passed {
            println!("      -> stopped the round: {}", text(gate, "rule"));
            lab.append(with("summary", vec![("winner", Value::Null)]))?;
            println!("winner on the tuning set: None");
            return Ok(());
        }
        println!("      -> passed");
    }

    let mut kept: Vec<(Verdict, String, String)> = vec![];
    for idea in plan["ideas"].as_array().into_iter().flatten() {
        let name = text(idea, "name");
        let mut config = text(idea, "config").to_string();
        if let Some(more) = idea["add_to_most_accurate"].as_str() {
            // builds on the most accurate idea that was fast enough
            let accuracy = |v: &Verdict| v.score("wer_loss").map_or(f64::MIN, |loss| -loss);
            let best = kept.iter().max_by(|a, b| {
                accuracy(&a.0).total_cmp(&accuracy(&b.0)).then_with(|| a.2.cmp(&b.2))
            });
            let Some(best) = best else {
                println!("  {name}: skipped, nothing before it was fast enough");
                lab.append(with("skipped", vec![("idea", json!(name))]))?;
                continue;
            };
            config = format!("{},{more}", best.2);
        }
        let result = one(&mut |c| lab.measure(c, set, repeats, limit), &config);
        let verdict = judge(idea, &result, &base, None);
        show(&format!("[{}] {name}", text(idea, "risk")), &result);
        let mut entry = with("result", vec![("plan_hash", json!(hash)), ("idea", json!(name))]);
        entry.push(("risk", idea["risk"].clone()));
        entry.push(("expected_speedup", idea["expected_speedup"].clone()));
        entry.push(("config", json!(config)));
        entry.push(("result", result));
        lab.append([entry, verdict.fields()].concat())?;
        println!(
            "      -> {} {}x (expected {}x) {}",
            verdict.verdict,
            verdict.score("speedup").map_or("-".into(), |x| x.to_string()),
            idea["expected_speedup"],
            verdict.reason
        );
        if verdict.kept() {
            kept.push((verdict, name.to_string(), config));
        }
    }
    let winner = kept.iter().max_by(|a, b| {
        compare_ranks(rank(&a.0), rank(&b.0)).then_with(|| (&a.1, &a.2).cmp(&(&b.1, &b.2)))
    });
    let named = winner.map(|w| json!({"name": w.1, "config": w.2}));
    let met = winner.map(|w| rank(&w.0).0);
    lab.append(with("summary", vec![("winner", json!(named)), ("goal_parts_met", json!(met))]))?;
    println!("winner on the tuning set: {}", winner.map_or("None", |w| &w.1));
    Ok(())
}

/// Measures the winner on the final speech, in one session with a fresh baseline.
/// `first` adds the times to the first text, which come from live runs: of the winner, of
/// faster-whisper and of the Python Murmur.
pub fn finals(plan: &Value, lab: &mut impl Lab, first: Option<[Value; 3]>) -> Fallible<Verdict> {
    let round = &plan["round"];
    let log = lab.log()?;
    let summary = log.iter().rfind(|e| e["event"] == "summary" && e["round"] == *round);
    let winner = &summary.ok_or("this round has not ended")?["winner"];
    if winner.is_null() {
        return Err("this round has no winner".into());
    }
    let config = text(winner, "config");
    let set = plan["final_set"].as_str().unwrap_or("final");
    let mut both = lab.measure(&[text(plan, "baseline"), config], set, 3, 1200).into_iter();
    let mut next = || both.next().unwrap_or_else(|| json!({"error": "no result"}));
    let (mut base, mut result) = (next(), next());
    let mut python = None;
    if let Some([ours, theirs, old]) = first {
        for (to, times) in [(&mut result, ours), (&mut base, theirs)] {
            if to.get("error").is_none() {
                to["first_ms"] = times;
            }
        }
        python = Some(json!({"first_ms": old}));
    }
    show("faster-whisper baseline", &base);
    show(text(winner, "name"), &result);
    let mut verdict = judge(&json!({}), &result, &base, python.as_ref());
    if let Some(error) = base["error"].as_str() {
        verdict.reason = format!("baseline failed: {error}");
    }
    let mut entry = vec![("event", json!("final")), ("round", round.clone())];
    entry.push(("idea", winner["name"].clone()));
    entry.push(("config", json!(config)));
    entry.push(("baseline", base));
    entry.push(("result", result));
    lab.append([entry, verdict.fields()].concat())?;
    Ok(verdict)
}

/// One line for every result in the log.
pub fn describe(log: &[Value]) -> String {
    let mut out = String::new();
    for e in log.iter().filter(|e| e["event"] == "result" || e["event"] == "final") {
        let x = |key| number(e, key).map_or("-".into(), |x| format!("{x}"));
        out += &format!(
            "{:6} round {} {:44} {:10} {}x WER {} {}\n",
            text(e, "event"),
            e["round"],
            text(e, "idea"),
            text(e, "verdict"),
            x("speedup"),
            x("wer_loss"),
            text(e, "reason")
        );
    }
    out
}

pub fn read_plan(path: &Path) -> Fallible<Value> {
    let plan = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&plan).map_err(|e| format!("{}: {e}", path.display()))
}

/// An error in the form of a result.
pub fn failure(error: &str) -> Value {
    json!({"error": clean(error)})
}
