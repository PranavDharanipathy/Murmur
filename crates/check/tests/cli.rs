//! Drives the built program in small made-up projects.
#![cfg(windows)]

mod common;

use common::{Dir, GOOD};
use std::fs;
use std::process::{Command, Stdio};
use std::time::Instant;

#[test]
fn runs_only_what_changed() {
    let d = Dir::new(&[("checks.txt", GOOD), ("a.txt2", "good"), ("b.txt2", "good")]);
    d.expect("", 0, "2 passed, 0 failed, 0 unchanged");
    d.expect("", 0, "0 passed, 0 failed, 2 unchanged");
    d.write("a.txt2", "good too");
    d.expect("", 0, "1 passed, 0 failed, 1 unchanged");
    d.write("a.txt2", "good"); // content decides, not the time
    d.expect("", 0, "0 passed, 0 failed, 2 unchanged");
    d.expect("--all", 0, "2 passed, 0 failed, 0 unchanged");
}

#[test]
fn a_failure_is_never_remembered() {
    let d = Dir::new(&[("checks.txt", GOOD), ("a.txt2", "bad"), ("b.txt2", "good")]);
    let text = d.expect("", 1, "1 passed, 1 failed, 0 unchanged");
    assert!(text.contains("FAILED a.txt2"));
    d.expect("", 1, "0 passed, 1 failed, 1 unchanged");
    d.write("a.txt2", "good");
    d.expect("", 0, "1 passed, 0 failed, 1 unchanged");
}

#[test]
fn a_skipped_check_is_not_a_pass() {
    // `type` prints the file and always succeeds
    let rule = "*.txt2 | cmd /c type {} |";
    let d =
        Dir::new(&[("checks.txt", rule), ("a.txt2", "fine\nskipped: no card"), ("b.txt2", "x")]);
    // also the quick loop is no success if something was left out
    let text = d.expect("", 1, "1 passed, 0 failed, 1 NOT ALL RUN, 0 unchanged");
    assert!(text.contains("NOT ALL RUN a.txt2") && text.contains("skipped: no card"));
    d.expect("", 1, "0 passed, 0 failed, 1 NOT ALL RUN, 1 unchanged");
    d.write("a.txt2", "it was not skipped: fine");
    d.expect("", 0, "1 passed, 0 failed, 1 unchanged");
}

#[test]
fn a_rule_can_set_variables() {
    let rule =
        |value: &str| format!("*.txt2 | SOME_WORD={value} cmd /c findstr %SOME_WORD% {{}} |");
    let d = Dir::new(&[("checks.txt", &rule("good")), ("a.txt2", "good")]);
    d.expect("", 0, "1 passed");
    d.write("checks.txt", &rule("bad"));
    d.expect("", 1, "0 passed, 1 failed");
}

#[test]
fn a_late_check_is_left_to_prove() {
    let d = Dir::new(&[("checks.txt", "*.txt2 | findstr good {} | | late\n=x | cmd /c rem | *")]);
    d.write("a.txt2", "good");
    d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
    let text = d.expect("", 0, "0 passed, 0 failed, 1 unchanged");
    assert!(text.contains("1 left for `prove`"), "{text}");
    d.expect("prove", 0, "1 passed, 0 failed, 1 unchanged");
}

#[test]
fn a_changed_command_runs_again() {
    let d = Dir::new(&[("checks.txt", GOOD), ("a.txt2", "good fine")]);
    d.expect("", 0, "1 passed");
    d.write("checks.txt", "*.txt2 | findstr fine {} |");
    d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
}

#[test]
fn all_changed_files_in_one_command() {
    let rule = "*.txt2 | cmd /c echo {*}>>log |";
    let rule = rule.replace("{*}>>log", "{*} >>log");
    let d = Dir::new(&[("checks.txt", &rule), ("a.txt2", "1"), ("b.txt2", "1"), ("c.txt2", "1")]);
    d.expect("", 0, "3 passed, 0 failed, 0 unchanged");
    d.write("b.txt2", "2");
    d.expect("", 0, "1 passed, 0 failed, 2 unchanged");
    let log = fs::read_to_string(d.0.join("log")).unwrap();
    let lines: Vec<&str> = log.lines().map(str::trim).collect();
    assert_eq!(lines, ["a.txt2 b.txt2 c.txt2", "b.txt2"]);
}

#[test]
fn python_files_depend_on_what_they_use() {
    let d = Dir::new(&[
        ("checks.txt", "t/test_*.py | findstr /m . {} | +imports"),
        ("t/test_a.py", "from one import x"),
        ("t/test_b.py", "import json"),
        ("t/one.py", "import two\nopen('data.json')"),
        ("t/two.py", "from pack.inner import y"),
        ("t/data.json", "{}"),
        ("t/unused.py", ""),
        ("pack/inner.py", ""),
        ("pack/other.py", ""),
    ]);
    // findstr takes a path with / for options, so only what is listed matters here
    d.write("checks.txt", "t/test_*.py | cmd /c rem {} | +imports");
    d.expect("", 0, "2 passed");
    for f in ["t/one.py", "t/two.py", "t/data.json", "pack/inner.py", "pack/other.py"] {
        let old = fs::read_to_string(d.0.join(f)).unwrap();
        d.write(f, &format!("{old}\n# changed"));
        let text = d.expect("--list", 0, "1 to run, 1 unchanged");
        assert!(text.contains("test_a.py"), "{f}: {text}");
        d.expect("", 0, "1 passed, 0 failed, 1 unchanged");
    }
    d.write("t/unused.py", "x = 1");
    d.expect("--list", 0, "0 to run, 2 unchanged");
    d.write("t/conftest.py", "");
    d.expect("--list", 0, "2 to run, 0 unchanged");
}

#[test]
fn a_new_or_deleted_input_counts() {
    let d = Dir::new(&[("checks.txt", "=one | cmd /c rem | src/**"), ("src/a", "1")]);
    d.expect("", 0, "1 passed");
    d.write("src/deep/b", "1");
    d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
    fs::remove_file(d.0.join("src/deep/b")).unwrap();
    d.expect("", 0, "0 passed, 0 failed, 1 unchanged"); // as it was at first
    fs::rename(d.0.join("src/a"), d.0.join("src/c")).unwrap();
    d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
}

#[test]
fn an_input_changed_during_the_run_is_not_remembered() {
    let d = Dir::new(&[("checks.txt", "=one | cmd /c echo more>>in.x | *.x"), ("in.x", "1")]);
    d.expect("", 1, "0 passed, 0 failed, 1 CHANGED MEANWHILE, 0 unchanged");
    d.expect("", 1, "0 passed, 0 failed, 1 CHANGED MEANWHILE, 0 unchanged");
}

/// Not a test: programs for the checks below, started as `this test file helper_... `.
#[test]
#[ignore = "started by other tests"]
fn helper_meet() {
    // passes only if two of these run at the same time
    fs::write(format!("{}.here", std::process::id()), "").unwrap();
    let here = || {
        let names = fs::read_dir(".").unwrap().flatten().map(|e| e.file_name());
        names.filter(|n| n.to_string_lossy().ends_with(".here")).count()
    };
    let t = Instant::now();
    while here() < 2 {
        assert!(t.elapsed().as_secs() < 60, "still alone");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
#[ignore = "started by other tests"]
fn helper_child_that_stays() {
    // a program started by the check, which would go on writing after the check is stopped
    let me = std::env::current_exe().unwrap();
    let args = ["helper_writes_for_ever", "--ignored", "--exact"];
    Command::new(me).args(args).spawn().unwrap().wait().unwrap();
}

#[test]
#[ignore = "started by other tests"]
fn helper_writes_for_ever() {
    for n in 0..u64::MAX {
        fs::write("alive", n.to_string()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn helper(name: &str) -> String {
    format!("{} helper_{name} --ignored --exact", std::env::current_exe().unwrap().display())
}

#[test]
fn a_hanging_check_is_stopped_with_all_it_started() {
    let rule = format!("=slow | {} | *.txt", helper("child_that_stays"));
    let d = Dir::new(&[("checks.txt", &rule)]);
    let alive = d.0.join("alive");
    let mut seconds = 0.2; // longer if the laptop is too busy to start the programs in time
    while !alive.exists() {
        d.expect(&format!("--timeout {seconds}"), 1, "stopped after");
        seconds *= 2.0;
        assert!(seconds < 100.0);
    }
    let last = fs::read_to_string(&alive).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(last, fs::read_to_string(&alive).unwrap(), "something still runs");
}

#[test]
fn much_output_does_not_block() {
    let big = "line of text\r\n".repeat(200_000);
    let rule = "=big | cmd /c type big.log&exit 3 | *.log";
    let d = Dir::new(&[("checks.txt", rule), ("big.log", &big)]);
    let text = d.expect("", 1, "0 passed, 1 failed");
    assert!(text.len() < 5_000, "only the end is shown");
}

#[test]
fn checks_run_side_by_side() {
    let rule = format!("*.x | {} {{}} |", helper("meet"));
    let d = Dir::new(&[("checks.txt", &rule), ("a.x", ""), ("b.x", "")]);
    d.expect("--jobs 2", 0, "2 passed");
}

#[test]
fn mistakes_are_reported() {
    let d = Dir::new(&[("checks.txt", GOOD)]);
    d.expect("", 2, "no file matches *.txt2");
    d.write("a.txt2", "good");
    d.expect("nothing", 2, "no check is called nothing");
    d.expect("--what", 2, "usage");
    d.expect("--jobs 0", 2, "needs a number");
    d.write("checks.txt", "*.txt2 | no-such-program-here {} |");
    d.expect("", 1, "1 failed");
    d.write("checks.txt", "broken");
    d.expect("", 2, "line 1");
}

#[test]
fn words_choose_checks() {
    let d = Dir::new(&[("checks.txt", GOOD), ("one.txt2", "good"), ("two.txt2", "bad")]);
    d.expect("one", 0, "1 passed, 0 failed");
    d.expect("two", 1, "0 passed, 1 failed");
}

#[test]
fn a_damaged_memory_only_costs_time() {
    let d = Dir::new(&[("checks.txt", GOOD), ("a.txt2", "good")]);
    d.expect("", 0, "1 passed");
    for text in ["zz\n\u{1}garbage\n12", "", "a.txt2 (findstr)\n0\n0\n1\n\n"] {
        let mut proofs = 0;
        let list = |dir| fs::read_dir(dir).unwrap().flatten().map(|e| e.path());
        for file in list(d.proofs()).flat_map(list) {
            fs::write(file, text).unwrap();
            proofs += 1;
        }
        assert_eq!(proofs, 1);
        d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
        d.expect("", 0, "0 passed, 0 failed, 1 unchanged");
    }
}

#[test]
fn a_proof_holds_in_every_copy() {
    let files = [("checks.txt", GOOD), ("a.txt2", "good")];
    let (one, two) = (Dir::new(&files), Dir::new(&files));
    one.expect("", 0, "1 passed");
    let out = two.command("").env("MURMUR_PROOFS", one.proofs()).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("0 passed, 0 failed, 1 unchanged"), "{text}");
}

#[test]
fn a_wrong_proof_is_found_and_ends() {
    // the rule does not name data.log, so the key lacks it
    let rule = "=one | findstr good data.log | *.x";
    let d = Dir::new(&[("checks.txt", rule), ("a.x", ""), ("data.log", "good")]);
    d.expect("audit", 2, "nothing is proved");
    d.expect("", 0, "1 passed");
    d.expect("audit 1", 0, "1 of 1 proofs again: 1 passed");
    d.write("data.log", "bad");
    d.expect("", 0, "0 passed, 0 failed, 1 unchanged");
    d.expect("audit 1", 1, "A PROOF WAS WRONG: one");
    d.expect("", 1, "0 passed, 1 failed, 0 unchanged");
}

#[test]
#[ignore = "started by other tests"]
fn helper_slow() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

#[test]
fn two_runs_share_the_work() {
    let rule = format!("=slow | {} | *.x", helper("slow"));
    let d = Dir::new(&[("checks.txt", &rule), ("a.x", "")]);
    let start = || d.command("").stdout(Stdio::piped()).spawn().unwrap();
    let both = [start(), start()].map(|c| c.wait_with_output().unwrap());
    let mut texts = both.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    texts.sort_by_key(|t| t.contains("1 passed"));
    assert!(texts[0].contains("0 passed, 0 failed, 1 unchanged"), "{texts:?}");
    assert!(texts[1].contains("1 passed, 0 failed, 0 unchanged"), "{texts:?}");
}

/// The check reads another content than the one that is there before and after.
#[test]
fn a_change_that_is_undone_meanwhile_is_seen() {
    let rule = format!("=one | {} | *.x", helper("changes_and_undoes"));
    let d = Dir::new(&[("checks.txt", &rule), ("in.x", "old")]);
    d.expect("", 1, "0 passed, 0 failed, 1 CHANGED MEANWHILE, 0 unchanged");
}

#[test]
#[ignore = "started by other tests"]
fn helper_changes_and_undoes() {
    let open = || fs::OpenOptions::new().write(true).open("in.x").unwrap();
    let time = fs::metadata("in.x").unwrap().modified().unwrap();
    fs::write("in.x", "new").unwrap();
    fs::write("in.x", "old").unwrap();
    open().set_modified(time).unwrap(); // even the time is as before
}

#[test]
fn what_is_set_by_chance_does_not_reach_a_check() {
    let rule = "=one | cmd /c if defined PYTEST_ADDOPTS exit 1 | *.x";
    let d = Dir::new(&[("checks.txt", rule), ("a.x", "")]);
    let out = d.command("").env("PYTEST_ADDOPTS", "--collect-only").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("1 passed"), "{text}");
}

#[test]
fn files_can_be_taken_out_of_a_pattern() {
    let rules = "*.txt2 !b.txt2 | findstr good {} |\nb.txt2 | findstr other {} |";
    let d = Dir::new(&[("checks.txt", rules), ("a.txt2", "good"), ("b.txt2", "other")]);
    d.expect("", 0, "2 passed");
    d.write("c.txt2", "a new file is in a line of its own accord");
    d.expect("", 1, "0 passed, 1 failed, 2 unchanged");
    d.write("checks.txt", "*.txt2 !x.txt2 | findstr good {} |");
    d.expect("", 2, "takes nothing out");
}

#[test]
fn the_same_check_twice_is_refused() {
    let d = Dir::new(&[("checks.txt", &GOOD.repeat(2)), ("a.txt2", "good")]);
    d.expect("", 2, "the same check twice");
    // two single checks with the same command are two, by their names
    d.write("checks.txt", "=a | cmd /c rem | *.txt2\n=b | cmd /c rem | *.txt2");
    d.expect("", 0, "2 passed");
}

#[test]
fn what_was_asked_for_and_did_not_run_is_no_success() {
    let d = Dir::new(&[("checks.txt", "=fetch | cmd /c rem | *.txt | online"), ("a.txt", "")]);
    d.expect("fetch", 1, "NOT CHECKED: fetch");
    d.expect("fetch --online", 0, "1 passed");
    d.expect("fetch", 0, "1 unchanged");
}
