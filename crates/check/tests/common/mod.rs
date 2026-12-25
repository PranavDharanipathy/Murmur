//! Small made-up projects to run the built program in.
#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(files: &[(&str, &str)]) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let d = Dir(base.join(format!("check-{}-{n}", std::process::id())));
        fs::create_dir_all(&d.0).unwrap();
        files.iter().for_each(|(f, t)| d.write(f, t));
        d
    }

    /// A git repository with all of these staged.
    pub fn staged(files: &[(&str, &str)]) -> Dir {
        let d = Dir::new(files);
        d.stage();
        d
    }

    pub fn stage(&self) {
        self.git("init -q");
        self.git("config core.autocrlf true");
        self.write(".git/info/exclude", "/target/\n");
        self.git("add .");
    }

    pub fn write(&self, file: &str, text: &str) {
        let p = self.0.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    pub fn git(&self, args: &str) -> String {
        let me = ["-c", "user.name=t", "-c", "user.email=t"];
        let out = Command::new("git").args(me).args(args.split(' ')).current_dir(&self.0).output();
        let out = out.unwrap();
        assert!(out.status.success(), "{args}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Its proofs are its own, so that every test begins without any.
    pub fn proofs(&self) -> PathBuf {
        self.0.with_extension("proofs")
    }

    pub fn command(&self, args: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_check"));
        c.args(args.split_whitespace()).current_dir(&self.0).env("MURMUR_PROOFS", self.proofs());
        c
    }

    pub fn check(&self, args: &str) -> (i32, String) {
        let out = self.command(args).output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        (out.status.code().unwrap(), String::from_utf8_lossy(&text).into_owned())
    }

    #[track_caller]
    pub fn expect(&self, args: &str, code: i32, summary: &str) -> String {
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
        let _ = fs::remove_dir_all(self.proofs());
    }
}

/// A check that passes for every file with "good" in it.
pub const GOOD: &str = "*.txt2 | findstr good {} |\n";
