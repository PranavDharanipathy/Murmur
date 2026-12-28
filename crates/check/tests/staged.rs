//! `ready` proves what is staged, and nothing else.
#![cfg(windows)]

mod common;

use common::{Dir, GOOD};
use std::process::Command;

#[test]
fn a_staged_tree_is_proved_once() {
    let d = Dir::staged(&[
        ("checks.txt", GOOD),
        ("a.txt2", "good"),
        ("a/x", "1"),
        ("a.b/x", "2"),
        ("a-b", "3"),
        ("windows.txt", "one\r\ntwo\r\n"),
    ]);
    let tree = d.git("write-tree");
    let text = d.expect("ready", 0, "READY: 1 checks");
    assert!(text.contains(&format!("tree {}, this folder", &tree[..12])), "{tree}: {text}");
    d.expect("ready", 0, "0 passed, 0 failed, 1 unchanged");
    // the same tree, now in a commit
    d.git("commit -q -m one");
    d.expect("pushed", 0, "HEAD was proved");
    d.write("a/x", "4");
    d.git("commit -q -a -m two");
    d.expect("pushed", 1, "HEAD was NOT proved");
    d.expect("pushed HEAD^", 0, "HEAD^ was proved");
}

#[test]
fn only_what_is_staged_counts() {
    let d = Dir::staged(&[("checks.txt", GOOD), ("a.txt2", "bad"), ("b.txt2", "good")]);
    d.write("a.txt2", "good"); // here it is right, but that is not what would be pushed
    d.expect("", 0, "2 passed");
    let text = d.expect("ready", 1, "NOT READY: 1 not proved: a.txt2");
    assert!(text.contains("clean copy, because 1 files") && text.contains("(a.txt2)"), "{text}");
    d.git("add .");
    d.expect("ready", 0, "0 passed, 0 failed, 2 unchanged");
    d.write("a.txt2", "bad"); // and the other way round
    d.expect("ready", 0, "READY");
    d.expect("", 1, "1 failed");
    d.git("rm -q --cached b.txt2");
    d.expect("ready", 0, "READY: 1 checks");
}

#[test]
fn a_file_that_git_does_not_know_helps_no_check() {
    let rule = "=needs | findstr good data.txt | *.txt";
    let d = Dir::staged(&[("checks.txt", rule), ("a.txt", "1"), (".gitignore", "*.log\n")]);
    d.write("data.txt", "good");
    d.expect("", 0, "1 passed");
    let text = d.expect("ready", 1, "NOT READY");
    assert!(text.contains("(data.txt)"), "{text}");
    d.write("notes.log", "ignored files change nothing");
    d.git("add .");
    d.expect("ready", 0, "this folder is exactly what is staged");
}

#[test]
fn a_skipped_check_is_not_ready() {
    let rule = "*.txt2 | cmd /c type {} |";
    let d = Dir::staged(&[("checks.txt", rule), ("a.txt2", "skipped: no card")]);
    d.expect("ready", 1, "NOT READY: 1 not proved: a.txt2");
    d.expect("prove", 1, "1 NOT ALL RUN");
    d.git("commit -q -m one");
    d.expect("pushed", 1, "NOT proved");
}

#[test]
fn other_programs_have_a_say() {
    let checks = |program: &str| format!("{GOOD}@program scan | {program}\n");
    let d = Dir::staged(&[("checks.txt", &checks("tools/scan.exe")), ("a.txt2", "good")]);
    let text = d.expect("ready", 1, "NOT READY: scan did not say that all is well");
    assert!(text.contains("tools/scan.exe is not there"), "{text}");
    d.git("commit -q -m one");
    d.expect("pushed", 1, "NOT proved");
    for (program, code, says) in [
        ("cmd /c exit 0", 0, "scan passed"),
        ("cmd /c exit 1", 1, "FAILED scan"),
        ("cmd /c echo skipped: all", 1, "FAILED scan"),
        ("no-such-program", 1, "FAILED scan"),
    ] {
        d.write("checks.txt", &checks(program));
        d.git("add .");
        d.expect("ready", code, says);
        d.expect("ready", code, says); // every time
    }
    // the message is given on, if there is one
    d.write("message.log", "a message");
    d.write(".git/info/exclude", "/target/\n*.log\n");
    d.write(".gitignore", "*.log\n");
    d.write("checks.txt", &checks("cmd /c if not .{message}. == .. findstr message {message}"));
    d.git("add .");
    d.expect("ready --message message.log", 0, "scan passed");
    d.write("message.log", "nothing");
    d.expect("ready --message message.log", 1, "FAILED scan");
}

/// A program of ours that was built from another source could miss what the new one finds.
#[test]
fn a_program_older_than_its_source_is_refused() {
    let checks = format!("{GOOD}@program scan | target/scan.exe /c exit 0\n");
    let d = Dir::staged(&[("checks.txt", &checks), ("a.txt2", "good"), ("crates/scan/x", "1")]);
    let cmd = std::env::var("COMSPEC").unwrap();
    std::fs::create_dir_all(d.0.join("target")).unwrap();
    std::fs::write(d.0.join("target/scan.exe"), std::fs::read(cmd).unwrap()).unwrap();
    d.expect("ready", 0, "scan passed");
    d.write("crates/scan/x", "2");
    d.git("add .");
    d.expect("ready", 1, "target/scan.exe is older than its x");
}

/// A check that must download something is told, not done and not forgotten.
#[test]
fn what_needs_the_internet_is_told() {
    let checks = format!("{GOOD}=fetch | cmd /c rem | *.txt2 | online\n");
    let d = Dir::staged(&[("checks.txt", &checks), ("a.txt2", "good")]);
    let says = "NOT CHECKED: fetch needs the internet";
    d.expect("", 0, "1 left for `prove`");
    d.expect("prove", 0, says);
    let text = d.expect("ready", 0, "READY: 1 checks");
    assert!(text.contains(says) && text.contains("except what is NOT CHECKED"), "{text}");
    d.git("commit -q -m one");
    d.expect("pushed", 0, says);
    d.expect("ready --online", 0, "1 passed");
    let text = d.expect("ready", 0, "READY: 2 checks");
    assert!(!text.contains("NOT CHECKED"), "{text}");
}

#[test]
fn a_conflict_is_never_ready() {
    let d = Dir::staged(&[("checks.txt", GOOD), ("a.txt2", "good")]);
    d.git("commit -q -m one");
    d.git("checkout -q -b other");
    d.write("a.txt2", "good other");
    d.git("commit -q -a -m two");
    d.git("checkout -q -");
    d.write("a.txt2", "good one");
    d.git("commit -q -a -m three");
    // Not d.git(), because it fails. The name is for computers where git has none, such as in CI
    let who = ["-c", "user.name=t", "-c", "user.email=t"];
    let merge =
        Command::new("git").args(who).args(["merge", "-q", "other"]).current_dir(&d.0).output();
    assert!(!merge.unwrap().status.success());
    d.expect("ready", 2, "a.txt2 has a conflict");
}

#[test]
fn an_index_of_another_form_is_read_too() {
    let d = Dir::staged(&[("checks.txt", GOOD), ("a.txt2", "good"), ("a/b/c", "1")]);
    d.git("update-index --index-version 4");
    let tree = d.git("write-tree");
    d.expect("ready", 0, &format!("tree {}, this folder", &tree[..12]));
}

/// Git makes Windows' line ends itself where nothing forbids it, and there they are no change.
#[test]
fn line_ends_count_where_they_are_fixed() {
    let d = Dir::staged(&[
        ("checks.txt", GOOD),
        ("a.txt2", "good\n"),
        ("free.txt", "one\n"),
        (".gitattributes", "*.txt2 text eol=lf\n"),
    ]);
    d.write("free.txt", "one\r\n");
    d.expect("ready", 0, "this folder is exactly what is staged");
    d.write("a.txt2", "good\r\n");
    let text = d.expect("ready", 0, "in a clean copy");
    assert!(text.contains("(a.txt2)"), "{text}");
}

/// Every way in which a run can be less than good.
#[test]
fn nothing_but_success_is_ready() {
    // the failure of a check that was proved before, and whose proof is there again
    let d = Dir::staged(&[("checks.txt", GOOD), ("a.txt2", "good")]);
    d.expect("ready", 0, "READY");
    for (rule, says) in [
        ("=x | cmd /c exit 1 | *.txt2", "1 failed"),
        ("=x | cmd /c echo skipped: this | *.txt2", "1 NOT ALL RUN"),
        ("=x | cmd /c echo more>>a.txt2 | *.txt2", "1 CHANGED MEANWHILE"),
        ("=x | cmd /c echo more>>other.txt | *.txt2", "files changed meanwhile: other.txt"),
    ] {
        d.write("a.txt2", "good");
        let _ = std::fs::remove_file(d.0.join("other.txt"));
        d.write("checks.txt", &format!("{GOOD}{rule}"));
        d.git("add .");
        let text = d.expect("ready", 1, "NOT READY");
        assert!(text.contains(says), "{rule}: {text}");
        let tree = d.git("write-tree");
        d.git(&format!("tag -f t {}", d.git(&format!("commit-tree {tree} -m x"))));
        d.expect("pushed t", 1, "NOT proved");
    }
}

/// `git add -N` only announces a file. A commit would not have it.
#[test]
fn an_announced_file_is_not_staged() {
    let d = Dir::staged(&[("checks.txt", GOOD), ("a.txt2", "good"), ("empty", "")]);
    d.write("b.txt2", "good");
    d.git("add -N b.txt2");
    for _ in 0..2 {
        let text = d.expect("ready", 0, "READY: 1 checks");
        assert!(text.contains("(b.txt2)"), "{text}");
        d.git("update-index --index-version 4"); // now git itself is asked
    }
}

/// A proof of a tree is only as good as those it was made of.
#[test]
fn a_tree_is_not_proved_once_a_part_is_found_wrong() {
    // the rule does not name data.log, so its key lacks it
    let rule = "=one | findstr good data.log | *.x";
    let d = Dir::staged(&[("checks.txt", rule), ("a.x", ""), ("data.log", "good")]);
    d.expect("ready", 0, "READY");
    d.git("commit -q -m one");
    d.expect("pushed", 0, "HEAD was proved");
    d.write("data.log", "bad");
    d.expect("audit 1", 1, "A PROOF WAS WRONG");
    d.expect("pushed", 1, "HEAD was NOT proved");
}

/// Ignored files are no difference, but no check may use one.
#[test]
fn an_ignored_file_helps_no_check() {
    let rule = "=needs | findstr good data.log | *.log";
    let d = Dir::staged(&[("checks.txt", rule), (".gitignore", "*.log\n")]);
    d.write("data.log", "good");
    d.expect("", 0, "1 passed");
    let text = d.expect("ready", 1, "NOT READY");
    assert!(text.contains("(data.log)"), "{text}");
}

/// The clean copy must not see what is only in the folder of the project.
#[test]
fn the_clean_copy_is_outside_the_project() {
    let rule = "=needs | cmd /c dir ..\\..\\..\\only-here | *.x";
    let d = Dir::staged(&[("checks.txt", rule), ("a.x", "")]);
    d.write("only-here", "");
    d.expect("ready", 1, "NOT READY");
    let inside = d.0.join("proofs");
    let out = d.command("ready").env("MURMUR_PROOFS", inside).output().unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("must be outside the project"), "{text}");
}
