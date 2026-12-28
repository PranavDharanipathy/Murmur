//! Deletes what Murmur made in its home folder, and nothing else: only files that its notes name,
//! and kernels, whose names nobody else gives. Folders go only if Murmur made them and they are
//! empty. Nothing is ever deleted with all that is in it.

use crate::end::{Code, Result, Stop};
use crate::folders::{COMPILER, Folders, KERNELS, MODEL, shown};
use crate::made::{LOCK, Lock, Made, NOTES, is_of_engine};
use crate::setup::{agrees, size};
use crate::{itself, say};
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

/// Those of the folders that will be empty, and so go. The others hold something else.
fn emptied(plan: &Plan) -> Vec<&PathBuf> {
    let mut go: Vec<&PathBuf> = vec![];
    for folder in &plan.folders {
        let goes = |path: PathBuf| {
            plan.files.contains(&path) || go.contains(&&path) || path.ends_with(LOCK)
        };
        let all = std::fs::read_dir(folder).and_then(|entries| {
            entries.map(|e| e.map(|e| goes(e.path()))).collect::<std::io::Result<Vec<_>>>()
        });
        if all.is_ok_and(|all| all.iter().all(|goes| *goes)) {
            go.push(folder);
        }
    }
    go
}

/// Such as `9 files (1024 MB) and 3 folders`.
fn count(files: usize, bytes: u64, folders: usize) -> String {
    let some = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let files = (files > 0).then(|| format!("{} ({})", some(files, "file"), size(bytes)));
    let folders = (folders > 0).then(|| some(folders, "folder"));
    files.into_iter().chain(folders).collect::<Vec<_>>().join(" and ")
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
    let folders = emptied(&first);
    if first.files.is_empty() && folders.is_empty() {
        say::err(format!("There are no Murmur files in {}.", shown(home)));
        return Ok(());
    }
    say::err(format!(
        "This {} delete {} from {}:",
        if dry_run { "would" } else { "will" },
        count(first.files.len(), first.bytes, folders.len()),
        shown(home)
    ));
    for path in first.files.iter().chain(folders) {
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
    if let Some(how) = itself::how_to_delete() {
        say::err(how);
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
    fn only_folders_that_go_are_listed() {
        let all = folder("listed");
        let home = all.join("Murmur");
        fill(&home);
        let listed = |keep_model| {
            let plan = plan(&home, keep_model);
            let name = |p: &&PathBuf| p.strip_prefix(&*all).unwrap().display().to_string();
            emptied(&plan).iter().map(name).collect::<Vec<_>>().join(" ").replace('\\', "/")
        };
        let _lock = Lock::take(&home).unwrap();
        assert_eq!(listed(false), "Murmur/model Murmur/compiler Murmur/kernels Murmur");
        assert_eq!(listed(true), "Murmur/compiler Murmur/kernels");
        // with a file of somebody in it, a folder stays, and the one around it too
        std::fs::write(home.join("compiler/letter.txt"), "theirs").unwrap();
        assert_eq!(listed(false), "Murmur/model Murmur/kernels");
    }

    #[test]
    fn files_and_folders_are_counted_apart() {
        assert_eq!(count(9, 5_000_000, 3), "9 files (5 MB) and 3 folders");
        assert_eq!(
            (count(1, 5, 0), count(0, 0, 1)),
            ("1 file (5 bytes)".into(), "1 folder".into())
        );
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
