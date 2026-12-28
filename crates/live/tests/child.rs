//! The program from outside: an engine in another process, and a short replay of invented sound.

use live::child::Child;
use live::work::Engine;
use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_live");

#[test]
fn another_program_can_be_the_engine() {
    let mut child = Child::open(&[PROGRAM.into(), "echo".into()], false).unwrap();
    child.begin();
    assert_eq!(child.ahead(&[0.1; 100_000]).unwrap(), "heard 100000");
    assert_eq!(child.first(&[0.1; 5], true).unwrap(), ("heard 5".into(), true));
    assert!(child.awake().is_ok());
    assert_eq!(child.settle(&[]).unwrap_err(), "nothing to hear");
    assert_eq!(child.settle(&[0.1; 7]).unwrap(), "heard 7"); // it still works
}

#[test]
fn a_program_that_is_no_engine_is_refused() {
    assert!(Child::open(&["surely-no-such-program".into()], false).is_err());
    assert!(Child::open(&[PROGRAM.into(), "help".into()], true).is_err());
    assert!(Child::open(&[], false).is_err());
}

#[test]
fn wrong_arguments_are_explained_and_never_start_the_microphone() {
    for (args, says) in [
        (&["dictate", "model"][..], "only works in a console"),
        (&["replay", "set"], "no such"),
        (&["replay", "set", "--rule", "x"], "unknown rule"),
        (&["replay", "set", "--awake", "x"], "not a number"),
        (&["replay", "set", "--awkae", "1"], "unknown option"),
        (&["replay", "set", "--count"], "needs a value"),
        (&["replay"], "usage"),
        (&[], "usage"),
    ] {
        let run = Command::new(PROGRAM).args(args).stdin(std::process::Stdio::null()).output();
        let run = run.unwrap();
        let text = String::from_utf8_lossy(&run.stderr).to_lowercase();
        assert!(!run.status.success());
        // Windows words its own errors in the person's language
        assert!(text.contains(says) || says == "no such" && text.contains("set.json"), "{text}");
    }
}
