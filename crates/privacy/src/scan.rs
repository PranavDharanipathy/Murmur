//! Looks at commits, pushes, staged changes and plain files.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::ErrorKind;
use std::path::Path;
use std::{fs, thread};

use crate::cache::Cache;
use crate::git::{Change, Git, parse_changes, quoted};
use crate::rules::{Counts, KINDS, Rules};
use crate::settings::{Accept, is_hex};

/// One more git process for so many objects
const OBJECTS_PER_READER: usize = 100;

pub struct Scanner {
    pub git: Git,
    pub rules: Rules,
    pub cache: Cache,
    pub base: String,
    pub threads: usize,
}

#[derive(Default)]
pub struct Findings {
    pub commits: usize,
    /// How many of the commits the cache knew
    pub known: usize,
    pub files: u64,
    /// By kind and place, in the order of the old scan
    pub hits: BTreeMap<(&'static str, String), u64>,
}

impl Findings {
    fn add(&mut self, counts: &Counts, place: impl Fn() -> String) {
        for (kind, n) in KINDS.iter().zip(counts).filter(|(_, n)| **n > 0) {
            *self.hits.entry((kind, place())).or_default() += u64::from(*n);
        }
    }

    /// One line per kind and place, as the old scan printed them
    pub fn lines(&self) -> Vec<String> {
        let line =
            |((kind, place), n): (&(&str, String), &u64)| format!("  {kind:26} {n:4}  {place}");
        self.hits.iter().map(line).collect()
    }

    /// What the owner did not agree to
    pub fn forbidden(&self, accepts: &[Accept]) -> Findings {
        let mut left = Findings { hits: self.hits.clone(), ..*self };
        left.hits.retain(|(kind, place), n| !accepts.iter().any(|a| a.covers(kind, place, *n)));
        left
    }
}

fn any(counts: &Counts) -> bool {
    counts.iter().any(|n| *n > 0)
}

/// One line that git gives the hook: `LOCAL_REF LOCAL_ID REMOTE_REF REMOTE_ID`
struct Push<'a> {
    id: &'a str,
    remote_ref: &'a str,
    remote_id: &'a str,
}

fn parse_push(line: &str) -> Option<Push<'_>> {
    // the local side may be any expression, even one with spaces
    let mut parts = line.rsplitn(4, ' ');
    let (remote_id, remote_ref, id) = (parts.next()?, parts.next()?, parts.next()?);
    parts.next()?;
    let good = |id: &str| is_hex(id) && matches!(id.len(), 40 | 64);
    (good(id) && good(remote_id) && !remote_ref.is_empty()).then_some(Push {
        id,
        remote_ref,
        remote_id,
    })
}

fn is_zero(id: &str) -> bool {
    id.bytes().all(|b| b == b'0')
}

impl Scanner {
    /// Everything a push would publish: all commits outside the base branch, as the old hook did,
    /// and those of the base branch itself that the remote does not have yet. Also the names of
    /// the refs and the text of tags.
    pub fn push(&mut self, input: &str, remote: &str) -> Result<Findings, String> {
        let mut found = Findings::default();
        let mut pushes = Vec::new();
        for line in input.lines() {
            let push = parse_push(line).ok_or("git gave the hook a line that is not understood")?;
            if !is_zero(push.id) {
                pushes.push(push);
            }
        }
        if pushes.is_empty() {
            return Ok(found);
        }
        for (i, push) in pushes.iter().enumerate() {
            let counts = self.rules.count(push.remote_ref.as_bytes());
            found.add(&counts, || format!("name of pushed ref {}", i + 1));
        }
        let ids: BTreeSet<&str> =
            pushes.iter().flat_map(|p| [p.id, p.remote_id]).filter(|id| !is_zero(id)).collect();
        let input: String = ids.iter().map(|id| format!("{id}\n")).collect();
        let types = self.git.run(&["cat-file", "--batch-check=%(objecttype)"], &input)?;
        let types = String::from_utf8(types).map_err(|_| "git cat-file: odd answer")?;
        if types.lines().count() != ids.len() {
            return Err("git cat-file gave too few answers".into());
        }
        // an id that git does not have is answered with `ID missing`
        let types: HashMap<&str, &str> = ids.iter().copied().zip(types.lines()).collect();
        let mut tips = BTreeSet::new();
        for push in &pushes {
            tips.insert(self.commit_of(push.id, types[push.id], &mut found)?);
        }
        let new: String = tips.iter().map(|id| format!("{id}\n")).collect();
        // The remote has these and all before them. Not every one has to be known here.
        let there: String = pushes
            .iter()
            .filter(|p| matches!(types.get(p.remote_id), Some(&("commit" | "tag"))))
            .map(|p| format!("^{}\n", p.remote_id))
            .collect();
        let (outside_base, unseen) = (format!("{new}^refs/heads/{}\n", self.base), new + &there);
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"._-/".contains(&b);
        let tracked = format!("--remotes={remote}");
        let mut args = vec!["--stdin"];
        // a remote given by its address has no name and no tracking branches
        if !remote.is_empty() && remote.bytes().all(plain) {
            args.extend(["--not", &tracked]);
        }
        let git = &self.git;
        let (first, second) = thread::scope(|s| {
            let first = s.spawn(|| git.commits(&["--stdin"], &outside_base));
            let second = git.commits(&args, &unseen);
            (first.join(), second)
        });
        let mut commits = first.map_err(|_| "a thread failed")??;
        let old: BTreeSet<String> = commits.iter().cloned().collect();
        commits.extend(second?.into_iter().filter(|c| !old.contains(c)));
        self.commits(&commits, &mut found)?;
        Ok(found)
    }

    /// Follows tags to their commit and looks at their text on the way.
    fn commit_of(&self, id: &str, kind: &str, found: &mut Findings) -> Result<String, String> {
        let (mut id, mut kind) = (id.to_string(), kind.to_string());
        while kind == "tag" {
            let (_, text) = self.git.object(&id)?.ok_or("a pushed tag is missing")?;
            found.add(&self.rules.count(&text), || format!("tag {} metadata", &id[..7]));
            let text = String::from_utf8_lossy(&text);
            let mut lines = text.lines();
            let target = lines.next().and_then(|l| l.strip_prefix("object "));
            let of = lines.next().and_then(|l| l.strip_prefix("type "));
            let (Some(target), Some(of)) = (target, of) else {
                return Err("a pushed tag is not understood".into());
            };
            (id, kind) = (target.to_string(), of.to_string());
        }
        if kind != "commit" {
            return Err(format!("{} is no commit, so it can't be checked", &id[..7]));
        }
        Ok(id)
    }

    pub fn range(&mut self, range: &str) -> Result<Findings, String> {
        let mut found = Findings::default();
        let commits = self.git.commits(&["--end-of-options", range, "--"], "")?;
        self.commits(&commits, &mut found)?;
        Ok(found)
    }

    fn commits(&mut self, commits: &[String], found: &mut Findings) -> Result<(), String> {
        let mut new = Vec::new();
        for commit in commits {
            match self.cache.commit(commit) {
                Some(files) => found.files += files,
                None => new.push(commit.clone()),
            }
        }
        found.commits += commits.len();
        found.known += commits.len() - new.len();
        if new.is_empty() {
            return Ok(());
        }
        // a merge comes once per parent
        let mut changes: HashMap<String, Vec<Change>> = HashMap::new();
        for (commit, files) in self.git.changes(&new)? {
            changes.entry(commit).or_default().extend(files);
        }
        let blobs = self.blobs(changes.values().flatten(), &new)?;
        for commit in &new {
            let short = &commit[..7];
            let files = changes.remove(commit).unwrap_or_default();
            let mut clean = !any(&blobs[commit]);
            found.add(&blobs[commit], || format!("commit {short} metadata"));
            clean &= self.files(&files, short, &blobs, found);
            if clean {
                self.cache.add_commit(commit, files.len() as u64);
            }
        }
        if changes.is_empty() { Ok(()) } else { Err("git showed a commit nobody asked for".into()) }
    }

    /// A path as it is, and as git shows it, which is all the old scan saw
    fn name(&self, path: &[u8]) -> Counts {
        let mut counts = self.rules.count(path);
        let shown = quoted(path);
        if shown.as_bytes() != path {
            for (n, other) in counts.iter_mut().zip(self.rules.count(shown.as_bytes())) {
                *n = other.max(*n);
            }
        }
        counts
    }

    /// Adds what was found in files and their names, and tells whether that was nothing.
    fn files(
        &self,
        files: &[Change],
        commit: &str,
        blobs: &HashMap<String, Counts>,
        found: &mut Findings,
    ) -> bool {
        let mut clean = true;
        for file in files {
            found.files += 1;
            // the cache knows the others, or they are submodules
            if let Some(counts) = blobs.get(&file.blob) {
                clean &= !any(counts);
                found.add(counts, || format!("{commit}:{}", quoted(&file.path)));
            }
            let counts = self.name(&file.path);
            clean &= !any(&counts);
            found.add(&counts, || format!("{commit}: filename"));
        }
        clean
    }

    /// Looks at the content of the files that the cache does not know, and at the commits.
    fn blobs<'a>(
        &mut self,
        files: impl Iterator<Item = &'a Change>,
        commits: &[String],
    ) -> Result<HashMap<String, Counts>, String> {
        let mut seen = BTreeSet::new();
        let mut objects: Vec<(&str, &str)> = commits.iter().map(|c| (&c[..], "commit")).collect();
        for file in files.filter(|f| f.is_file && !self.cache.blob(&f.blob)) {
            if seen.insert(&file.blob) {
                objects.push((&file.blob, "blob"));
            }
        }
        let readers = self.threads.clamp(1, objects.len() / OBJECTS_PER_READER + 1);
        let (git, rules) = (&self.git, &self.rules);
        let parts = thread::scope(|s| {
            let start = |part| {
                s.spawn(move || {
                    let mut counts = Vec::new();
                    git.read(part, |_, content| counts.push(rules.count(content)))?;
                    Ok::<_, String>(counts)
                })
            };
            let readers: Vec<_> =
                objects.chunks(objects.len().div_ceil(readers).max(1)).map(start).collect();
            readers.into_iter().map(|r| r.join().map_err(|_| "a thread failed")).collect::<Vec<_>>()
        });
        let mut all = Vec::new();
        for part in parts {
            all.extend(part??);
        }
        if all.len() != objects.len() {
            return Err("not every object was checked".into());
        }
        for ((id, kind), counts) in objects.iter().zip(&all) {
            if *kind == "blob" && !any(counts) {
                self.cache.add_blob(id);
            }
        }
        Ok(objects.iter().map(|(id, _)| id.to_string()).zip(all).collect())
    }

    /// What `git commit` would take now: staged files, author and committer, and the message.
    pub fn staged(&mut self, message: Option<&Path>) -> Result<Findings, String> {
        let mut found = Findings::default();
        let git = self.git.clone();
        let head = git.text(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
        // before the first commit everything is new
        let against = head.or_else(|_| git.text(&["hash-object", "-t", "tree", "--stdin"]))?;
        let args = ["diff-index", "--cached", "-r", "-z", "--no-renames", against.trim(), "--"];
        // as if it were the only commit of `git diff-tree`
        let mut output = format!("{}\0", against.trim()).into_bytes();
        output.extend(git.run(&args, "")?);
        let files: Vec<Change> = parse_changes(&output)?.into_iter().flat_map(|c| c.1).collect();
        let blobs = self.blobs(files.iter(), &[])?;
        self.files(&files, "staged", &blobs, &mut found);
        for name in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
            let person = git.run(&["var", name], "")?;
            found.add(&self.rules.count(&person), || "author of the next commit".into());
        }
        if let Some(file) = message {
            let text = fs::read(file).map_err(|e| format!("the message can't be read: {e}"))?;
            // below this line `git commit -v` shows the changes, and git drops them
            let cut = "# ------------------------ >8 ------------------------";
            let end = text.windows(cut.len()).position(|w| w == cut.as_bytes());
            let counts = self.rules.count(&text[..end.unwrap_or(text.len())]);
            found.add(&counts, || "message of the next commit".into());
        }
        Ok(found)
    }

    /// The files in the work tree as they are, staged or not, except ignored ones
    pub fn tree(&self, dir: &Path, paths: &[String]) -> Result<Findings, String> {
        let mut found = Findings::default();
        let mut args = vec!["ls-files", "-co", "--exclude-standard", "--deduplicate", "-z", "--"];
        args.extend(paths.iter().map(|p| &p[..]));
        for path in self.git.text(&args)?.split_terminator('\0') {
            let file = dir.join(path);
            match fs::symlink_metadata(&file) {
                // a submodule
                Ok(about) if about.is_dir() => continue,
                // deleted, but still in git's list
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                _ => {}
            }
            let content = fs::read(&file).map_err(|e| format!("a file can't be read: {e}"))?;
            found.files += 1;
            found.add(&self.rules.count(&content), || format!("tree:{}", quoted(path.as_bytes())));
            found.add(&self.name(path.as_bytes()), || "tree: filename".into());
        }
        Ok(found)
    }
}
