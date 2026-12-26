//! Cargo builds again what has a newer time than the last build. Proofs go by content. A file that
//! was replaced by one with an older time (`mv`, `cp -p`, a restored backup) is new for the
//! proofs and old for cargo, which would keep the old program. So before each build every file
//! whose content is not that of the last build gets a new time.
//!
//! What holds after `settle`, for every file: its time is later than the end of every earlier run
//! in which it had another content. Nothing but this program builds in these folders.

use crate::sha::{Id, from_hex, hex};
use crate::tree::Folder;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Where cargo builds the tests, and where the lint puts what it needs.
pub const BUILD: &str = "target/checks/build";
pub const LINT: &str = "target/checks/lint";

/// As Windows counts: 100 ns since 1601.
type Time = i64;
const UNIX: Time = 116_444_736_000_000_000;

pub fn now() -> Time {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    UNIX + (since.as_nanos() / 100) as Time
}

fn note(root: &Path) -> PathBuf {
    root.join("target/checks/built.txt")
}

/// The last run that built something: when it ended, and what the files were.
struct Last {
    end: Time,
    files: BTreeMap<String, (Id, Time)>,
}

impl Last {
    fn read(root: &Path) -> Option<Last> {
        let text = fs::read_to_string(note(root)).ok()?;
        let (body, end) = text.strip_suffix("\nwhole\n")?.split_once('\n').map(|(e, b)| (b, e))?;
        let file = |l: &str| {
            let mut parts = l.splitn(3, ' ');
            let (id, time) = (from_hex(parts.next()?)?, parts.next()?.parse().ok()?);
            Some((parts.next()?.to_string(), (id, time)))
        };
        Some(Last { end: end.parse().ok()?, files: body.lines().filter_map(file).collect() })
    }
}

/// Gives new times where they are needed. True: some changed, so the folder must be read again.
/// `began`: when this run began to look.
pub fn settle(folder: &Folder, files: &BTreeSet<String>, began: Time) -> Result<bool, String> {
    let built = [BUILD, LINT].iter().any(|d| folder.root.join(d).exists());
    if !built {
        return Ok(false);
    }
    // Without a note the last run was ended by force: nobody knows what it built
    let last = Last::read(&folder.root).unwrap_or(Last { end: began, files: BTreeMap::new() });
    let mut changed = false;
    for f in files {
        let time = folder.stamp(f).map_or(0, |s| s.written);
        let same = last.files.get(f).is_some_and(|(id, t)| *id == folder.id(f) && time >= *t);
        if same || time > last.end {
            continue;
        }
        let new = now().max(last.end + 10_000);
        let new = SystemTime::UNIX_EPOCH + Duration::from_nanos((new - UNIX) as u64 * 100);
        fs::OpenOptions::new()
            .write(true)
            .open(folder.root.join(f))
            .and_then(|file| file.set_modified(new))
            .map_err(|e| format!("{f} needs a new time for cargo: {e}"))?;
        changed = true;
    }
    Ok(changed)
}

/// Before the first build of a run: until `close` nothing is known about the last one.
pub fn open(root: &Path) -> Result<(), String> {
    match fs::remove_file(note(root)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("built.txt: {e}")),
        _ => Ok(()),
    }
}

/// After the last build. Files that changed meanwhile are left out: any of their contents may
/// have been built.
pub fn close(before: &Folder, after: &Folder, files: &BTreeSet<String>) -> Result<(), String> {
    let mut text = format!("{}", now());
    for f in files.iter().filter(|f| before.is_same(after, f, false)) {
        let time = after.stamp(f).map_or(0, |s| s.written);
        text += &format!("\n{} {time} {f}", hex(&before.id(f)));
    }
    let file = note(&before.root);
    fs::create_dir_all(file.parent().unwrap())
        .and_then(|()| fs::write(&file, text + "\nwhole\n"))
        .map_err(|e| format!("{}: {e}", file.display()))
}
