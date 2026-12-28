//! Which checks there are, and the key of each: a hash of everything its result depends on.
//!
//! The Rust checks come from cargo itself. checks.txt adds what cargo cannot know, one line each:
//!
//! - `what | command | inputs`: any other check. `=name` for a single one, or file patterns for
//!   one check per file, where `!pattern` takes files out again. The command is split at spaces,
//!   and may begin with `NAME=value` to set variables; `{}` stands for the file, and `{*}` for all
//!   changed files at once. `+imports` adds the project files that a Python file uses, directly
//!   or not. The file itself always counts.
//!   A fourth part leaves a check to `prove` and `ready`: `| late` if it is slow, `| card` if it
//!   uses the graphics card, and `| online` if it downloads something. That one runs only with
//!   --online, and until it passed they say that it is open.
//! - `@files crate | patterns`: files outside its folder that a crate's code includes.
//! - `@test crate/test | needs | patterns`: what a test program needs, and files outside its
//!   crate that it reads while it runs. The tests inside a library are `crate/lib`, those inside
//!   a program `crate/bin`, or `crate/bin/NAME` if the crate has several.
//! - `@need name | VARIABLE | path`: something outside the project. Tests that need it find its
//!   place in the variable; the path counts if the variable is not set. The need `card` is known:
//!   the graphics card, for one test program at a time. If all needs of a test program are there,
//!   its `#[ignore]`d tests run too. If one is missing, they stay out and nothing is proved.
//! - `@program name | command`: another program that `ready` starts every time, and that must
//!   end well. `{message}` stands for the file given with --message, if any.

use crate::cargo::{Crate, Target, Toolchain};
use crate::pattern::matches;
use crate::sha::{Id, Sha, object, sha};
use crate::tree::{Folder, Git, files, outside_id, stamp};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::{env, fs};

/// The text of this program. Another version may judge differently, so its proofs are its own.
pub const SOURCES: [(&str, &str); 12] = [
    ("app.rs", include_str!("app.rs")),
    ("cargo.rs", include_str!("cargo.rs")),
    ("main.rs", include_str!("main.rs")),
    ("pattern.rs", include_str!("pattern.rs")),
    ("plan.rs", include_str!("plan.rs")),
    ("process.rs", include_str!("process.rs")),
    ("program.rs", include_str!("program.rs")),
    ("proofs.rs", include_str!("proofs.rs")),
    ("run.rs", include_str!("run.rs")),
    ("sha.rs", include_str!("sha.rs")),
    ("times.rs", include_str!("times.rs")),
    ("tree.rs", include_str!("tree.rs")),
];

pub fn version() -> Id {
    static V: OnceLock<Id> = OnceLock::new();
    *V.get_or_init(|| {
        let mut s = Sha::new();
        SOURCES.iter().for_each(|(_, text)| s.piece(text));
        s.end()
    })
}

/// Whether the project holds another version of this program than the one that runs.
pub fn is_outdated(folder: &Folder) -> bool {
    folder.files.contains("crates/check/src/main.rs")
        && SOURCES.iter().any(|(f, text)| {
            folder.id(&format!("crates/check/src/{f}")) != object("blob", text.as_bytes())
        })
}

#[derive(Clone, Debug, Default)]
pub struct Rule {
    pub what: String,
    pub command: Vec<String>,
    pub inputs: Vec<String>,
    /// Cargo or rustfmt, so that the version of Rust counts.
    pub rust: bool,
    /// Left to `prove` and `ready`.
    pub late: bool,
    pub card: bool,
    pub online: bool,
}

impl Rule {
    /// The program that it starts: what follows the variables.
    pub fn program(&self) -> Option<&str> {
        self.command.iter().map(String::as_str).find(|w| variable(w).is_none())
    }
}

/// `NAME=value` in front of a program.
pub fn variable(word: &str) -> Option<(&str, &str)> {
    let is_name =
        |n: &str| n.bytes().all(|b| b.is_ascii_uppercase() || b"_0123456789".contains(&b));
    word.split_once('=').filter(|(name, _)| !name.is_empty() && is_name(name))
}

#[derive(Clone, Debug)]
struct Need {
    variable: String,
    path: String,
}

#[derive(Default)]
pub struct Config {
    rules: Vec<Rule>,
    files: BTreeMap<String, Vec<String>>,
    tests: BTreeMap<String, (Vec<String>, Vec<String>)>, // needs, patterns
    needs: BTreeMap<String, Need>,
    pub programs: Vec<(String, Vec<String>)>,
}

pub fn read_config(text: &str) -> Result<Config, String> {
    let mut c = Config::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let wrong = |why: &str| Err(format!("checks.txt line {}: {why}", n + 1));
        let part: Vec<&str> = line.split('|').map(str::trim).collect();
        let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        if let Some(about) = part[0].strip_prefix('@') {
            let twice = match (words(about).as_slice(), &part[1..]) {
                ([kind, name], [patterns]) if kind == "files" => {
                    c.files.insert(name.clone(), words(patterns)).is_some()
                }
                ([kind, name], [needs, patterns]) if kind == "test" => {
                    let about = (words(needs), words(patterns));
                    c.tests.insert(name.clone(), about).is_some()
                }
                ([kind, name], [variable, path]) if kind == "need" && name != "card" => {
                    let need = Need { variable: variable.to_string(), path: path.to_string() };
                    c.needs.insert(name.clone(), need).is_some()
                }
                ([kind, name], [command]) if kind == "program" && !command.is_empty() => {
                    c.programs.push((name.clone(), words(command)));
                    false
                }
                _ => return wrong("expected @files, @test, @need or @program with its parts"),
            };
            if twice {
                return wrong("this was said before");
            }
            continue;
        }
        let card = part.get(3) == Some(&"card");
        let online = part.get(3) == Some(&"online");
        let late = card || online || part.get(3) == Some(&"late");
        if part.len() != 3 + usize::from(late) || part[0].is_empty() || part[1].is_empty() {
            return wrong(
                "expected what | command | inputs, and perhaps | card, | late or | online",
            );
        }
        let (what, command, inputs) = (part[0].into(), words(part[1]), words(part[2]));
        let rule = Rule { what, command, inputs, card, late, online, ..Rule::default() };
        if rule.program().is_none() {
            return wrong("the command has no program");
        }
        let per_file = rule.command.iter().any(|w| w == "{}" || w == "{*}");
        if per_file == rule.what.starts_with('=') {
            return wrong("{} goes with a file pattern");
        }
        if !per_file && rule.inputs.is_empty() {
            return wrong("a single check needs inputs");
        }
        c.rules.push(rule);
    }
    Ok(c)
}

#[derive(Clone, Debug)]
pub struct Test {
    /// The folder of its crate.
    pub dir: String,
    pub kind: String,
    pub target: String,
    pub needs: Vec<String>,
    /// Files it may read while it runs. Rust code is not among them unless checks.txt says so:
    /// what of it matters is in the program.
    pub reads: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub enum Work {
    Rule(usize),
    Test(Test),
}

/// One thing to prove.
#[derive(Clone, Debug)]
pub struct Unit {
    pub name: String,
    pub file: String,
    pub work: Work,
    pub key: Id,
    pub inputs: BTreeSet<String>,
}

impl Unit {
    pub fn test(&self) -> Option<&Test> {
        if let Work::Test(t) = &self.work { Some(t) } else { None }
    }
    pub fn card(&self) -> bool {
        self.test().is_some_and(|t| t.needs.iter().any(|n| n == "card"))
    }
}

/// Where things outside the project are, and where to remember what they hold.
pub struct Outside {
    /// Folders that `../` can mean: beside this copy of the project, and beside the main one.
    beside: Vec<PathBuf>,
    pub memory: PathBuf,
}

impl Outside {
    pub fn of(root: &Path, memory: PathBuf) -> Outside {
        let main = Git::of(root).and_then(|g| {
            let shared = g.shared.canonicalize().ok()?;
            let text = shared.to_string_lossy().trim_start_matches(r"\\?\").to_string();
            PathBuf::from(text).parent().map(Path::to_path_buf)
        });
        let beside = [Some(root.to_path_buf()), main].into_iter().flatten();
        let beside = beside.filter_map(|r| r.parent().map(Path::to_path_buf)).collect();
        Outside { beside, memory }
    }

    /// None if it is a path beside the project that does not exist.
    pub fn find(&self, path: &str) -> Option<PathBuf> {
        let rest = path.strip_prefix("../")?;
        self.beside.iter().map(|b| b.join(rest)).find(|p| p.exists())
    }
}

/// A need, and what there is for it.
pub struct Found {
    /// Empty for the card.
    pub variable: String,
    pub place: Option<PathBuf>,
    /// Its content.
    pub id: Id,
}

pub struct Plan {
    pub rules: Vec<Rule>,
    pub units: Vec<Unit>,
    pub programs: Vec<(String, Vec<String>)>,
    pub needs: BTreeMap<String, Found>,
    /// For each crate folder, the files that its library may be built from.
    pub parts: BTreeMap<String, BTreeSet<String>>,
    /// For each crate folder, how many programs it has.
    pub programs_in: BTreeMap<String, usize>,
}

/// Follows what Python files use.
struct Python<'a> {
    folder: &'a Folder,
    uses: HashMap<String, Vec<String>>,
}

impl Python<'_> {
    /// Project files that a Python file may use. Any word that names a neighbour or a package
    /// of the project counts, also in strings: too many is safe, too few is not.
    fn direct(&mut self, file: &str) -> Vec<String> {
        if let Some(u) = self.uses.get(file) {
            return u.clone();
        }
        let text = self.folder.text(file);
        let words: HashSet<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
        let dir = file.rfind('/').map_or("", |i| &file[..=i]);
        let mut used = Vec::new();
        for f in &self.folder.files {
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

    fn all(&mut self, file: &str) -> BTreeSet<String> {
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
}

/// A program outside the project, and for Python the packages installed next to it.
fn tool(folder: &Folder, outside: &Outside, program: &str) -> Id {
    let mut h = Sha::new();
    h.piece(program);
    if program.contains('/') {
        let path = outside.find(program).unwrap_or_else(|| folder.root.join(program));
        h.piece(format!("{:?}", stamp(&path)));
        let packages = path.parent().and_then(Path::parent).map(|p| p.join("Lib/site-packages"));
        if let Some(Ok(list)) = packages.map(fs::read_dir) {
            let mut names: Vec<_> = list.flatten().map(|e| e.file_name()).collect();
            names.sort();
            names.iter().for_each(|n| h.piece(n.as_encoded_bytes()));
        }
    }
    h.end()
}

/// The content of something outside the project: a folder, or files of one with a `*` in the
/// last part of the path.
fn need_id(path: Option<&Path>, pattern: &str, memory: &Path) -> Id {
    let mut h = Sha::new();
    let Some(path) = path else { return sha(b"not there") };
    let last = pattern.rsplit('/').next().filter(|l| l.contains('*')).unwrap_or("**");
    for f in files(path) {
        if matches(last, &f) && !f.starts_with('.') {
            h.piece(&f);
            h.piece(outside_id(&path.join(&f), memory));
        }
    }
    h.end()
}

fn key(kind: &str, rust: Option<&Toolchain>) -> Sha {
    let mut h = Sha::new();
    h.piece(kind);
    h.piece(version());
    if let Some(r) = rust {
        h.piece(r.id);
    }
    h
}

/// The key of a whole staged tree.
pub fn tree_key(tree: &Id) -> Id {
    let mut h = key("tree", None);
    h.piece(tree);
    h.end()
}

/// The key of a built test program with everything it can meet while it runs.
pub fn program_key(folder: &Folder, test: &Test, needs: &[Id], programs: &[Id]) -> Id {
    let mut h = key("program", None);
    for id in programs.iter().chain(needs) {
        h.piece(id);
    }
    h.piece("reads");
    for f in &test.reads {
        h.piece(f);
        h.piece(folder.id(f));
    }
    h.end()
}

/// Any manifest can change with which features a shared package is built.
const MANIFESTS: [&str; 5] =
    ["Cargo.toml", "Cargo.lock", ".cargo/config.toml", "rust-toolchain", "rust-toolchain.toml"];

/// Folders of a crate whose files are not part of its library or programs.
const APART: [&str; 3] = ["tests/", "examples/", "benches/"];

fn own_part(folder: &Folder, c: &Crate, config: &Config) -> BTreeSet<String> {
    let inside = |f: &&String| {
        f.strip_prefix(&c.dir).is_some_and(|f| !APART.iter().any(|a| f.starts_with(a)))
    };
    let more = config.files.get(&c.name).into_iter().flatten().flat_map(|p| folder.find(p));
    folder.files.iter().filter(inside).cloned().chain(more).collect()
}

/// The files under tests/ that a test program may use: its own, and those of no other.
fn tests_part(folder: &Folder, c: &Crate, target: &Target) -> BTreeSet<String> {
    let places = |t: &Target| match t.source.strip_suffix("main.rs") {
        Some(dir) if t.kind == "test" => dir.to_string(),
        _ => t.source.clone(),
    };
    let others: Vec<String> =
        c.targets.iter().filter(|t| t.kind == "test" && *t != target).map(places).collect();
    let dir = format!("{}tests/", c.dir);
    let all = folder.files.iter().filter(|f| f.starts_with(&dir));
    all.filter(|f| !others.iter().any(|o| f.starts_with(o.as_str()))).cloned().collect()
}

fn rust_rules(crates: &[Crate], config: &Config) -> Vec<Rule> {
    let words = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    let mut rules = vec![];
    let editions: BTreeSet<&str> = crates.iter().map(|c| c.edition.as_str()).collect();
    for e in editions {
        // All Rust files, so also any that cargo fmt would not find
        let of = crates.iter().filter(|c| c.edition == e);
        rules.push(Rule {
            what: of.map(|c| format!("{}**/*.rs", c.dir)).collect::<Vec<_>>().join(" "),
            command: words(&format!("rustfmt --check --edition {e} {{*}}")),
            // each folder can have its own
            inputs: ["**/rustfmt.toml", "**/.rustfmt.toml"].map(String::from).to_vec(),
            rust: true,
            ..Rule::default()
        });
    }
    let mut inputs: Vec<String> = MANIFESTS.map(String::from).to_vec();
    inputs.extend(["**/clippy.toml", "**/.clippy.toml"].map(String::from));
    inputs.extend(crates.iter().map(|c| format!("{}**", c.dir)));
    inputs.extend(config.files.values().flatten().cloned());
    let mut cargo = |what: &str, command: &str, late| {
        let (what, command) = (format!("=rust {what}"), words(command));
        rules.push(Rule {
            what,
            command,
            inputs: inputs.clone(),
            rust: true,
            late,
            ..Rule::default()
        });
    };
    // For all crates in one run: cargo itself knows best which of them it affects
    // Code that is there only without a feature is seen only without it
    let lint = |features: &str| {
        format!("cargo clippy --offline --workspace --all-targets {features}-q -- -D warnings")
    };
    cargo("lint", &lint(""), false);
    cargo("lint with all features", &lint("--all-features "), false);
    if crates.iter().any(|c| c.targets.iter().any(|t| t.kind == "example")) {
        cargo("examples", "cargo build --offline --workspace --examples -q", true);
    }
    if crates.iter().any(|c| c.targets.iter().any(|t| t.kind == "lib")) {
        cargo("doc tests", "cargo test --offline --workspace --doc -q", true);
    }
    rules
}

pub fn plan(
    folder: &Folder,
    outside: &Outside,
    rust: Option<(&Toolchain, &[Crate])>,
    config: &Config,
) -> Result<Plan, String> {
    let crates = rust.map_or(&[][..], |r| r.1);
    let mut rules = if rust.is_some() { rust_rules(crates, config) } else { vec![] };
    rules.extend(config.rules.iter().cloned());

    // reading them takes time, so only what some test needs
    let wanted: BTreeSet<&String> = config.tests.values().flat_map(|t| &t.0).collect();
    let mut needs = BTreeMap::new();
    if wanted.contains(&"card".to_string()) {
        // the driver decides what the card computes
        let system = PathBuf::from(env::var_os("SystemRoot").unwrap_or_default());
        let id = outside_id(&system.join("System32/nvcuda.dll"), &outside.memory);
        needs.insert("card".to_string(), Found { variable: String::new(), place: None, id });
    }
    for (name, n) in &config.needs {
        let set = env::var_os(&n.variable).filter(|v| !v.is_empty()).map(PathBuf::from);
        // a pattern in the last part belongs to the files, not to the place
        let place = match n.path.rsplit_once('/') {
            Some((dir, last)) if last.contains('*') => dir,
            _ => &n.path,
        };
        let place = set.filter(|p| p.exists()).or_else(|| outside.find(place));
        let there = place.as_deref().filter(|_| wanted.contains(name));
        let id = need_id(there, &n.path, &outside.memory);
        needs.insert(name.clone(), Found { variable: n.variable.clone(), place, id });
    }

    let mut units = vec![];
    let mut python = Python { folder, uses: HashMap::new() };
    let mut tools: HashMap<&str, Id> = HashMap::new();
    for (r, rule) in rules.iter().enumerate() {
        let rust = rust.map(|r| r.0).filter(|_| rule.rust);
        let single = rule.what.starts_with('=');
        let mut files = BTreeSet::new();
        for p in rule.what.split_whitespace().filter(|_| !single) {
            match p.strip_prefix('!') {
                None => files.extend(folder.find(p)),
                Some(out) => {
                    let before = files.len();
                    files.retain(|f| !matches(out, f));
                    if files.len() == before {
                        return Err(format!("checks.txt: {p} takes nothing out"));
                    }
                }
            }
        }
        if single {
            files.insert(String::new());
        }
        if files.is_empty() {
            return Err(format!("no file matches {}", rule.what));
        }
        let program = rule.program().unwrap_or_default();
        let tool = *tools.entry(program).or_insert_with(|| tool(folder, outside, program));
        for file in files {
            let mut inputs = BTreeSet::new();
            for i in &rule.inputs {
                match i.as_str() {
                    "+imports" => inputs.extend(python.all(&file)),
                    i => inputs.extend(folder.find(i)),
                }
            }
            if !single {
                inputs.insert(file.clone());
            }
            let mut h = key("rule", rust);
            // the name of a single check: two of them can have the same command
            h.piece(if single { &rule.what } else { "" });
            h.piece(tool);
            h.piece(&file);
            rule.command.iter().for_each(|w| h.piece(w));
            h.piece("inputs");
            for f in &inputs {
                h.piece(f);
                h.piece(folder.id(f));
            }
            let name = if single { rule.what[1..].into() } else { label(rule, &file) };
            units.push(Unit { name, file, work: Work::Rule(r), key: h.end(), inputs });
        }
    }

    let mut parts = BTreeMap::new();
    for c in crates {
        parts.insert(c.name.clone(), own_part(folder, c, config));
    }
    let mut known = BTreeSet::new();
    for c in crates {
        for t in c.targets.iter().filter(|t| t.test) {
            let short = match t.kind.as_str() {
                "test" => t.name.clone(),
                "bin" if c.targets.iter().filter(|t| t.kind == "bin").count() > 1 => {
                    format!("bin/{}", t.name)
                }
                kind => kind.to_string(),
            };
            let name = format!("{}/{short}", c.name);
            let (wants, patterns) = config.tests.get(&name).cloned().unwrap_or_default();
            if let Some(n) = wants.iter().find(|n| !needs.contains_key(*n)) {
                return Err(format!("checks.txt: {name} needs {n}, which no line explains"));
            }
            known.insert(name.clone());
            // the crate, and all that it uses
            let (mut inputs, mut todo) = (BTreeSet::new(), vec![&c.name]);
            let mut seen = BTreeSet::new();
            while let Some(n) = todo.pop() {
                if seen.insert(n) {
                    inputs.extend(parts[n].iter().cloned());
                    todo.extend(crates.iter().filter(|c| c.name == *n).flat_map(|c| &c.uses));
                }
            }
            if t.kind == "test" {
                inputs.extend(tests_part(folder, c, t));
            }
            let mut reads: BTreeSet<String> =
                inputs.iter().filter(|f| !f.ends_with(".rs")).cloned().collect();
            for p in &patterns {
                let found = folder.find(p);
                if found.is_empty() {
                    return Err(format!("checks.txt: {name} reads {p}, which matches no file"));
                }
                reads.extend(found);
            }
            inputs.extend(reads.iter().cloned());
            let manifest =
                |f: &&String| f.ends_with("/Cargo.toml") || MANIFESTS.contains(&f.as_str());
            inputs.extend(folder.files.iter().filter(manifest).cloned());
            let mut h = key("test", rust.map(|r| r.0));
            for part in [&c.name, &t.kind, &t.name, &t.source] {
                h.piece(part);
            }
            for f in &inputs {
                h.piece(f);
                h.piece(folder.id(f));
            }
            h.piece("needs");
            for n in &wants {
                h.piece(n);
                h.piece(needs[n].id);
            }
            let work = Work::Test(Test {
                dir: c.dir.clone(),
                kind: t.kind.clone(),
                target: t.name.clone(),
                needs: wants,
                reads,
            });
            let name = format!("test {name}");
            units.push(Unit { name, file: String::new(), work, key: h.end(), inputs });
        }
    }
    // A name that is spelled wrong would silently leave something out of a key
    if let Some(t) = config.tests.keys().find(|t| !known.contains(*t)) {
        return Err(format!("checks.txt: there is no test {t}"));
    }
    if let Some(c) = config.files.keys().find(|c| !parts.contains_key(*c)) {
        return Err(format!("checks.txt: there is no crate {c}"));
    }
    if units.is_empty() {
        return Err("checks.txt holds no checks".into());
    }
    // One could pass for the other
    let (mut keys, mut names) = (HashMap::new(), HashSet::new());
    for u in &units {
        if let Some(other) = keys.insert(u.key, &u.name) {
            return Err(format!("{other} and {} are the same check twice", u.name));
        }
        if u.test().is_some() && !names.insert(&u.name) {
            return Err(format!("two test programs are called {}", u.name));
        }
    }
    let dirs = crates.iter().map(|c| (c.dir.clone(), parts.remove(&c.name).unwrap())).collect();
    let count = |c: &Crate| c.targets.iter().filter(|t| t.kind == "bin").count();
    let programs_in = crates.iter().map(|c| (c.dir.clone(), count(c))).collect();
    Ok(Plan { programs_in, rules, units, programs: config.programs.clone(), needs, parts: dirs })
}

/// Settings that a tool looks for in the folders above the project, too, if the project has none.
const FROM_ABOVE: [&[&str]; 5] = [
    &["clippy.toml", ".clippy.toml"],
    &["rustfmt.toml", ".rustfmt.toml"],
    &["pyproject.toml"],
    &["pytest.ini", ".pytest.ini", "pytest.toml", ".pytest.toml"],
    &["tox.ini"],
];

/// Refuses settings that are not in the project but would count for it.
pub fn above(folder: &Folder) -> Result<(), String> {
    let refuse = |file: PathBuf| match file.exists() {
        true => Err(format!("{} is outside the project, but counts for it", file.display())),
        false => Ok(()),
    };
    let user = PathBuf::from(env::var_os("USERPROFILE").unwrap_or_default());
    let cargo = env::var_os("CARGO_HOME").map_or_else(|| user.join(".cargo"), PathBuf::from);
    for dir in folder.root.ancestors().skip(1) {
        let names = FROM_ABOVE.iter().filter(|g| !g.iter().any(|n| folder.files.contains(*n)));
        names.flat_map(|g| g.iter()).try_for_each(|n| refuse(dir.join(n)))?;
        // Cargo takes all of them together. Those of the user are in every key
        if dir.join(".cargo") != cargo {
            ["config.toml", "config"]
                .iter()
                .try_for_each(|n| refuse(dir.join(".cargo").join(n)))?;
        }
    }
    // black's own place for a person's settings
    match folder.files.contains("pyproject.toml") {
        true => Ok(()),
        false => refuse(user.join(".black")),
    }
}

pub fn label(rule: &Rule, file: &str) -> String {
    format!("{file} ({})", tool_name(rule))
}

pub fn tool_name(rule: &Rule) -> &str {
    let word = rule.command.iter().find(|w| !w.starts_with('-') && !w.contains(['/', '{', '=']));
    word.map_or("run", |w| w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_checked() {
        let bad = |text: &str| read_config(text).is_err();
        assert!(bad("a | b") && bad("=x | run {} | a") && bad("*.py | run | a"));
        assert!(bad("=x | run | a | b") && !bad("=x | run | a | card"));
        assert!(bad("=x | NAME=1 | a") && !bad("=x | NAME=1 run | a | late"));
        assert!(bad("=x | run |") && bad("| run | a") && bad("=x || a"));
        assert!(bad("@what x | y") && bad("@test x | y") && bad("@need card | V | ../x"));
        assert!(bad("@files x | a\n@files x | b") && bad("@program x |"));
        let text = "# a note\n=x | run y | a b\n*.py | t {} |\n@files c | a b\n\
            @test c/t | card m | data/**\n@need m | M | ../m\n@program p | go {}";
        let c = read_config(text).unwrap();
        assert_eq!((c.rules.len(), c.files["c"].len(), c.programs.len()), (2, 2, 1));
        assert_eq!(c.tests["c/t"].0, ["card", "m"]);
    }

    /// A file that is missing here could change without old proofs ending.
    #[test]
    fn the_version_has_all_of_this_program() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files: Vec<String> = files(&dir).into_iter().collect();
        assert_eq!(files, SOURCES.map(|s| s.0));
    }
}
