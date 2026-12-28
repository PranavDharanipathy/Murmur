//! How the program ends. The numbers are promised to people who call it from other programs.

use serde_json::{Value, json};
use std::path::PathBuf;

/// Every line of JSON has this. It goes up when a field changes its meaning or goes away.
pub const SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Code {
    Unexpected = 1,
    Arguments = 2,
    Card = 3,
    Files = 4,
    Sound = 5,
    Network = 6,
    Microphone = 7,
    Stopped = 130,
}

/// What is wrong, and what to do about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub code: Code,
    pub what: String,
    /// The next command, or a short piece of advice.
    pub next: String,
    /// A file with text that was written before. Its whole path is told, so that it can be used.
    pub kept: Option<PathBuf>,
}

pub type Result<T> = std::result::Result<T, Stop>;

impl Stop {
    pub fn new(code: Code, what: impl Into<String>, next: impl Into<String>) -> Stop {
        Stop { code, what: what.into(), next: next.into(), kept: None }
    }

    /// Something that no command helps against.
    pub fn odd(what: impl Into<String>) -> Stop {
        Stop::new(Code::Unexpected, what, "murmur doctor")
    }

    pub fn arguments(what: impl Into<String>, command: &str) -> Stop {
        let next = if command.is_empty() {
            "murmur --help".into()
        } else {
            format!("murmur {command} --help")
        };
        Stop::new(Code::Arguments, what, next)
    }

    pub fn json(&self) -> Value {
        let (code, what, next) = (self.code as u8, &self.what, &self.next);
        let mut line =
            json!({"schema": SCHEMA, "type": "error", "code": code, "message": what, "next": next});
        if let Some(kept) = &self.kept {
            line["kept"] = json!(kept.display().to_string());
        }
        line
    }
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "error: {}\nnext:  {}", self.what, self.next)?;
        self.kept.iter().try_for_each(|kept| write!(f, "\nkept:  {}", kept.display()))
    }
}

/// A file error with the file's name.
pub fn of_file(what: &str, path: &std::path::Path, e: &std::io::Error) -> Stop {
    let path = crate::folders::shown_file(path);
    if e.kind() == std::io::ErrorKind::StorageFull {
        return Stop::new(
            Code::Unexpected,
            format!("the disk is full ({what} {path})"),
            "free some disk space, then run the same command again",
        );
    }
    Stop::odd(format!("{what} {path} failed: {e}"))
}
