//! Deletes what Murmur made in its home folder, and nothing else: only files that its notes name,
//! and kernels, whose names nobody else gives. Folders go only if Murmur made them and they are
//! empty. Nothing is ever deleted with all that is in it.

use crate::end::{Code, Result, Stop};
use crate::folders::{COMPILER, Folders, KERNELS, MODEL, shown};
use crate::made::{Lock, Made, NOTES, is_of_engine};
use crate::say;
use crate::setup::{agrees, size};
use std::path::{Path, PathBuf};

/// What would go.
#[derive(Default)]
struct Plan {
    files: Vec<PathBuf>,
    bytes: u64,
    /// The inner ones first.
    folders: Vec<PathBuf>,
}

/// A real file or folder, not a link to one elsewhere: that would be somebody else's idea.
fn is_plain(path: &Path, folder: bool) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| if folder { m.is_dir() } else { m.is_file() })
}

fn plan(home: &Path, keep_model: bool) -> Plan {
    let made = Made::read(home);
    let mut plan = Plan::default();
    let mut add = |path: PathBuf| {
        if is_plain(&path, false) {
            plan.bytes += std::fs::metadata(&path).map_or(0, |m| m.len());
            plan.files.push(path);
        }
    };
    // Behind a link are files of another place, perhaps with the same names
    let kept = |folder: &str| keep_model && folder == MODEL || !is_plain(&home.join(folder), true);
    for name in &made.names {
        if let Some((folder, file)) = name.split_once('/')
            && !kept(folder)
        {
            add(home.join(folder).join(file));
        }
    }
    let kernels = home.join(KERNELS);
    let entries = (!kept(KERNELS)).then(|| std::fs::read_dir(&kernels));
    for entry in entries.into_iter().flatten().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(is_of_engine) {
            add(entry.path());
        }
    }
    for name in [MODEL, COMPILER, KERNELS] {
        let path = home.join(name);
        if made.has(name) && !kept(name) {
            plan.folders.push(path);
        }
    }
    if !keep_model && is_plain(&home.join(NOTES), false) && !made.names.is_empty() {
        plan.files.push(home.join(NOTES));
        if made.has(".") {
            plan.folders.push(home.into());
        }
    }
    plan
}

pub fn run(yes: bool, keep_model: bool, dry_run: bool) -> Result<()> {
    let folders = Folders::find()?;
    let home = &folders.home;
    for (place, name) in [
        (&folders.model, "MURMUR_MODEL"),
        (&folders.compiler, "MURMUR_NVRTC"),
        (&folders.kernels, "MURMUR_CACHE"),
    ] {
        if !place.own {
            say::err(format!(
                "note:  {} is kept, because you chose it with {name}",
                shown(&place.at)
            ));
        }
    }
    let first = plan(home, keep_model);
    if first.files.is_empty() && first.folders.is_empty() {
        say::err(format!("There are no Murmur files in {}.", shown(home)));
        return Ok(());
    }
    say::err(format!(
        "This {} delete {} files ({}) from {}:",
        if dry_run { "would" } else { "will" },
        first.files.len(),
        size(first.bytes),
        shown(home)
    ));
    for path in first.files.iter().chain(&first.folders) {
        say::err(format!("  {}", shown(path)));
    }
    if dry_run {
        say::err("Nothing was deleted.");
        return Ok(());
    }
    let next = "show the person `murmur uninstall --dry-run`, ask, then: murmur uninstall --yes";
    if !agrees("Delete them?", yes, "uninstall", next)? {
        say::err("Nothing was deleted.");
        return Ok(());
    }
    let Some(lock) = Lock::take(home)? else {
        let what = "`murmur setup` or `murmur uninstall` is running for this folder";
        return Err(Stop::new(
            Code::Unexpected,
            what,
            "wait until it has finished, then run `murmur uninstall`",
        ));
    };
    let left = delete(home, plan(home, keep_model), lock);
    if let Some((path, e)) = left.first() {
        let what =
            format!("{} files could not be deleted, such as {}: {e}", left.len(), shown(path));
        let next = "close all programs that use Murmur, then run `murmur uninstall` again";
        return Err(Stop::new(Code::Unexpected, what, next));
    }
    say::err("Done.");
    if home.is_dir() && !keep_model {
        say::err(format!(
            "{} was kept: it contains other files, or it existed before.",
            shown(home)
        ));
    }
    if let Ok(program) = std::env::current_exe() {
        say::err(format!("The program itself is {}. You can delete it.", shown(&program)));
    }
    Ok(())
}

/// Returns what could not be deleted. The notes go last, and only if nothing is left.
fn delete(home: &Path, plan: Plan, lock: Lock) -> Vec<(PathBuf, std::io::Error)> {
    let notes = home.join(NOTES);
    let mut left = vec![];
    for path in plan.files.iter().filter(|p| **p != notes) {
        if let Err(e) = std::fs::remove_file(path)
            && path.exists()
        {
            left.push((path.clone(), e));
        }
    }
    drop(lock); // its file must be gone before the folder can go
    if left.is_empty() && plan.files.contains(&notes) {
        let _ = std::fs::remove_file(&notes);
    }
    for path in &plan.folders {
        let _ = std::fs::remove_dir(path); // only works on an empty one
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::tests::folder;

    /// All files and folders below, by their names.
    fn tree(at: &Path) -> Vec<String> {
        let mut out = vec![];
        for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let name = entry.file_name().into_string().unwrap();
            out.extend(tree(&entry.path()).into_iter().map(|n| format!("{name}/{n}")));
            out.push(name);
        }
        out.sort();
        out
    }

    const KERNEL: &str = "kernels/kernels-0123456789abcdef.cubin";

    fn fill(home: &Path) {
        let mut made = Made::begin(home).unwrap();
        for name in [MODEL, COMPILER, KERNELS] {
            made.folder(name).unwrap();
        }
        for name in ["model/a", "model/b.part", "compiler/c.dll"] {
            made.note(name).unwrap();
            std::fs::write(home.join(name), "x").unwrap();
        }
        made.note("model/never-came").unwrap();
        std::fs::write(home.join(KERNEL), "x").unwrap();
    }

    fn uninstall(home: &Path, keep_model: bool) -> usize {
        delete(home, plan(home, keep_model), Lock::take(home).unwrap().unwrap()).len()
    }

    #[test]
    fn everything_of_murmurs_goes() {
        let all = folder("all");
        let home = all.join("Murmur");
        fill(&home);
        assert_eq!(uninstall(&home, false), 0);
        assert!(!home.exists() && all.exists());
        assert!(plan(&home, false).files.is_empty());
    }

    #[test]
    fn the_model_may_stay() {
        let all = folder("keep");
        let home = all.join("Murmur");
        fill(&home);
        assert_eq!(uninstall(&home, true), 0);
        assert_eq!(tree(&home), ["model", "model/a", "model/b.part", NOTES]);
        // and goes the next time
        assert_eq!(uninstall(&home, false), 0);
        assert!(!home.exists());
    }

    #[test]
    fn nothing_of_anybody_else_goes() {
        // a folder that a person already used, with names like Murmur's
        let home = folder("shared");
        let theirs = [
            "letter.txt",
            "kernels/mine.cubin",
            "kernels/kernels-notes.txt",
            "model/config.json",
            "model/sub/a",
            "compiler/a",
        ];
        for name in theirs {
            std::fs::create_dir_all(home.join(name).parent().unwrap()).unwrap();
            std::fs::write(home.join(name), "theirs").unwrap();
        }
        let before = tree(&home);
        fill(&home);
        assert_eq!(uninstall(&home, false), 0);
        assert_eq!(tree(&home), before);
        // without notes nothing goes at all
        assert_eq!(uninstall(&home, false), 0);
        assert_eq!(tree(&home), before);
    }

    #[test]
    fn notes_from_elsewhere_reach_nothing_outside() {
        let all = folder("outside");
        let home = all.join("home");
        fill(&home);
        std::fs::write(all.join("letter.txt"), "theirs").unwrap();
        let notes = std::fs::read_to_string(home.join(NOTES)).unwrap();
        let more = "model/../../letter.txt\n../letter.txt\nmodel/..\\..\\letter.txt\n";
        std::fs::write(home.join(NOTES), notes + more).unwrap();
        assert_eq!(uninstall(&home, false), 0);
        assert_eq!(tree(&all), ["letter.txt"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_in_use_is_told_and_can_go_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let all = folder("used");
        let home = all.join("Murmur");
        fill(&home);
        let open =
            std::fs::OpenOptions::new().read(true).share_mode(1).open(home.join("compiler/c.dll"));
        assert_eq!(uninstall(&home, false), 1);
        assert_eq!(tree(&home), ["compiler", "compiler/c.dll", NOTES]);
        drop(open);
        assert_eq!(uninstall(&home, false), 0);
        assert!(!home.exists());
    }
}
