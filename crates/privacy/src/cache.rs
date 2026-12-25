//! Remembers what was found clean, so that it need not be read again.
//!
//! An entry is the id of a file's content or of a commit, and git makes these ids from the
//! content. All entries belong to one key, made from everything else that decides the result: this
//! program's source, the personal settings, the names of user and computer, and git's notes about
//! a shortened history. With another key, or if a single byte of the file is wrong, it is as if
//! there were no cache. Findings are never remembered, so they are looked for each time.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::{fs, process};

use crate::settings::is_hex;
use crate::sha256;

/// Every source file whose change could change a result
const SOURCE: [&str; 9] = [
    include_str!("cache.rs"),
    include_str!("git.rs"),
    include_str!("install.rs"),
    include_str!("main.rs"),
    include_str!("rules.rs"),
    include_str!("scan.rs"),
    include_str!("settings.rs"),
    include_str!("sha256.rs"),
    include_str!("who.rs"),
];

/// Tells one version of this program from another.
pub fn version() -> String {
    key(&SOURCE)
}

/// The parts are counted, so that moving text from one to the next changes the key.
pub fn key(parts: &[&str]) -> String {
    let all: String = parts.iter().map(|p| format!("{}\n{p}", p.len())).collect();
    sha256::hex(all.as_bytes())
}

pub struct Cache {
    /// None to remember nothing
    file: Option<PathBuf>,
    key: String,
    blobs: HashSet<String>,
    /// Commits without any finding in their text, file names and files, and the number of files
    commits: HashMap<String, u64>,
    changed: bool,
}

impl Cache {
    pub fn none() -> Cache {
        let (blobs, commits) = Default::default();
        Cache { file: None, key: String::new(), blobs, commits, changed: false }
    }

    pub fn open(file: PathBuf, key: String) -> Cache {
        let mut cache = Cache { file: Some(file), key, ..Cache::none() };
        let text = cache.file.as_ref().and_then(|f| fs::read_to_string(f).ok());
        if let Some((blobs, commits)) = text.and_then(|t| cache.parse(&t)) {
            (cache.blobs, cache.commits) = (blobs, commits);
        }
        cache
    }

    fn parse(&self, text: &str) -> Option<(HashSet<String>, HashMap<String, u64>)> {
        let (mut blobs, mut commits) = (HashSet::new(), HashMap::new());
        let (body, sum) = text.strip_suffix('\n')?.rsplit_once('\n')?;
        if sum != sha256::hex(body.as_bytes()) {
            return None;
        }
        let mut lines = body.lines();
        if lines.next()? != self.key {
            return None;
        }
        let id = |id: &str| (is_hex(id) && matches!(id.len(), 40 | 64)).then(|| id.to_string());
        for line in lines {
            match line.split_once(' ') {
                None => drop(blobs.insert(id(line)?)),
                Some((commit, files)) => drop(commits.insert(id(commit)?, files.parse().ok()?)),
            }
        }
        Some((blobs, commits))
    }

    pub fn blob(&self, id: &str) -> bool {
        self.blobs.contains(id)
    }

    pub fn commit(&self, id: &str) -> Option<u64> {
        self.commits.get(id).copied()
    }

    pub fn add_blob(&mut self, id: &str) {
        self.changed |= self.blobs.insert(id.to_string());
    }

    pub fn add_commit(&mut self, id: &str, files: u64) {
        self.changed |= self.commits.insert(id.to_string(), files).is_none();
    }

    /// Not being able to write only costs time later.
    pub fn save(&self) {
        let Some(file) = self.file.as_ref().filter(|_| self.changed) else { return };
        let mut lines: Vec<String> = self.blobs.iter().cloned().collect();
        lines.extend(self.commits.iter().map(|(id, files)| format!("{id} {files}")));
        lines.sort_unstable();
        lines.insert(0, self.key.clone());
        let body = lines.join("\n");
        let new = file.with_extension(format!("{}.tmp", process::id()));
        let text = format!("{body}\n{}\n", sha256::hex(body.as_bytes()));
        if fs::write(&new, text).and_then(|()| fs::rename(&new, file)).is_err() {
            eprintln!("privacy: the cache could not be written");
            _ = fs::remove_file(&new);
        }
    }
}
