//! The files of the project as they are on the disk, and what git has staged, compared by
//! content. Git's index is read here, without starting git.

use crate::pattern::matches;
use crate::sha::{Id, Sha, from_hex, hex, object, sha};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::c_void;
use std::fs;
use std::io::Write;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;

/// Never looked at: results of programs, and other copies of the project.
const SKIP: [&str; 7] =
    [".git", ".claude", "target", "venv", "__pycache__", ".pytest_cache", "node_modules"];

fn walk(root: &Path, dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if SKIP.contains(&name.as_str()) {
            continue;
        }
        if kind.is_dir() {
            walk(root, &e.path(), out);
        } else if let Ok(p) = e.path().strip_prefix(root) {
            out.insert(p.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The text with line ends as git keeps them.
fn plain_ends(bytes: &[u8]) -> Vec<u8> {
    let mut lf = Vec::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
            lf.push(b);
        }
    }
    lf
}

#[repr(C)]
#[derive(Default)]
struct BasicInfo {
    created: i64,
    read: i64,
    written: i64,
    changed: i64,
    attributes: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(
        file: *mut c_void,
        kind: i32,
        info: *mut BasicInfo,
        size: u32,
    ) -> i32;
}

/// What tells that a file was written, also if its old content and time were put back: Windows
/// itself notes the last change of anything, and programs do not set that.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stamp {
    size: u64,
    pub written: i64,
    changed: i64,
}

pub fn stamp(path: &Path) -> Option<Stamp> {
    let file = fs::File::open(path).ok()?;
    let mut info = BasicInfo::default();
    // SAFETY: the handle is open, and the size is that of the structure for kind 0
    let good = unsafe {
        let size = size_of::<BasicInfo>() as u32;
        GetFileInformationByHandleEx(file.as_raw_handle(), 0, &mut info, size)
    };
    let size = file.metadata().ok()?.len();
    (good != 0).then_some(Stamp { size, written: info.written, changed: info.changed })
}

/// The names of all files in a folder.
pub fn files(root: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    walk(root, root, &mut files);
    files
}

/// The files in a folder. Each is read at most once, after its time was noted.
pub struct Folder {
    pub root: PathBuf,
    pub files: BTreeSet<String>,
    stamps: HashMap<String, Option<Stamp>>,
    ids: Mutex<HashMap<String, Id>>,
}

impl Folder {
    pub fn read(root: &Path) -> Folder {
        let files = files(root);
        let stamps = files.iter().map(|f| (f.clone(), stamp(&root.join(f)))).collect();
        Folder { root: root.into(), files, stamps, ids: Mutex::default() }
    }

    pub fn stamp(&self, file: &str) -> Option<Stamp> {
        *self.stamps.get(file)?
    }

    /// Whether nobody wrote to a file between two looks at the folder. `moved`: this program
    /// itself moved it away and back, which Windows notes as a change.
    pub fn is_same(&self, later: &Folder, file: &str, moved: bool) -> bool {
        match (self.stamp(file), later.stamp(file)) {
            (Some(a), Some(b)) if moved => (a.size, a.written) == (b.size, b.written),
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    pub fn find(&self, pattern: &str) -> Vec<String> {
        self.files.iter().filter(|f| matches(pattern, f)).cloned().collect()
    }

    pub fn text(&self, file: &str) -> String {
        String::from_utf8_lossy(&fs::read(self.root.join(file)).unwrap_or_default()).into_owned()
    }

    /// By the bytes, with the line ends as they are, except in the manifests: git may give them
    /// other ones in another copy, and cargo reads them all the same. A file that can't be read
    /// is unlike any that can.
    pub fn id(&self, file: &str) -> Id {
        if let Some(id) = self.ids.lock().unwrap().get(file) {
            return *id;
        }
        let id = match fs::read(self.root.join(file)) {
            Ok(b) if file.ends_with("Cargo.toml") || file.ends_with("Cargo.lock") => {
                object("blob", &plain_ends(&b))
            }
            Ok(b) => object("blob", &b),
            Err(e) => object("unreadable", e.to_string().as_bytes()),
        };
        self.ids.lock().unwrap().insert(file.into(), id);
        id
    }
}

/// Where git keeps things for a folder: its own part, and the part that all worktrees share.
pub struct Git {
    pub own: PathBuf,
    pub shared: PathBuf,
}

impl Git {
    pub fn of(root: &Path) -> Option<Git> {
        let dot = root.join(".git");
        let own = match fs::read_to_string(&dot) {
            Ok(text) => root.join(text.strip_prefix("gitdir:")?.trim()),
            Err(_) if dot.is_dir() => dot,
            Err(_) => return None,
        };
        let shared = match fs::read_to_string(own.join("commondir")) {
            Ok(text) => own.join(text.trim()),
            Err(_) => own.clone(),
        };
        Some(Git { own, shared })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Staged {
    pub mode: u32,
    pub id: Id,
}

pub type Index = BTreeMap<String, Staged>;

fn be(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

/// None: a form that this reader does not know.
fn parse_index(b: &[u8]) -> Option<Result<Index, String>> {
    let (body, sum) = b.split_last_chunk::<20>()?;
    if b.get(..4)? != b"DIRC" || !(2..=3).contains(&be(b, 4)?) {
        return None;
    }
    // git may be told not to write the sum
    if *sum != [0; 20] && *sum != sha(body) {
        return None;
    }
    let (mut out, mut at) = (Index::new(), 12);
    for _ in 0..be(b, 8)? {
        let (mode, id) = (be(b, at + 24)?, *b.get(at + 40..)?.first_chunk()?);
        let flags = be(b, at + 58)? as u16; // the last two of these four bytes
        let more = if flags & 0x4000 != 0 { 2 } else { 0 };
        // `git add -N` only announces a file: a commit would not have it
        let announced = more > 0 && (be(b, at + 60)? as u16) & 0x2000 != 0;
        let name = body.get(at + 62 + more..)?;
        let name = &name[..name.iter().position(|&c| c == 0)?];
        let name = String::from_utf8(name.to_vec()).ok()?;
        at += (62 + more + name.len() + 8) / 8 * 8;
        if flags & 0x3000 != 0 {
            return Some(Err(format!("{name} has a conflict that is not resolved")));
        }
        if !announced {
            out.insert(name, Staged { mode, id });
        }
    }
    // Extensions in small letters change what the entries mean
    while at + 8 <= body.len() {
        if body[at].is_ascii_lowercase() {
            return None;
        }
        at += 8 + be(b, at + 4)? as usize;
    }
    Some(Ok(out))
}

pub fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut git = crate::process::command("git");
    let out = git.arg("-C").arg(root).args(args).output();
    let out = out.map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args[0], String::from_utf8_lossy(&out.stderr)));
    }
    Ok(out.stdout)
}

/// What git itself says is staged, for an index in a form that is not known here.
fn ask_git(root: &Path) -> Result<Index, String> {
    let text = String::from_utf8_lossy(&git(root, &["ls-files", "-s", "-z"])?).into_owned();
    let mut out = Index::new();
    for line in text.split_terminator('\0') {
        let (about, name) = line.split_once('\t').ok_or("git ls-files: a strange line")?;
        let about: Vec<&str> = about.split(' ').collect();
        let [mode, id, "0"] = about[..] else {
            return Err(format!("{name} has a conflict that is not resolved"));
        };
        let mode = u32::from_str_radix(mode, 8).map_err(|e| e.to_string())?;
        let id = from_hex(id).ok_or("git ls-files: a strange id")?;
        out.insert(name.into(), Staged { mode, id });
    }
    // those of `git add -N` look like empty files above, and only here like new ones
    let announced = git(root, &["diff-files", "--name-only", "-z", "--diff-filter=A"])?;
    for name in String::from_utf8_lossy(&announced).split_terminator('\0') {
        out.remove(name);
    }
    Ok(out)
}

pub fn staged(root: &Path) -> Result<Index, String> {
    let git = Git::of(root).ok_or("this folder is not in git, so nothing is staged")?;
    let bytes = fs::read(git.own.join("index")).map_err(|e| format!("git's index: {e}"))?;
    parse_index(&bytes).unwrap_or_else(|| ask_git(root))
}

/// The id of the tree that a commit of this would have: what `git write-tree` prints.
pub fn tree_id(index: &Index) -> Id {
    fn folder(files: &[(&str, Staged)]) -> Id {
        let mut entries: Vec<(String, u32, &str, Id)> = vec![];
        let mut i = 0;
        while i < files.len() {
            let (name, s) = files[i];
            let Some((dir, _)) = name.split_once('/') else {
                entries.push((name.into(), s.mode, name, s.id));
                i += 1;
                continue;
            };
            let rest = |f: &(&'_ str, Staged)| {
                f.0.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
            };
            let count = files[i..].iter().take_while(|f| rest(f)).count();
            let part: Vec<_> =
                files[i..i + count].iter().map(|f| (&f.0[dir.len() + 1..], f.1)).collect();
            i += count;
            entries.push((format!("{dir}/"), 0o40000, dir, folder(&part)));
        }
        entries.sort(); // git sorts a folder as if its name ended in a slash
        let mut bytes = vec![];
        for (_, mode, name, id) in entries {
            bytes.extend(format!("{mode:o} {name}\0").as_bytes());
            bytes.extend(id);
        }
        object("tree", &bytes)
    }
    // sorted by path, so the files of one folder are neighbours
    folder(&index.iter().map(|(n, s)| (n.as_str(), *s)).collect::<Vec<_>>())
}

/// Files that .gitattributes gives the same line ends on every computer.
struct LineEnds(Vec<(String, String)>); // folder, pattern

impl LineEnds {
    fn read(folder: &Folder) -> LineEnds {
        let mut out = vec![];
        for f in folder.files.iter().filter(|f| f.ends_with(".gitattributes")) {
            let dir = f.strip_suffix(".gitattributes").unwrap_or("");
            for line in folder.text(f).lines().filter(|l| !l.starts_with('#')) {
                let mut words = line.split_whitespace();
                let Some(pattern) = words.next() else { continue };
                if words.any(|w| ["eol=lf", "-text", "binary"].contains(&w)) {
                    out.push((dir.to_string(), pattern.trim_start_matches('/').to_string()));
                }
            }
        }
        LineEnds(out)
    }

    fn fixed(&self, file: &str) -> bool {
        self.0.iter().any(|(dir, pattern)| {
            let Some(inside) = file.strip_prefix(dir.as_str()) else { return false };
            let name = inside.rsplit('/').next().unwrap_or("");
            matches(pattern, inside) || !pattern.contains('/') && matches(pattern, name)
        })
    }
}

/// Files that differ between the folder and what is staged: changed, missing, or not known to
/// git. A text file whose lines end in Windows' way counts as equal where git itself makes them
/// so: a clean copy would have them too.
pub fn differences(folder: &Folder, index: &Index) -> Vec<String> {
    let ends = LineEnds::read(folder);
    let same = |file: &str, staged: &Staged| {
        if folder.id(file) == staged.id {
            return true;
        }
        let Ok(bytes) = fs::read(folder.root.join(file)) else { return false };
        if ends.fixed(file) || !bytes.contains(&b'\r') || bytes.contains(&0) {
            return false;
        }
        object("blob", &plain_ends(&bytes)) == staged.id
    };
    let ignored = ignored(folder);
    let known = index.iter().filter(|(f, s)| !(folder.files.contains(*f) && same(f, s)));
    let new = folder.files.iter().filter(|f| !index.contains_key(*f) && !ignored(f));
    let mut out: Vec<String> = known.map(|(f, _)| f.clone()).chain(new.cloned()).collect();
    out.sort();
    out
}

/// The simple patterns of the main .gitignore. Files that only git's other rules ignore count as
/// unknown to git, which costs a clean copy and nothing else. In the Rust code nothing is
/// ignored: an ignored file there can still be compiled, or read by a test.
fn ignored(folder: &Folder) -> impl Fn(&str) -> bool + use<> {
    let text = folder.text(".gitignore");
    let simple = |l: &&str| !l.is_empty() && !l.starts_with(['#', '!']) && !l.contains('/');
    let patterns: Vec<String> =
        text.lines().map(str::trim).filter(simple).map(Into::into).collect();
    let sure = !text.lines().any(|l| l.starts_with('!'));
    move |f: &str| {
        let name = f.rsplit('/').next().unwrap_or("");
        sure && !f.starts_with("crates/") && patterns.iter().any(|p| matches(p, name))
    }
}

/// Makes `to` a copy of exactly what is staged. Files that are right already stay untouched, so
/// that cargo does not build them again. Returns how many files were written or removed.
pub fn export(root: &Path, index: &Index, to: &Path) -> Result<usize, String> {
    let say = |e: std::io::Error| format!("the clean copy: {e}");
    fs::create_dir_all(to).map_err(say)?;
    let copy = Folder::read(to);
    let mut wrong = differences(&copy, index);
    // also what only looks ignored
    wrong.extend(copy.files.iter().filter(|f| !index.contains_key(*f)).cloned());
    wrong.sort();
    wrong.dedup();
    let (write, remove): (Vec<_>, Vec<_>) = wrong.iter().partition(|f| index.contains_key(*f));
    for f in &remove {
        fs::remove_file(to.join(f)).map_err(say)?;
    }
    if !write.is_empty() {
        let names: String = write.iter().map(|f| format!("{f}\0")).collect();
        let prefix = format!("--prefix={}/", to.display()).replace('\\', "/");
        let mut git = crate::process::command("git")
            .arg("-C")
            .arg(root)
            .args(["checkout-index", "-q", "-f", "-z", "--stdin", &prefix])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(say)?;
        git.stdin.take().unwrap().write_all(names.as_bytes()).map_err(say)?;
        let out = git.wait_with_output().map_err(say)?;
        if !out.status.success() {
            return Err(format!("the clean copy: {}", String::from_utf8_lossy(&out.stderr)));
        }
    }
    // Tests look for this to know that they are in a repository, as they would be elsewhere
    fs::create_dir_all(to.join(".git")).map_err(say)?;
    let left = differences(&Folder::read(to), index);
    if !left.is_empty() {
        return Err(format!("the clean copy differs from what is staged: {}", left.join(", ")));
    }
    Ok(wrong.len())
}

/// For a file outside the project, such as the model: its content, remembered by its stamp in the
/// folder `memory`, because reading a gigabyte takes seconds.
pub fn outside_id(path: &Path, memory: &Path) -> Id {
    let Some(stamp) = stamp(path) else { return object("missing", b"") };
    let stamp = format!("{} {stamp:?}", path.display());
    let note = memory.join(hex(&sha(stamp.as_bytes())));
    if let Some(id) = fs::read_to_string(&note).ok().and_then(|t| from_hex(&t)) {
        return id;
    }
    let mut s = Sha::new();
    let read = fs::File::open(path).and_then(|mut f| {
        let mut part = vec![0; 1 << 20];
        loop {
            match std::io::Read::read(&mut f, &mut part)? {
                0 => return Ok(()),
                n => s.add(&part[..n]),
            }
        }
    });
    if read.is_err() {
        return object("unreadable", stamp.as_bytes());
    }
    let id = s.end();
    let _ = fs::create_dir_all(memory).and_then(|()| fs::write(note, hex(&id)));
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, flags: u16) -> Vec<u8> {
        let mut e = vec![0; 24];
        e.extend(0o100644u32.to_be_bytes());
        e.extend([0; 12]);
        e.extend([7; 20]);
        e.extend(flags.to_be_bytes());
        e.extend(name.as_bytes());
        e.resize((e.len() + 8) / 8 * 8, 0);
        e
    }

    fn index(entries: &[Vec<u8>], extra: &[u8]) -> Vec<u8> {
        let mut b = b"DIRC\0\0\0\x02".to_vec();
        b.extend((entries.len() as u32).to_be_bytes());
        b.extend(entries.concat());
        b.extend(extra);
        let sum = sha(&b);
        b.extend(sum);
        b
    }

    #[test]
    fn reads_the_index() {
        let long = "a/".repeat(9) + "b";
        let good = index(&[entry(&long, 19), entry("c", 1)], b"TREE\0\0\0\x02xx");
        let read = parse_index(&good).unwrap().unwrap();
        assert_eq!(read.keys().collect::<Vec<_>>(), [&long, "c"]);
        assert_eq!(read["c"], Staged { mode: 0o100644, id: [7; 20] });
        // damaged, cut, or of a kind that is not known: git is asked instead
        for at in [0, 7, 40, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(parse_index(&bad).is_none(), "byte {at}");
        }
        assert!(parse_index(&good[..50]).is_none() && parse_index(b"").is_none());
        assert!(parse_index(&index(&[entry("c", 1)], b"link\0\0\0\0")).is_none());
        // `git add -N`: the third version has two more bytes, and one bit there says it
        let mut announced = entry("..n", 0x4003);
        announced[62..64].copy_from_slice(&0x2000u16.to_be_bytes());
        announced[64] = b'n';
        announced.truncate(66);
        announced[65] = 0;
        announced.resize(72, 0);
        let mut third = index(&[announced, entry("o", 1)], b"");
        let end = third.len() - 20;
        third[7] = 3;
        let sum = sha(&third[..end]);
        third[end..].copy_from_slice(&sum);
        let read = parse_index(&third).unwrap().unwrap();
        assert_eq!(read.keys().collect::<Vec<_>>(), ["o"]);
        // two sides of a conflict
        assert!(parse_index(&index(&[entry("c", 0x1001)], b"")).unwrap().is_err());
    }
}
