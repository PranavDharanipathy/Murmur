//! What Murmur made in its home folder. Nothing else there is ever changed or deleted: the folder
//! may be one that a person chose, with other things in it. A name goes into the notes before
//! the file or folder is made, so that nothing is forgotten when the computer stops in between.

use crate::end::{Code, Result, Stop, of_file};
use crate::folders::{COMPILER, KERNELS, MODEL, Place, shown};
use std::collections::BTreeSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const NOTES: &str = "murmur-files.txt";
const TITLE: &str = "What Murmur made here. `murmur uninstall` deletes only this.\n";
pub const LOCK: &str = "murmur-setup.lock";

pub struct Made {
    home: PathBuf,
    /// Folders by their name, files as folder/name, and `.` for the home folder itself.
    pub names: BTreeSet<String>,
}

/// Whether this is a note as Murmur writes them. Any others are left alone.
fn known(line: &str) -> bool {
    let folder = |name: &str| [MODEL, COMPILER, KERNELS].contains(&name);
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    match line.split_once('/') {
        None => line == "." || folder(line),
        Some((of, name)) => {
            folder(of) && !name.is_empty() && !name.starts_with('.') && name.chars().all(plain)
        }
    }
}

impl Made {
    pub fn read(home: &Path) -> Made {
        let text = std::fs::read_to_string(home.join(NOTES)).unwrap_or_default();
        // another file with this name has another first line
        let rest = text.strip_prefix(TITLE).unwrap_or_default();
        let names = rest.lines().map(str::trim).filter(|l| known(l)).map(String::from).collect();
        Made { home: home.into(), names }
    }

    pub fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// Call this before the thing is made.
    pub fn note(&mut self, name: &str) -> Result<()> {
        debug_assert!(known(name));
        if self.has(name) {
            return Ok(());
        }
        let path = self.home.join(NOTES);
        if std::fs::read_to_string(&path).is_ok_and(|t| !t.is_empty() && !t.starts_with(TITLE)) {
            let what = format!(
                "{} is not Murmur's file, but it has a name that Murmur needs",
                shown(&path)
            );
            return Err(Stop::new(Code::Unexpected, what, "move it away, or set MURMUR_HOME"));
        }
        let write = || {
            let mut file = OpenOptions::new().append(true).create(true).open(&path)?;
            if file.metadata()?.len() == 0 {
                file.write_all(TITLE.as_bytes())?;
            }
            file.write_all(format!("{name}\n").as_bytes())?;
            file.sync_all()
        };
        write().map_err(|e| of_file("writing", &path, &e))?;
        self.names.insert(name.into());
        Ok(())
    }

    /// Makes the home folder.
    pub fn begin(home: &Path) -> Result<Made> {
        if home.is_dir() {
            return Ok(Made::read(home));
        }
        std::fs::create_dir_all(home).map_err(|e| of_file("creating", home, &e))?;
        let mut made = Made::read(home);
        made.note(".")?;
        Ok(made)
    }

    /// Makes a folder in the home folder.
    pub fn folder(&mut self, name: &str) -> Result<PathBuf> {
        let path = self.home.join(name);
        if !path.is_dir() {
            self.note(name)?;
            std::fs::create_dir(&path)
                .or_else(|e| if path.is_dir() { Ok(()) } else { Err(e) })
                .map_err(|e| of_file("creating", &path, &e))?;
        }
        Ok(path)
    }
}

/// Makes the folder for the kernels, if it is Murmur's own.
pub fn ready_for_kernels(home: &Path, kernels: &Place) -> Result<()> {
    if kernels.own && !kernels.at.is_dir() {
        Made::begin(home)?.folder(KERNELS)?;
    }
    Ok(())
}

/// Whether the engine makes files with this name in the folder for kernels. Nobody else would.
pub fn is_of_engine(name: &str) -> bool {
    let hex = |s: &str| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // written aside under the number of the program
    let aside = name.strip_suffix(".part").and_then(|n| n.rsplit_once('.'));
    let (stem, bare) = match aside {
        Some((stem, program)) if number(program) => (stem, true),
        _ => (name, false),
    };
    let of = |start: &str, end: &str| {
        let rest = stem.strip_prefix(start)?;
        if bare { Some(rest) } else { rest.strip_suffix(end) }
    };
    of("kernels-", ".cubin").is_some_and(hex)
        || of("pairs-", ".bin")
            .and_then(|r| r.split_once('-'))
            .is_some_and(|(count, print)| number(count) && hex(print))
}

/// Only one setup or uninstall works at a time. Windows ends the lock with the program that has
/// it, however that ends.
pub struct Lock {
    _file: File,
    #[cfg(not(windows))]
    path: PathBuf,
}

/// Other systems do not delete the file by themselves.
#[cfg(not(windows))]
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Lock {
    /// None: another program has it.
    pub fn take(home: &Path) -> Result<Option<Lock>> {
        let path = home.join(LOCK);
        // the lock is always empty, and goes with the program
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > 0 || m.is_dir()) {
            let what = format!(
                "{} is not Murmur's file, but it has a name that Murmur needs",
                shown(&path)
            );
            return Err(Stop::new(
                Code::Files,
                what,
                "move it away, then run the same command again",
            ));
        }
        let mut open = OpenOptions::new();
        open.write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const DELETE_WITH_THE_PROGRAM: u32 = 0x0400_0000;
            open.share_mode(0).custom_flags(DELETE_WITH_THE_PROGRAM);
        }
        let mut tries = 0;
        loop {
            let e = match open.open(&path) {
                #[cfg(not(windows))]
                Ok(file) if file.try_lock().is_err() => return Ok(None),
                #[cfg(not(windows))]
                Ok(file) => return Ok(Some(Lock { _file: file, path })),
                #[cfg(windows)]
                Ok(file) => return Ok(Some(Lock { _file: file })),
                Err(e) => e,
            };
            match e.raw_os_error() {
                Some(32) if cfg!(windows) => return Ok(None),
                // The file is about to go, or nobody may write here
                Some(5 | 303) if cfg!(windows) && tries < 20 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                _ => return Err(of_file("creating", &path, &e)),
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An empty folder for one test, deleted with this.
    pub struct Folder(PathBuf);

    impl std::ops::Deref for Folder {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            // a virus scanner may still hold something in it for a moment
            for _ in 0..40 {
                if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            // the last one takes the folder of all tests with it
            let _ = self.0.parent().map(std::fs::remove_dir);
        }
    }

    /// Deletes what tests left that were stopped an hour ago or earlier.
    fn clear(all: &Path) {
        for entry in std::fs::read_dir(all).into_iter().flatten().flatten() {
            let age = entry.metadata().and_then(|m| m.modified()).ok().map(|t| t.elapsed());
            if age.is_some_and(|a| a.is_ok_and(|a| a.as_secs() > 3600)) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    pub fn folder(name: &str) -> Folder {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let (program, count) = (std::process::id(), COUNT.fetch_add(1, Relaxed));
        let all = std::env::temp_dir().join("murmur-tests");
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| clear(&all));
        let path = all.join(format!("{program}-{count}-{name} \u{e9}\u{4e2d}"));
        // another test may just have deleted the folder of all
        assert!((0..100).any(|_| std::fs::create_dir_all(&path).is_ok()), "{}", path.display());
        Folder(path)
    }

    #[test]
    fn notes_come_back_and_strange_ones_are_ignored() {
        let all = folder("notes");
        let home = all.join("home");
        let mut made = Made::begin(&home).unwrap();
        made.folder(MODEL).unwrap();
        made.folder(MODEL).unwrap();
        made.note("model/a.txt.part").unwrap();
        let mut text = std::fs::read_to_string(home.join(NOTES)).unwrap();
        text += "model/../../x\nmodel/a/b\nother/x\nC:/x\nmodel/\nmodel/..\nmodel/C:x\nmodel\\x\n";
        std::fs::write(home.join(NOTES), text).unwrap();
        let names: Vec<String> = Made::read(&home).names.into_iter().collect();
        assert_eq!(names, [".", "model", "model/a.txt.part"]);
        std::fs::write(home.join(NOTES), "somebody's list\nmodel\nmodel/a\n").unwrap();
        let mut strange = Made::read(&home);
        assert!(strange.names.is_empty() && strange.note("model").is_err());
        // folders that were there before are not Murmur's
        let old = folder("old");
        std::fs::create_dir(old.join(MODEL)).unwrap();
        let mut made = Made::begin(&old).unwrap();
        made.folder(MODEL).unwrap();
        assert!(made.names.is_empty() && !old.join(NOTES).exists());
    }

    #[test]
    fn knows_the_engines_files() {
        for name in [
            "kernels-0123456789abcdef.cubin",
            "pairs-8-0123456789abcdef.bin",
            "kernels-0123456789abcdef.77.part",
            "pairs-8-0123456789abcdef.77.part",
        ] {
            assert!(is_of_engine(name), "{name}");
        }
        for name in [
            "kernels.cubin",
            "kernels-mine.cubin",
            "kernels-0123456789abcdef.txt",
            "kernels-0123456789abcdef",
            "pairs-0123456789abcdef.bin",
            "pairs-8-0123456789abcdef.part",
            "notes.txt",
            ".part",
            "",
        ] {
            assert!(!is_of_engine(name), "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn one_at_a_time() {
        let home = folder("lock");
        let first = Lock::take(&home).unwrap();
        assert!(first.is_some());
        assert!(Lock::take(&home).unwrap().is_none());
        drop(first);
        assert!(!home.join(LOCK).exists());
        assert!(Lock::take(&home).unwrap().is_some());
        assert!(Lock::take(&home.join("none")).is_err());
        std::fs::write(home.join(LOCK), "mine").unwrap();
        assert!(Lock::take(&home).is_err() && home.join(LOCK).exists());
    }
}
