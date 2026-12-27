//! The program itself, as other programs call it. Nothing here needs a card or a network.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

/// A home folder of its own, deleted with this.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let name = format!("murmur-cli-{}-{name} \u{e9}\u{4e2d}", std::process::id());
        let home = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&home).unwrap();
        Home(home)
    }

    fn murmur(&self, args: &[&str]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_murmur"));
        for name in ["MURMUR_MODEL", "MURMUR_NVRTC", "MURMUR_CACHE", "MURMUR_DOWNLOADS"] {
            c.env_remove(name);
        }
        c.env("MURMUR_HOME", self.0.join("home")).args(args).stdin(Stdio::null());
        c.output().unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn texts(o: &Output) -> (Option<i32>, String, String) {
    let text = |b: &[u8]| String::from_utf8(b.to_vec()).unwrap();
    (o.status.code(), text(&o.stdout), text(&o.stderr))
}

#[test]
fn help_and_version_go_to_the_standard_output() {
    let home = Home::new("help");
    let (code, out, err) = texts(&home.murmur(&["--version"]));
    let version = concat!("murmur ", env!("CARGO_PKG_VERSION"), "\n");
    assert_eq!((code, &*out, &*err), (Some(0), version, ""));
    let (code, out, _) = texts(&home.murmur(&["setup", "--help"]));
    assert!(code == Some(0) && out.starts_with("usage: murmur setup"));
}

/// People start the program from their Downloads folder, where a website may have put anything.
#[cfg(windows)]
#[test]
fn libraries_beside_the_program_are_not_loaded() {
    let home = Home::new("planted");
    let program = home.0.join("murmur.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_murmur"), &program).unwrap();
    // a library of Windows that has none of the functions which these names promise
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    for folder in [home.0.clone(), home.0.join("murmur.exe.local")] {
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["winhttp", "winmm", "bcryptprimitives", "nvcuda", "nvml", "mfplat"] {
            let to = folder.join(format!("{name}.dll"));
            std::fs::copy(system.join("shfolder.dll"), to).unwrap();
        }
        let run = Command::new(&program).arg("--version").current_dir(&home.0).output().unwrap();
        assert_eq!(run.status.code(), Some(0), "{}", folder.display());
    }
}

#[test]
fn mistakes_have_their_numbers_and_the_next_command() {
    let home = Home::new("mistakes");
    let text = home.0.join("letter.wav");
    std::fs::write(&text, "Dear all").unwrap();
    let letter = text.to_str().unwrap();
    for (args, number) in [
        (&[][..], 2),
        (&["sing"], 2),
        (&["transcribe"], 2),
        (&["transcribe", "none.wav"], 5),
        (&["transcribe", letter], 5),
        (&["transcribe", letter, "--output", letter], 2),
        (&["transcribe", letter, "--names", "none.txt"], 2),
        // no console: the microphone must stay off
        (&["dictate"], 2),
        (&["dictate", "--texts"], 2),
    ] {
        let (code, out, err) = texts(&home.murmur(args));
        assert_eq!((code, &*out), (Some(number), ""), "{args:?} {err}");
        assert!(args.is_empty() || err.contains("error: ") && err.contains("next:  "), "{err}");
    }
    assert_eq!(std::fs::read_to_string(&text).unwrap(), "Dear all");
    let (code, out, _) = texts(&home.murmur(&["transcribe", "--json", letter]));
    let line: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!((code, &line["schema"], &line["code"]), (Some(5), &1.into(), &5.into()));
    // nothing was made on the way
    assert!(!home.0.join("home").exists());
}

#[test]
fn uninstall_without_anything_to_delete() {
    let home = Home::new("uninstall");
    std::fs::create_dir(home.0.join("home")).unwrap();
    std::fs::write(home.0.join("home/letter.txt"), "mine").unwrap();
    for args in [&["uninstall", "--dry-run"][..], &["uninstall", "--yes"], &["uninstall"]] {
        assert_eq!(home.murmur(args).status.code(), Some(0), "{args:?}");
    }
    assert!(home.0.join("home/letter.txt").exists());
}
