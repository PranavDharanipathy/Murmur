//! Where this program is, for messages that name it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The installer puts this file next to the program: see docs/install.ps1.
const NOTE: &str = "murmur-install.txt";
const INSTALLER: &str = "https://pranavdharanipathy.github.io/Murmur/install.ps1";

/// What to type to start this program: `murmur`, or the whole path if that would start nothing or
/// another program.
pub fn command() -> String {
    let Ok(program) = std::env::current_exe() else { return "murmur".into() };
    let get = |name| std::env::var_os(name).unwrap_or_default();
    match first(&get("PATH"), &get("PATHEXT").to_string_lossy()) {
        Some(found) if same(&found, &program) => "murmur".into(),
        _ => typed(&program.display().to_string()),
    }
}

/// The program that a console starts for the word `murmur`.
fn first(path: &OsStr, ends: &str) -> Option<PathBuf> {
    let ends: Vec<&str> = match cfg!(windows) {
        true if ends.is_empty() => vec![".exe"],
        true => ends.split(';').filter(|e| !e.is_empty()).collect(),
        false => vec![""],
    };
    std::env::split_paths(path)
        .filter(|folder| !folder.as_os_str().is_empty())
        .flat_map(|folder| ends.iter().map(move |end| folder.join(format!("murmur{end}"))))
        .find(|file| file.is_file())
}

fn same(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    real(a).is_some_and(|a| Some(a) == real(b))
}

/// A path as PowerShell takes it for a command. Without odd characters, cmd takes it too.
fn typed(path: &str) -> String {
    if path.chars().all(|c| c.is_alphanumeric() || r"\/:._-".contains(c)) {
        path.into()
    } else {
        format!("& {}", quoted(path))
    }
}

/// For PowerShell, which takes curved quotation marks for straight ones.
fn quoted(path: &str) -> String {
    let twice = |c: char| "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c).then_some(c);
    let text: String = path.chars().flat_map(|c| twice(c).into_iter().chain([c])).collect();
    format!("'{text}'")
}

/// How to delete the program itself.
pub fn how_to_delete() -> Option<String> {
    let program = std::env::current_exe().ok()?;
    let usual = std::env::var_os("LOCALAPPDATA")
        .map(|local| PathBuf::from(local).join("Programs").join("Murmur"));
    Some(deletes(&program, usual.as_deref()))
}

fn deletes(program: &Path, usual: Option<&Path>) -> String {
    let shown = crate::folders::shown(program);
    let folder = program.parent().unwrap_or(program);
    if !folder.join(NOTE).is_file() {
        return format!("The program itself is {shown}. You can delete it.");
    }
    let to = match usual.is_some_and(|usual| same(usual, folder)) {
        true => String::new(),
        false => format!(" -To {}", quoted(&folder.display().to_string())),
    };
    format!(
        "The program itself is still there: {shown}\nTo delete it and its entry in your PATH, run \
         this in PowerShell:\n  & ([scriptblock]::Create((irm {INSTALLER}))) -Uninstall{to}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::tests::folder;

    #[cfg(windows)]
    #[test]
    fn the_first_murmur_of_the_path_counts() {
        let all = folder("path");
        for name in ["a", "b", "c"] {
            std::fs::create_dir(all.join(name)).unwrap();
        }
        for name in ["b/murmur.cmd", "b/murmur.exe", "c/murmur.exe"] {
            std::fs::write(all.join(name), "").unwrap();
        }
        let find = |names: &[&str], ends| {
            let path = std::env::join_paths(names.iter().map(|n| all.join(n))).unwrap();
            first(&path, ends)
        };
        let ends = ".COM;.EXE;.CMD";
        assert_eq!(find(&["a"], ends), None);
        assert!(same(&find(&["a", "b", "c"], ends).unwrap(), &all.join("b/murmur.exe")));
        assert!(same(&find(&["b"], ".CMD;.EXE").unwrap(), &all.join("b/murmur.cmd")));
        assert!(same(&find(&["c", "b"], "").unwrap(), &all.join("c/murmur.exe")));
        assert!(!same(&all.join("a/murmur.exe"), &all.join("a/murmur.exe"))); // not there
        assert_eq!(first(OsStr::new(""), ends), None);
    }

    #[test]
    fn a_path_can_be_typed() {
        assert_eq!(typed("D:\\Zo\u{eb}-1\\murmur.exe"), "D:\\Zo\u{eb}-1\\murmur.exe");
        assert_eq!(typed(r"D:\it's a\murmur.exe"), r"& 'D:\it''s a\murmur.exe'");
        assert_eq!(typed("D:\\it\u{2019}s"), "& 'D:\\it\u{2019}\u{2019}s'");
    }

    #[test]
    fn the_installer_deletes_what_it_installed() {
        let all = folder("installed it's");
        let program = all.join("murmur.exe");
        std::fs::write(&program, "").unwrap();
        assert!(deletes(&program, None).ends_with("murmur.exe. You can delete it."));
        std::fs::write(all.join(NOTE), "").unwrap();
        assert!(deletes(&program, Some(&all)).ends_with(" -Uninstall"));
        let other = deletes(&program, Some(&all.join("elsewhere")));
        assert!(other.contains(" -Uninstall -To '") && other.contains("it''s"), "{other}");
    }
}
