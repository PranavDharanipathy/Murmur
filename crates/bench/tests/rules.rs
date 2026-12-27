//! The experiment principle is enforced: rounds that break it are refused, failures are kept.
//! Every case of test_experiments.py is here, with some more.

use bench::rounds::{Lab, Log, describe, finals, plan_hash, run};
use bench::rules::{Verdict, check, compare_ranks, judge, rank};
use bench::util::{Fallible, Fields, python_line};
use serde_json::{Value, json};
use std::path::Path;

fn idea() -> Value {
    json!({
        "name": "bold",
        "risk": "high",
        "hypothesis": "h",
        "expected_speedup": 2.0,
        "chance_of_success": 0.2,
        "stop_condition": "slower than 1.2x",
        "stop_below_speedup": 1.2,
        "config": "clips murmur m cuda float16 1 0",
    })
}

fn plan() -> Value {
    json!({"round": 1, "baseline": "clips fw m cuda float16 1 0", "ideas": [idea()]})
}

/// `value` with some fields changed.
fn with(mut value: Value, changes: Value) -> Value {
    for (key, x) in changes.as_object().unwrap() {
        value[key] = x.clone();
    }
    value
}

fn changed(changes: Value) -> Value {
    with(plan(), json!({"ideas": [with(idea(), changes)]}))
}

#[test]
fn bold_round_is_accepted() {
    check(&plan(), &[]).unwrap();
}

#[test]
fn timid_or_unplanned_rounds_are_refused() {
    for (plan, why) in [
        (changed(json!({"risk": "low"})), "no high-risk idea"),
        (changed(json!({"expected_speedup": 1.1})), "no high-risk idea"),
        (changed(json!({"chance_of_success": 0.9})), "more likely than not"),
        (changed(json!({"hypothesis": ""})), "must state 'hypothesis'"),
        (changed(json!({"stop_condition": ""})), "must state 'stop_condition'"),
        (with(plan(), json!({"ideas": []})), "no high-risk idea"),
        (with(plan(), json!({"round": 2, "learned": "x"})), "next round is 1"),
        (with(plan(), json!({"baseline": ""})), "'baseline'"),
        // not in the Python tests
        (changed(json!({"expected_speedup": "2"})), "must state 'expected_speedup'"),
        (changed(json!({"risk": "huge"})), "unknown risk"),
        (changed(json!({"chance_of_success": 0})), "between 0 and 1"),
        (with(plan(), json!({"ideas": [idea(), idea()]})), "unique"),
    ] {
        let refused = check(&plan, &[]).unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
}

#[test]
fn next_round_must_say_what_was_learned() {
    let log = [json!({"event": "summary", "round": 1})];
    let second = with(plan(), json!({"round": 2}));
    assert!(check(&second, &log).unwrap_err().contains("learned"));
    check(&with(second, json!({"learned": "short windows repeat"})), &log).unwrap();
}

fn base() -> Value {
    json!({"ms_median": 100, "ms_p95": 200, "wer": 5.0, "first_ms": [[500, 700], [520, 690]]})
}

fn good() -> Value {
    json!({"ms_median": 12, "ms_p95": 24, "wer": 4.5, "first_ms": [[80, 110], [70, 100]]})
}

fn python() -> Value {
    json!({"first_ms": [[90, 120], [95, 130]]})
}

#[test]
fn failures_are_judged_not_hidden() {
    let verdict = |changes| {
        judge(&idea(), &with(good(), changes), &base(), Some(&python())).verdict.to_string()
    };
    assert_eq!(verdict(json!({})), "goal met");
    for short in [json!({"wer": 5.0}), json!({"ms_median": 13}), json!({"ms_p95": 26})] {
        assert_eq!(verdict(short), "promising");
    }
    assert_eq!(verdict(json!({"wer": 6.5})), "failed");
    assert_eq!(verdict(json!({"ms_median": 95})), "stopped");
    assert_eq!(judge(&idea(), &json!({"error": "x"}), &base(), None).verdict, "failed");
}

#[test]
fn missing_measurements_never_pass() {
    for missing in [
        json!({"wer": null}),
        json!({"ms_median": null}),
        json!({"ms_p95": 0}),
        json!({"first_ms": []}),
        json!({"first_ms": [[80, null], [70, 100]]}),
        json!({"first_ms": [[], []]}),
        json!({"first_ms": [[80, 110], [70]]}),
        json!({"first_ms": [[80, 0], [70, 100]]}),
    ] {
        let verdict = judge(&idea(), &with(good(), missing.clone()), &base(), Some(&python()));
        assert_ne!(verdict.verdict, "goal met", "{missing}");
        assert!(verdict.reason.contains("not measured"), "{missing}: {}", verdict.reason);
        let verdict = judge(&idea(), &good(), &with(base(), missing.clone()), Some(&python()));
        assert_ne!(verdict.verdict, "goal met", "{missing}");
    }
}

#[test]
fn first_text_must_hold_for_every_phrase() {
    let ours = json!([[80, 110], [70, 100]]);
    let first = |times| Some(json!({"first_ms": times}));
    for (ours, python, reason) in [
        // one phrase in one run
        (json!([[80, 116], [70, 100]]), Some(python()), "under 6x on 1 phrases"),
        (ours.clone(), None, "not compared with the Python"),
        (ours.clone(), first(json!([[79, 120]])), "slower than the Python"),
        (ours.clone(), first(json!([[90]])), "not compared with the Python"),
        (json!([[80]]), Some(python()), "same phrases"),
        (Value::Null, Some(python()), "not measured"),
    ] {
        let result = with(good(), json!({"first_ms": ours}));
        let v = judge(&idea(), &result, &base(), python.as_ref());
        assert!(v.verdict == "promising" && v.reason.contains(reason), "{}", v.reason);
    }
}

fn scored(speedup: f64, speedup_p95: f64, wer_loss: f64) -> Verdict {
    let scores = vec![("speedup", speedup), ("speedup_p95", speedup_p95), ("wer_loss", wer_loss)];
    Verdict { verdict: "promising", reason: String::new(), scores }
}

#[test]
fn winner_is_not_chosen_by_speed_alone() {
    let fast = scored(9.0, 2.0, 0.9);
    let close = scored(8.2, 8.1, 0.1);
    let accurate = scored(8.2, 7.9, -0.2);
    for other in [&fast, &close] {
        assert!(compare_ranks(rank(&accurate), rank(other)).is_gt());
    }
    assert!(compare_ranks(rank(&close), rank(&fast)).is_gt());
}

/// Answers with invented results, and remembers what was measured and logged.
#[derive(Default)]
struct Fake {
    wers: Vec<f64>,
    fail: Option<&'static str>,
    seen: Vec<String>,
    log: Vec<Value>,
}

impl Lab for Fake {
    fn log(&self) -> Fallible<Vec<Value>> {
        Ok(self.log.clone())
    }

    fn append(&mut self, entry: Fields) -> Fallible<()> {
        self.log.push(serde_json::from_str(&python_line(&entry)).unwrap());
        Ok(())
    }

    fn measure(&mut self, configs: &[&str], _: &str, _: u64, _: u64) -> Vec<Value> {
        let mut out = vec![];
        for &config in configs {
            let wer = self.wers.get(self.seen.len()).copied();
            self.seen.push(config.to_string());
            if self.fail == Some(config) {
                out.push(json!({"error": "it broke"}));
                continue;
            }
            let ms = if config == "base" {
                100.0
            } else if config.contains("slow") {
                90.0
            } else {
                30.0
            };
            out.push(json!({"ms_median": ms, "ms_p95": 2.0 * ms, "wer": wer, "retried": "0/1"}));
        }
        out
    }
}

fn fake_round(wers: &[f64], fail: Option<&'static str>) -> (Fake, Fallible<()>) {
    let one = |name, config| with(idea(), json!({"name": name, "config": config}));
    let last = with(one("last", "x"), json!({"add_to_most_accurate": "window=5"}));
    let plan = json!({
        "round": 1,
        "baseline": "base",
        "gate": {"name": "g", "config": "gate", "max_ratio": 0.9, "rule": "r"},
        "ideas": [one("a", "a"), one("slow", "slow"), one("c", "c"), last],
    });
    let mut lab = Fake { wers: wers.to_vec(), fail, ..Fake::default() };
    let done = run(&plan, &mut lab);
    (lab, done)
}

#[test]
fn gate_ends_the_round() {
    let (lab, done) = fake_round(&[2.0, 1.9], None);
    done.unwrap();
    assert_eq!(lab.seen, ["base", "gate"]);
    let last = lab.log.last().unwrap();
    assert!(last["event"] == "summary" && last["winner"].is_null());
}

#[test]
fn last_idea_builds_on_the_most_accurate_fast_one() {
    // "slow" is the most accurate but too slow, so "c" is used
    let (lab, done) = fake_round(&[2.0, 1.8, 1.9, 1.2, 1.5, 1.6], None);
    done.unwrap();
    assert_eq!(lab.seen.last().unwrap(), "c,window=5");
    let last = lab.log.last().unwrap();
    assert_eq!(last["winner"], json!({"name": "c", "config": "c"}));
}

#[test]
fn every_result_is_logged() {
    let (lab, done) = fake_round(&[2.0, 1.8, 1.9, 1.2, 1.5, 1.6], Some("c"));
    done.unwrap();
    let events: Vec<_> = lab.log.iter().map(|e| e["event"].as_str().unwrap()).collect();
    let results = ["result"; 4];
    assert_eq!(events[..3], ["plan", "baseline", "gate"]);
    assert_eq!(events[3..7], results);
    assert_eq!(events[7], "summary");
    let broken = &lab.log[5];
    assert_eq!((&broken["verdict"], &broken["reason"]), (&json!("failed"), &json!("it broke")));

    let (lab, done) = fake_round(&[2.0], Some("base"));
    assert!(done.is_err());
    assert_eq!(lab.log.last().unwrap()["event"], "aborted");
    // the round did not end, so it may be tried again
    check(&plan(), &lab.log).unwrap();
}

#[test]
fn the_final_run_needs_a_winner_and_all_times() {
    let plan = json!({"round": 1, "baseline": "base"});
    let ended = |winner| json!({"event": "summary", "round": 1, "winner": winner});
    let mut lab = Fake { log: vec![ended(Value::Null)], ..Fake::default() };
    assert!(finals(&plan, &mut lab, None).unwrap_err().contains("no winner"));

    let winner = json!({"name": "w", "config": "w"});
    let mut lab = Fake { wers: vec![5.0, 4.0], log: vec![ended(winner)], ..Fake::default() };
    let verdict = finals(&plan, &mut lab, None).unwrap();
    assert!(verdict.reason.contains("first text not measured"));
    let entry = lab.log.last().unwrap();
    assert_eq!((&entry["event"], &entry["idea"]), (&json!("final"), &json!("w")));
    assert_eq!(entry["speedup"], 3.33);

    lab.seen.clear();
    let first = [json!([[10.0]]), json!([[100.0]]), json!([[11.0]])];
    let verdict = finals(&plan, &mut lab, Some(first)).unwrap();
    assert_eq!(verdict.score("first_text_worst"), Some(10.0));
    assert_eq!(verdict.reason, "not yet 8x");
}

/// The log of the Python version: its plans must hash the same, and its entries must come out
/// of our writer as they are.
#[test]
fn reads_the_log_of_the_python_version() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/results/experiments.jsonl");
    let log = Log(path).read().unwrap();
    let plans: Vec<&Value> = log.iter().filter(|e| e["event"] == "plan").collect();
    assert!(plans.len() >= 10);
    for e in plans {
        assert_eq!(e["plan_hash"], plan_hash(&e["plan"]).as_str(), "round {}", e["round"]);
    }
    assert!(describe(&log).lines().count() > 50);
}

#[test]
fn appends_in_the_same_form() {
    let path = std::env::temp_dir().join(format!("bench-log-{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&path);
    /// Deletes the file, also if the test fails.
    struct Gone<'a>(&'a std::path::Path);
    impl Drop for Gone<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }
    let _gone = Gone(&path);
    let log = Log(path.clone());
    assert_eq!(log.read().unwrap(), Vec::<Value>::new());
    log.append(vec![("event", json!("aborted")), ("round", json!(3)), ("reason", json!("é"))])
        .unwrap();
    log.append(vec![("event", json!("summary")), ("round", json!(3))]).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let start = "{\"event\": \"aborted\", \"round\": 3, \"reason\": \"é\", \"time\": \"20";
    assert!(text.starts_with(start) && text.contains("+00:00\"}\n{"), "{text}");
}
