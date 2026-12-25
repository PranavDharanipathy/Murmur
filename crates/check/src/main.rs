//! Runs the project's checks, but only those whose inputs changed since they last passed.
//!
//! `checks.txt` holds one check per line: `what | command | inputs`.
//!
//! - what: `=name` for a single check, or a file pattern for one check per file.
//! - command: split at spaces. `{}` stands for the file, and `{*}` for all changed files at once.
//! - inputs: file patterns the result depends on. `+imports` adds the project files that a
//!   Python file uses, directly or not. The file itself always counts.
//!
//! A pass is remembered by the content of everything it depends on: files, command and installed
//! packages. A failure is never remembered, and neither is a check that printed a line starting
//! with "skipped:", which is counted apart. Checks run side by side, except those using cargo.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: check [--all] [--list] [--jobs N] [--timeout SECONDS] [WORD ...]
  --all   run everything, also what already passed
  --list  show what would run, and run nothing
  WORD    only checks whose name contains one of the words";
const SKIP: [&str; 5] = [".git", "target", "__pycache__", ".pytest_cache", "node_modules"];

struct Rule {
    what: String,
    command: Vec<String>,
    inputs: Vec<String>,
}

/// One command to run. Every key is remembered if it passes.
struct Job {
    name: String,
    command: Vec<String>,
    files: Vec<(String, String)>, // name of the check, its file ("" for a single check)
    keys: Vec<u128>,
    rule: usize,
}

fn fnv(mut h: u128, bytes: &[u8]) -> u128 {
    for &b in bytes {
        h = (h ^ b as u128).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013B);
    }
    // an end mark, so that "ab" + "c" differs from "a" + "bc"
    (h ^ 0x1ff).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013B)
}

const START: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;

/// `*` matches within a folder, `**` across folders.
fn matches(pattern: &[u8], path: &[u8]) -> bool {
    match pattern {
        [] => path.is_empty(),
        [b'*', b'*', b'/', rest @ ..] => {
            matches(rest, path)
                || (0..path.len()).any(|i| path[i] == b'/' && matches(rest, &path[i + 1..]))
        }
        [b'*', b'*'] => true,
        [b'*', rest @ ..] => (0..=path.len())
            .take_while(|&i| i == 0 || path[i - 1] != b'/')
            .any(|i| matches(rest, &path[i..])),
        [c, rest @ ..] => path.first() == Some(c) && matches(rest, &path[1..]),
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if !SKIP.contains(&name.as_str()) {
                walk(root, &e.path(), out);
            }
        } else if let Ok(p) = e.path().strip_prefix(root) {
            out.push(p.to_string_lossy().replace('\\', "/"));
        }
    }
}

struct Project {
    root: PathBuf,
    files: Vec<String>,
    hashes: HashMap<String, u128>,
    uses: HashMap<String, Vec<String>>,
    tools: HashMap<String, u128>,
}

impl Project {
    fn new(root: &Path) -> Self {
        let mut files = Vec::new();
        walk(root, root, &mut files);
        files.sort();
        Project {
            root: root.to_path_buf(),
            files,
            hashes: HashMap::new(),
            uses: HashMap::new(),
            tools: HashMap::new(),
        }
    }

    fn find(&self, pattern: &str) -> Vec<String> {
        let p = pattern.as_bytes();
        self.files.iter().filter(|f| matches(p, f.as_bytes())).cloned().collect()
    }

    fn hash(&mut self, file: &str) -> u128 {
        if let Some(&h) = self.hashes.get(file) {
            return h;
        }
        // a file that can't be read never has the same key as one that can
        let h = match fs::read(self.root.join(file)) {
            Ok(b) => fnv(START, &b),
            Err(e) => fnv(START ^ 1, e.to_string().as_bytes()),
        };
        self.hashes.insert(file.to_string(), h);
        h
    }

    /// Project files that a Python file may use. Any word that names a neighbour or a package
    /// of the project counts, also in strings: too many is safe, too few is not.
    fn direct(&mut self, file: &str) -> Vec<String> {
        if let Some(u) = self.uses.get(file) {
            return u.clone();
        }
        let bytes = fs::read(self.root.join(file)).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let words: HashSet<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
        let dir = file.rfind('/').map_or("", |i| &file[..=i]);
        let mut used = Vec::new();
        for f in &self.files {
            let near = f.strip_prefix(dir).filter(|n| !n.contains('/'));
            let hit = match near {
                Some(n) => words.contains(n.split('.').next().unwrap_or("")) || n == "conftest.py",
                None => {
                    let top = f.split('/').next().unwrap_or("");
                    f.contains('/') && f.ends_with(".py") && words.contains(top)
                }
            };
            if hit && f != file {
                used.push(f.clone());
            }
        }
        self.uses.insert(file.to_string(), used.clone());
        used
    }

    fn imports(&mut self, file: &str) -> BTreeSet<String> {
        let (mut seen, mut todo) = (BTreeSet::new(), vec![file.to_string()]);
        while let Some(f) = todo.pop() {
            for u in self.direct(&f) {
                if seen.insert(u.clone()) && u.ends_with(".py") {
                    todo.push(u);
                }
            }
        }
        seen
    }

    /// The program, and for Python the packages installed next to it.
    fn tool(&mut self, program: &str) -> u128 {
        if let Some(&h) = self.tools.get(program) {
            return h;
        }
        let mut h = fnv(START, program.as_bytes());
        let path = self.root.join(program);
        if program.contains('/') {
            if let Ok(m) = fs::metadata(&path) {
                h = fnv(h, format!("{} {:?}", m.len(), m.modified().ok()).as_bytes());
            }
            let packages =
                path.parent().and_then(Path::parent).map(|p| p.join("Lib/site-packages"));
            if let Some(Ok(list)) = packages.map(fs::read_dir) {
                let mut names: Vec<_> = list.flatten().map(|e| e.file_name()).collect();
                names.sort();
                for n in names {
                    h = fnv(h, n.to_string_lossy().as_bytes());
                }
            }
        } else if program == "cargo" {
            let v = Command::new("rustc").arg("-vV").output();
            h = fnv(h, &v.map(|o| o.stdout).unwrap_or_default());
        }
        self.tools.insert(program.to_string(), h);
        h
    }

    fn key(&mut self, rule: &Rule, file: &str) -> u128 {
        let mut inputs = BTreeSet::new();
        for i in &rule.inputs {
            if i == "+imports" {
                inputs.extend(self.imports(file));
            } else {
                inputs.extend(self.find(i));
            }
        }
        if !file.is_empty() {
            inputs.insert(file.to_string());
        }
        let mut h = self.tool(&rule.command[0].clone());
        h = fnv(h, file.as_bytes());
        for word in &rule.command {
            h = fnv(h, word.as_bytes());
        }
        for f in inputs {
            h = fnv(h, f.as_bytes());
            h = fnv(h, &self.hash(&f).to_le_bytes());
        }
        h
    }
}

fn read_rules(text: &str) -> Result<Vec<Rule>, String> {
    let mut rules = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let part: Vec<&str> = line.split('|').map(str::trim).collect();
        let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        if part.len() != 3 || part[0].is_empty() || part[1].is_empty() {
            return Err(format!("checks.txt line {}: expected what | command | inputs", n + 1));
        }
        let rule = Rule { what: part[0].into(), command: words(part[1]), inputs: words(part[2]) };
        let per_file = rule.command.iter().any(|w| w == "{}" || w == "{*}");
        if per_file == rule.what.starts_with('=') {
            return Err(format!("checks.txt line {}: {{}} goes with a file pattern", n + 1));
        }
        if !per_file && rule.inputs.is_empty() {
            return Err(format!("checks.txt line {}: a single check needs inputs", n + 1));
        }
        rules.push(rule);
    }
    if rules.is_empty() { Err("checks.txt holds no checks".into()) } else { Ok(rules) }
}

/// What has to run now, and how many checks are unchanged.
fn plan(
    p: &mut Project,
    rules: &[Rule],
    passed: &HashSet<u128>,
    words: &[String],
) -> Result<(Vec<Job>, usize), String> {
    let (mut jobs, mut same) = (Vec::new(), 0);
    for (r, rule) in rules.iter().enumerate() {
        let tool = rule.command.iter().find(|w| !w.starts_with('-') && !w.contains(['/', '{']));
        let label = |f: &str| match f {
            "" => rule.what[1..].to_string(),
            f => format!("{f} ({})", tool.map_or("run", |t| t.as_str())),
        };
        let files =
            if rule.what.starts_with('=') { vec![String::new()] } else { p.find(&rule.what) };
        if files.is_empty() {
            return Err(format!("no file matches {}", rule.what));
        }
        let mut stale = Vec::new();
        for f in files {
            let name = label(&f);
            if !words.is_empty() && !words.iter().any(|w| name.contains(w.as_str())) {
                continue;
            }
            let key = p.key(rule, &f);
            if passed.contains(&key) {
                same += 1;
            } else {
                stale.push((name, f, key));
            }
        }
        if stale.is_empty() {
            continue;
        }
        let together = rule.command.iter().any(|w| w == "{*}");
        let groups: Vec<Vec<_>> = if together {
            // a Windows command line holds at most 32,767 characters
            let mut groups = vec![Vec::new()];
            let mut size = 0;
            for s in stale {
                if size + s.1.len() > 20_000 {
                    groups.push(Vec::new());
                    size = 0;
                }
                size += s.1.len() + 3;
                groups.last_mut().unwrap().push(s);
            }
            groups
        } else {
            stale.into_iter().map(|s| vec![s]).collect()
        };
        for g in groups {
            let mut command = Vec::new();
            for w in &rule.command {
                match w.as_str() {
                    "{*}" | "{}" => command.extend(g.iter().map(|s| s.1.clone())),
                    _ => command.push(w.clone()),
                }
            }
            let name = match g.len() {
                1 => g[0].0.clone(),
                n => format!("{} files ({})", n, tool.map_or("run", |t| t.as_str())),
            };
            let keys = g.iter().map(|s| s.2).collect();
            let files = g.into_iter().map(|s| (s.0, s.1)).collect();
            jobs.push(Job { name, command, files, keys, rule: r });
        }
    }
    Ok((jobs, same))
}

/// A check together with everything it starts, so that all of it can be ended at once. Starting
/// `taskkill` for this can take seconds on a busy laptop.
mod family {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    pub const SUSPENDED: u32 = 4;
    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(security: *const c_void, name: *const u16) -> Handle;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, code: u32) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtResumeProcess(process: Handle) -> i32;
    }

    pub struct Family(Handle);

    impl Family {
        /// Takes a program that was started SUSPENDED, and lets it go.
        pub fn of(child: &Child) -> Family {
            let process = child.as_raw_handle();
            // SAFETY: plain calls with a live process handle; a failed job only means `end` does
            // nothing, and the caller also ends the program itself.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                AssignProcessToJobObject(job, process);
                NtResumeProcess(process);
                Family(job)
            }
        }

        pub fn end(&self) {
            // SAFETY: the handle is open until drop
            unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Family {
        fn drop(&mut self) {
            // SAFETY: opened in `of`, closed only here
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Passed,
    Failed,
    Skipped,
}

/// What it skipped, or why it failed.
fn run(root: &Path, command: &[String], limit: Duration) -> Result<Vec<String>, String> {
    let program = match command[0].contains('/') {
        true => root.join(&command[0]),
        false => PathBuf::from(&command[0]),
    };
    let mut child = Command::new(&program)
        .args(&command[1..])
        .current_dir(root)
        .env("PYTHONUTF8", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(family::SUSPENDED)
        .spawn()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    let family = family::Family::of(&child);
    let (a, b) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    // Both are read while the program runs, or a full pipe would stop it
    let read = |mut from: Box<dyn Read + Send>| {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut v = Vec::new();
            let _ = from.read_to_end(&mut v);
            let _ = send.send(v);
        });
        receive
    };
    let out = read(Box::new(a));
    let err = read(Box::new(b));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() > limit => {
                family.end();
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(3)),
            Err(e) => return Err(e.to_string()),
        }
    };
    // a program left behind may hold the pipes open, so don't wait for them forever
    let wait = Duration::from_secs(2);
    let mut text = out.recv_timeout(wait).unwrap_or_default();
    text.extend(err.recv_timeout(wait).unwrap_or_default());
    let text = String::from_utf8_lossy(&text).trim_end().to_string();
    let lines: Vec<&str> = text.lines().collect();
    if status.is_some_and(|s| s.success()) {
        let skipped = lines.iter().filter(|l| l.starts_with("skipped:"));
        return Ok(skipped.map(|l| l.to_string()).collect());
    }
    let tail = lines[lines.len().saturating_sub(40)..].join("\n");
    Err(match status {
        None => format!("stopped after {} s\n{tail}", limit.as_secs()),
        Some(s) => format!("{tail}\n({s})"),
    })
}

fn load(path: &Path) -> Vec<u128> {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.lines().filter_map(|l| u128::from_str_radix(l, 16).ok()).collect()
}

fn save(path: &Path, old: &[u128], new: &[u128]) -> std::io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    if old.len() < 20_000 {
        let text: String = new.iter().map(|k| format!("{k:032x}\n")).collect();
        let mut f = fs::OpenOptions::new().create(true).append(true).open(path)?;
        return f.write_all(text.as_bytes());
    }
    let keep = old[old.len() / 2..].iter().chain(new);
    fs::write(path, keep.map(|k| format!("{k:032x}\n")).collect::<String>())
}

fn go() -> Result<bool, String> {
    let (mut all, mut list, mut jobs_at_once) = (false, false, 0usize);
    let (mut limit, mut words) = (600u64, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut number = || {
            let n = args.next().and_then(|x| x.parse::<u64>().ok()).filter(|&n| n > 0);
            n.ok_or(format!("{a} needs a number\n{USAGE}"))
        };
        match a.as_str() {
            "--all" => all = true,
            "--list" => list = true,
            "--jobs" => jobs_at_once = number()? as usize,
            "--timeout" => limit = number()?,
            x if x.starts_with('-') => return Err(USAGE.into()),
            _ => words.push(a),
        }
    }
    let start = Instant::now();
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    let root = here.ancestors().find(|d| d.join("checks.txt").is_file());
    let root = root.ok_or("no checks.txt here or above")?.to_path_buf();
    let text = fs::read_to_string(root.join("checks.txt")).map_err(|e| e.to_string())?;
    let rules = read_rules(&text)?;
    let store = root.join("target/checks/passed.txt");
    let old = load(&store);
    let passed = if all { HashSet::new() } else { old.iter().copied().collect() };
    let mut p = Project::new(&root);
    let (jobs, same) = plan(&mut p, &rules, &passed, &words)?;
    if list {
        jobs.iter().for_each(|j| println!("{}", j.name));
        println!("{} to run, {same} unchanged", jobs.len());
        return Ok(true);
    }
    if jobs.is_empty() && same == 0 {
        return Err(format!("no check is called {}", words.join(" or ")));
    }
    if jobs_at_once == 0 {
        // half the processor: the laptop stays usable
        jobs_at_once = std::thread::available_parallelism().map_or(4, |n| n.get().div_ceil(2));
    }
    let (next, cargo) = (AtomicUsize::new(0), Mutex::new(()));
    let results = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        for _ in 0..jobs_at_once.min(jobs.len()) {
            s.spawn(|| {
                while let Some(j) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // cargo locks its folder, so more than one at once only waits
                    let _turn = (j.command[0] == "cargo").then(|| cargo.lock().unwrap());
                    let t = Instant::now();
                    let r = run(&root, &j.command, Duration::from_secs(limit));
                    let ms = t.elapsed().as_millis();
                    let end = match &r {
                        Err(e) => {
                            println!("FAILED {} ({ms} ms)\n{e}\n", j.name);
                            End::Failed
                        }
                        Ok(skipped) if skipped.is_empty() => End::Passed,
                        Ok(skipped) => {
                            println!("NOT ALL RUN {} ({ms} ms)\n{}\n", j.name, skipped.join("\n"));
                            End::Skipped
                        }
                    };
                    results.lock().unwrap().insert(j.name.clone(), (end, ms, j));
                }
            });
        }
    });
    // Remember a pass only if nothing it depends on changed while it ran
    let results = results.into_inner().unwrap();
    let mut after = Project::new(&root);
    let mut new = Vec::new();
    for (end, _, j) in results.values() {
        for ((_, file), key) in j.files.iter().zip(&j.keys) {
            if *end == End::Passed && after.key(&rules[j.rule], file) == *key {
                new.push(*key);
            }
        }
    }
    save(&store, &old, &new).map_err(|e| format!("{}: {e}", store.display()))?;
    let count = |end| results.values().filter(|r| r.0 == end).count();
    let (bad, skipped) = (count(End::Failed), count(End::Skipped));
    let skips = if skipped > 0 { format!(", {skipped} NOT ALL RUN") } else { String::new() };
    let slowest = results.iter().max_by_key(|r| r.1.1);
    let slowest = slowest.map_or(String::new(), |(n, r)| format!(", slowest {n} {} ms", r.1));
    println!(
        "{} passed, {bad} failed{skips}, {same} unchanged, {} ms{slowest}",
        count(End::Passed),
        start.elapsed().as_millis()
    );
    Ok(bad == 0)
}

fn main() -> ExitCode {
    match go() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(a: &str, b: &str) -> bool {
        matches(a.as_bytes(), b.as_bytes())
    }

    #[test]
    fn patterns() {
        assert!(m("a/*.py", "a/b.py") && !m("a/*.py", "a/c/b.py") && !m("a/*.py", "a/b.pyc"));
        assert!(m("**/*.py", "b.py") && m("**/*.py", "a/c/b.py") && m("a/**", "a/c/b.py"));
        assert!(m("a/**/x", "a/x") && m("a/**/x", "a/b/c/x") && !m("a/**/x", "a/bx"));
        assert!(m("test_*.py", "test_.py") && !m("", "a") && m("", ""));
    }

    #[test]
    fn hash_keeps_pieces_apart() {
        let h = |parts: &[&str]| parts.iter().fold(START, |h, p| fnv(h, p.as_bytes()));
        assert_ne!(h(&["ab", "c"]), h(&["a", "bc"]));
        assert_ne!(h(&["a"]), h(&["a", ""]));
        assert_eq!(h(&["a", "b"]), h(&["a", "b"]));
    }

    #[test]
    fn rules_are_checked() {
        assert!(read_rules("# only a note\n").is_err());
        assert!(read_rules("a | b").is_err());
        assert!(read_rules("=x | run {} | a").is_err());
        assert!(read_rules("*.py | run | a").is_err());
        assert!(read_rules("=x | run |").is_err());
        assert_eq!(read_rules("=x | run y | a b\n*.py | t {} |").unwrap().len(), 2);
    }
}
