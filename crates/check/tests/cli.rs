//! Drives the built program in small made-up projects.
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

struct Dir(PathBuf);

impl Dir {
    fn new(files: &[(&str, &str)]) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let d = Dir(base.join(format!("check-{}-{n}", std::process::id())));
        fs::create_dir_all(&d.0).unwrap();
        files.iter().for_each(|(f, t)| d.write(f, t));
        d
    }

    fn write(&self, file: &str, text: &str) {
        let p = self.0.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn check(&self, args: &str) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_check"))
            .args(args.split_whitespace())
            .current_dir(&self.0)
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.code().unwrap(), String::from_utf8_lossy(&text).into_owned())
    }

    #[track_caller]
    fn expect(&self, args: &str, code: i32, summary: &str) -> String {
        let (c, text) = self.check(args);
        assert!(
            c == code && text.contains(summary),
            "code {c}, wanted {code} and {summary}:\n{text}"
        );
        text
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const GOOD: &str = "*.txt2 | findstr good {} |\n";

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
    let text = d.expect("", 0, "1 passed, 0 failed, 1 NOT ALL RUN, 0 unchanged");
    assert!(text.contains("NOT ALL RUN a.txt2") && text.contains("skipped: no card"));
    d.expect("", 0, "0 passed, 0 failed, 1 NOT ALL RUN, 1 unchanged");
    d.write("a.txt2", "it was not skipped: fine");
    d.expect("", 0, "1 passed, 0 failed, 1 unchanged");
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
    d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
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
    d.expect("", 0, "1 passed");
    d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
}

/// Not a test: programs for the checks below, started as `this test file helper_... `.
#[test]
#[ignore]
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
#[ignore]
fn helper_child_that_stays() {
    // a program started by the check, which would go on writing after the check is stopped
    let me = std::env::current_exe().unwrap();
    let args = ["helper_writes_for_ever", "--ignored", "--exact"];
    Command::new(me).args(args).spawn().unwrap().wait().unwrap();
}

#[test]
#[ignore]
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
    let mut seconds = 2; // longer if the laptop is too busy to start the programs in time
    while !alive.exists() {
        d.expect(&format!("--timeout {seconds}"), 1, "stopped after");
        seconds *= 2;
        assert!(seconds < 100);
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
    d.write("target/checks/passed.txt", "zz\n\u{1}garbage\n12");
    d.expect("", 0, "1 passed, 0 failed, 0 unchanged");
}
