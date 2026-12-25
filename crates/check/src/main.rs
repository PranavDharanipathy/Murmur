//! Checks the project, and proves that what is staged was checked. Start the program itself, not
//! a script: `target/release/check.exe` (build it with `cargo build --release -p check`).
//!
//! Everything is a check with a key: each test program, the lint, the format of each file, and
//! the lines of checks.txt (see plan.rs). A key is a hash of everything the result depends on:
//! sources, those of the crates it uses, manifests, data files, the version of Rust, settings,
//! the model, the graphics driver, and this program itself. A check that passed is a proof for
//! its key, in every copy of the project on this computer. A check that failed, or that said it
//! skipped something, is never a proof.
//!
//! What makes a proof safe to rely on:
//!
//! - rustc's own list of the files it used is compared with the key after every build.
//! - A test program is known by its content too: if a change leaves it the same, with the same
//!   data, it does not run again.
//! - `ready` compares git's index with the folder by content. If any file differs, or is not
//!   known to git, it works in a clean copy of what is staged instead.
//! - `scratch` trusts nothing: it builds everything anew in a clean copy, and runs every test
//!   program with only the files that its key has. A file that a key lacks makes a test fail.
//! - `ready` runs one proved test again each time, and `audit` as many as you like.
mod cargo;
mod pattern;
mod plan;
mod process;
mod program;
mod proofs;
mod run;
mod sha;
mod tree;

use cargo::Toolchain;
use plan::{Config, Outside, Plan, Unit};
use proofs::{Lock, Proof, Store};
use run::{Done, End, Place, Program};
use sha::{from_hex, hex};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs};
use tree::Folder;

const USAGE: &str = "usage: check [WHAT] [--all] [--list] [--jobs N] [--timeout SECONDS] [WORD ...]
  (nothing)      what changed in this folder, without the graphics card: for while you work
  prove          also the tests that need the card, and the examples
  ready          proves what is staged: run it before each commit and push
  pushed [REV]   whether the files of a commit (HEAD) were proved
  scratch        everything that is staged, from nothing, trusting no proof
  audit [N]      runs N (5) proved checks again, chosen by chance
  --all          run everything, also what is proved
  --list         show what would run, and run nothing
  --online       also what downloads something
  --wait         wait while a benchmark uses the graphics card
  --verbose      also name the checks that pass
  WORD           only checks whose name contains one of the words";

pub struct Options {
    all: bool,
    list: bool,
    wait: bool,
    online: bool,
    verbose: bool,
    jobs: usize,
    timeout: Duration,
    words: Vec<String>,
}

struct App {
    options: Options,
    root: PathBuf,
    store: Store,
    outside: Outside,
    start: Instant,
}

/// The checks of one folder: the project's, or a clean copy of what is staged.
struct View {
    folder: Folder,
    rust: Option<Toolchain>,
    plan: Plan,
}

#[derive(Default)]
struct Summary {
    passed: usize,
    failed: usize,
    skipped: usize,
    waiting: usize,
    unchanged: usize,
    same: usize,
    changed: usize,
}

fn chance() -> usize {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    usize::try_from(now.as_nanos() / 100 % 1_000_003).unwrap_or(0)
}

impl App {
    fn view(&self, root: &Path) -> Result<View, String> {
        let folder = Folder::read(root);
        if plan::is_outdated(&folder) {
            let how = "cargo build --release --offline -p check";
            return Err(format!("this program is not the version in {}: {how}", root.display()));
        }
        let text = folder.text("checks.txt");
        let config: Config = plan::read_config(&text)?;
        let (mut rust, mut crates) = (None, vec![]);
        if folder.files.contains("Cargo.toml") {
            let found = Toolchain::find(root, &self.outside.memory)?;
            crates = cargo::crates(&folder, &found)?;
            rust = Some(found);
        }
        let rusty = rust.as_ref().map(|r| (r, &crates[..]));
        let plan = plan::plan(&folder, &self.outside, rusty, &config)?;
        Ok(View { folder, rust, plan })
    }

    /// One run at a time in a folder: another could replace programs that this one starts.
    fn lock(&self, root: &Path) -> Result<Lock, String> {
        Lock::wait(root.join("target/checks/lock"), "this folder")
    }

    fn is_chosen(&self, u: &Unit) -> bool {
        let words = &self.options.words;
        words.is_empty() || words.iter().any(|w| u.name.contains(w.as_str()))
    }

    fn is_proved(&self, u: &Unit) -> bool {
        self.store.get(&u.key).is_some()
    }

    /// Takes out what would need the internet, and says so.
    fn without_online(&self, v: &View, units: &mut Vec<&Unit>) -> Vec<String> {
        let mut open = vec![];
        units.retain(|u| {
            let online = matches!(u.work, plan::Work::Rule(r) if v.plan.rules[r].online);
            let keep = !online || self.options.online || self.is_proved(u);
            if !keep {
                open.push(format!("NOT CHECKED: {} needs the internet (--online)", u.name));
            }
            keep
        });
        open
    }

    /// Runs these checks and remembers what passed.
    fn run(&self, v: &View, units: &[&Unit], strict: bool) -> Result<Summary, String> {
        let place = Place {
            folder: &v.folder,
            plan: &v.plan,
            rust: v.rust.as_ref(),
            outside: &self.outside,
            store: &self.store,
            options: &self.options,
            strict,
        };
        let done = place.run(units);
        // A pass counts only if nothing it depends on changed while it ran
        let after = self.view(&v.folder.root)?;
        let keys: BTreeSet<_> = after.plan.units.iter().map(|u| u.key).collect();
        let mut s = Summary::default();
        let mut programs = vec![];
        for d in &done {
            match d.end {
                End::Failed => {
                    s.failed += 1;
                    if d.unit.test().is_some() && d.program.is_none() {
                        continue; // it was not even built
                    }
                    let keys = [Some(d.unit.key), d.program.as_ref().map(|p| p.key)];
                    let wrong = keys.iter().flatten().filter(|k| self.store.get(k).is_some());
                    if wrong.inspect(|k| self.store.remove(k)).count() > 0 {
                        println!(
                            "A PROOF WAS WRONG: {} passed before with the same key. Either the \
                             test depends on chance, or its key lacks something. Find out which, \
                             and trust no other proof until `check scratch` passes.\n",
                            d.unit.name
                        );
                    }
                    continue;
                }
                End::Skipped => s.skipped += 1,
                End::Waiting => s.waiting += 1,
                End::Passed | End::Same => {}
            }
            if !matches!(d.end, End::Passed | End::Same) {
                continue;
            }
            if !keys.contains(&d.unit.key) {
                println!("{} changed while it was checked, so this proves nothing", d.unit.name);
                s.changed += 1;
                continue;
            }
            match d.end {
                End::Same => s.same += 1,
                _ => s.passed += 1,
            }
            self.remember(d)?;
            programs.extend(d.program.as_ref().map(|p| (d.unit, p)));
        }
        note_programs(&v.folder.root, &programs);
        Ok(s)
    }

    fn remember(&self, d: &Done) -> Result<(), String> {
        let name = d.unit.name.clone();
        let mut p =
            Proof { name, tests: d.tests, ignored: d.ignored, ms: d.ms, note: String::new() };
        if let Some(program) = d.program.as_ref().filter(|_| d.end == End::Passed) {
            self.store.put(&program.key, &p)?;
        }
        if d.end == End::Same {
            p.note = "the same program passed".into();
        }
        self.store.put(&d.unit.key, &p)
    }

    fn summary(&self, s: &Summary) -> String {
        let more = |n: usize, what: &str| if n > 0 { format!(", {n} {what}") } else { "".into() };
        format!(
            "{} passed, {} failed{}{}{}, {} unchanged{}, {} ms",
            s.passed,
            s.failed,
            more(s.skipped, "NOT ALL RUN"),
            more(s.waiting, "NOT RUN"),
            more(s.changed, "CHANGED MEANWHILE"),
            s.unchanged + s.same,
            if s.same > 0 { format!(" ({} built the same)", s.same) } else { "".into() },
            self.start.elapsed().as_millis()
        )
    }

    /// `check` and `prove`.
    fn check(&self, full: bool) -> Result<bool, String> {
        let _lock = self.lock(&self.root)?;
        let v = self.view(&self.root)?;
        let late =
            |u: &Unit| u.card() || matches!(u.work, plan::Work::Rule(r) if v.plan.rules[r].late);
        let (chosen, left): (Vec<&Unit>, Vec<&Unit>) = v
            .plan
            .units
            .iter()
            .filter(|u| self.is_chosen(u))
            // a check that is asked for by its name is wanted, whatever it needs
            .partition(|u| full || !late(u) || !self.options.words.is_empty());
        if chosen.is_empty() {
            return Err(format!("no check is called {}", self.options.words.join(" or ")));
        }
        let mut chosen = chosen;
        let open = self.without_online(&v, &mut chosen);
        let (stale, same): (Vec<&Unit>, Vec<&Unit>) =
            chosen.into_iter().partition(|u| self.options.all || !self.is_proved(u));
        let left = left.iter().filter(|u| !self.is_proved(u)).count();
        if self.options.list {
            stale.iter().for_each(|u| println!("{}", u.name));
            println!("{} to run, {} unchanged", stale.len(), same.len());
            return Ok(true);
        }
        let mut s = Summary::default();
        if !stale.is_empty() {
            s = self.run(&v, &stale, false)?;
        }
        s.unchanged = same.len();
        let left = if left > 0 { format!("; {left} left for `prove`") } else { "".into() };
        println!("{}{left}", self.summary(&s));
        open.iter().for_each(|o| println!("{o}"));
        Ok(s.failed == 0 && (!full || s.skipped + s.waiting + s.changed == 0))
    }

    /// The folder whose files are exactly those that are staged, and what to say about it.
    fn exact(&self, index: &tree::Index, always_copy: bool) -> Result<(PathBuf, String), String> {
        let folder = Folder::read(&self.root);
        let differ = tree::differences(&folder, index);
        if differ.is_empty() && !always_copy {
            return Ok((self.root.clone(), "this folder is exactly what is staged".into()));
        }
        let copy = self.root.join("target/clean/tree");
        tree::export(&self.root, index, &copy)?;
        let some = differ.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ");
        let why = match differ.len() {
            0 => "in a clean copy".into(),
            n => format!("in a clean copy, because {n} files here are not as staged ({some})"),
        };
        Ok((copy, why))
    }

    /// Proves the staged tree.
    fn ready(&self) -> Result<bool, String> {
        let _lock = self.lock(&self.root)?;
        let index = tree::staged(&self.root)?;
        let id = tree::tree_id(&index);
        let (root, how) = self.exact(&index, false)?;
        let v = self.view(&root)?;
        let mut all: Vec<&Unit> = v.plan.units.iter().collect();
        let mut open = self.without_online(&v, &mut all);
        let (stale, same): (Vec<&Unit>, Vec<&Unit>) =
            all.iter().partition(|u| self.options.all || !self.is_proved(u));
        println!("tree {}, {how}", &hex(&id)[..12]);
        if self.options.list {
            stale.iter().for_each(|u| println!("{}", u.name));
            println!("{} to run, {} proved", stale.len(), same.len());
            return Ok(true);
        }
        let mut s = Summary::default();
        if !stale.is_empty() {
            s = self.run(&v, &stale, false)?;
        }
        s.unchanged = same.len();
        let sample = self.sample(&v, &same)?;
        let mut good = true;
        for (name, command) in &v.plan.programs {
            match self.program(command, &hex(&id)) {
                Ok(None) => open.push(format!("NOT CHECKED: {name}: {} is not there", command[0])),
                Ok(Some(ms)) => println!("{name} passed ({ms} ms)"),
                Err(e) => {
                    println!("FAILED {name}\n{e}\n");
                    good = false;
                }
            }
        }
        println!("{}{sample}", self.summary(&s));
        open.iter().for_each(|o| println!("{o}"));
        let missing: Vec<&str> =
            all.iter().filter(|u| !self.is_proved(u)).map(|u| u.name.as_str()).collect();
        if !missing.is_empty() || !good {
            println!("NOT READY: {} not proved: {}", missing.len(), missing.join(", "));
            return Ok(false);
        }
        if tree::staged(&self.root).map(|i| tree::tree_id(&i)) != Ok(id) {
            println!("NOT READY: something else was staged meanwhile");
            return Ok(false);
        }
        let proofs: Vec<Proof> = all.iter().filter_map(|u| self.store.get(&u.key)).collect();
        let tests = proofs.iter().map(|p| p.tests).sum();
        let ignored: usize = proofs.iter().map(|p| p.ignored).sum();
        let proof = Proof {
            name: format!("tree {}", hex(&id)),
            tests,
            ignored,
            ms: self.start.elapsed().as_millis(),
            note: open.join("\n"),
        };
        self.store.put(&plan::tree_key(&id), &proof)?;
        let but = if open.is_empty() { "" } else { ", except what is NOT CHECKED above" };
        println!("READY: {} checks with {tests} tests hold ({ignored} ignored){but}", all.len());
        Ok(true)
    }

    /// Another program that has a say. None: it is not there.
    fn program(&self, command: &[String], tree: &str) -> Result<Option<u128>, String> {
        let path = match command[0].contains('/') {
            true => self.outside.find(&command[0]).unwrap_or_else(|| self.root.join(&command[0])),
            false => PathBuf::from(&command[0]),
        };
        if command[0].contains('/') && !path.is_file() {
            return Ok(None);
        }
        let mut c = Command::new(path);
        c.args(command[1..].iter().map(|w| w.replace("{tree}", tree))).current_dir(&self.root);
        let start = Instant::now();
        let e = process::run(c, self.options.timeout)?;
        match e.good && e.skipped().is_empty() {
            true => Ok(Some(start.elapsed().as_millis())),
            false => Err(e.tail()),
        }
    }

    /// Runs one quick test again whose proof was just relied on, if its program is still there.
    fn sample(&self, v: &View, proved: &[&Unit]) -> Result<String, String> {
        let text = fs::read_to_string(v.folder.root.join(PROGRAMS)).unwrap_or_default();
        let mut found = vec![];
        for line in text.lines() {
            let [key, program, id, path] = line.splitn(4, ' ').collect::<Vec<_>>()[..] else {
                continue;
            };
            let unit = proved.iter().find(|u| hex(&u.key) == key && !u.card());
            let quick = |u: &&&Unit| self.store.get(&u.key).is_some_and(|p| p.ms < 1000);
            if let (Some(unit), Some(program), Some(id)) =
                (unit.filter(quick), from_hex(program), from_hex(id))
            {
                found.push((*unit, Program { path: path.into(), id, key: program }));
            }
        }
        if found.is_empty() {
            return Ok(String::new());
        }
        let (unit, program) = found.swap_remove(chance() % found.len());
        let bytes = fs::read(&program.path).unwrap_or_default();
        if program::id(&bytes) != program.id {
            return Ok(String::new()); // built again since
        }
        let place = Place {
            folder: &v.folder,
            plan: &v.plan,
            rust: v.rust.as_ref(),
            outside: &self.outside,
            store: &self.store,
            options: &self.options,
            strict: false,
        };
        let d = place.do_test(unit, program.clone());
        if d.end != End::Passed {
            self.store.remove(&unit.key);
            self.store.remove(&program.key);
            println!("A PROOF WAS WRONG: {} was run again and did not pass\n", unit.name);
        }
        Ok(format!("; ran {} again", unit.name))
    }

    /// Everything from nothing.
    fn scratch(&self) -> Result<bool, String> {
        let _lock = self.lock(&self.root)?;
        let index = tree::staged(&self.root)?;
        let clean = self.root.join("target/clean");
        if clean.exists() {
            fs::remove_dir_all(&clean).map_err(|e| format!("{}: {e}", clean.display()))?;
        }
        let (root, how) = self.exact(&index, true)?;
        println!("tree {}, {how}, without any proof", &hex(&tree::tree_id(&index))[..12]);
        let v = self.view(&root)?;
        let mut all: Vec<&Unit> = v.plan.units.iter().filter(|u| self.is_chosen(u)).collect();
        let open = self.without_online(&v, &mut all);
        let s = self.run(&v, &all, true)?;
        println!("{}", self.summary(&s));
        open.iter().for_each(|o| println!("{o}"));
        Ok(s.passed == all.len())
    }

    fn audit(&self) -> Result<bool, String> {
        let count = self.options.words.first().map_or(Ok(5), |w| w.parse::<usize>());
        let count = count.map_err(|_| "audit needs a number")?;
        let _lock = self.lock(&self.root)?;
        let v = self.view(&self.root)?;
        let mut proved: Vec<&Unit> = v.plan.units.iter().filter(|u| self.is_proved(u)).collect();
        let (all, mut chosen) = (proved.len(), vec![]);
        while chosen.len() < count && !proved.is_empty() {
            // a prime step, because the time changes little from one choice to the next
            let at = (chance() + 7919 * chosen.len()) % proved.len();
            chosen.push(proved.swap_remove(at));
        }
        if chosen.is_empty() {
            return Err("nothing is proved here yet".into());
        }
        let s = self.run(&v, &chosen, false)?;
        println!("{} of {all} proofs again: {}", chosen.len(), self.summary(&s));
        Ok(s.passed == chosen.len())
    }

    fn pushed(&self) -> Result<bool, String> {
        let revision = self.options.words.first().map_or("HEAD", String::as_str);
        let out = tree::git(&self.root, &["rev-parse", &format!("{revision}^{{tree}}")])?;
        let text = String::from_utf8_lossy(&out).trim().to_string();
        let id = from_hex(&text).ok_or("git gives no tree")?;
        let proof = self.store.get(&plan::tree_key(&id));
        match &proof {
            None => println!("{revision} was NOT proved: tree {}", &text[..12]),
            Some(p) => {
                println!("{revision} was proved: tree {}, {} tests", &text[..12], p.tests);
                p.note.lines().for_each(|l| println!("{l}"));
            }
        }
        Ok(proof.is_some())
    }
}

/// The test programs that passed and are still there, for `sample`.
const PROGRAMS: &str = "target/checks/programs.txt";

fn note_programs(root: &Path, new: &[(&Unit, &Program)]) {
    let file = root.join(PROGRAMS);
    let old = fs::read_to_string(&file).unwrap_or_default();
    // cargo gives a test program the same name each time, so the path says which is replaced
    let mut lines: BTreeMap<String, String> = old
        .lines()
        .filter_map(|l| Some((l.splitn(4, ' ').nth(3)?.to_string(), l.to_string())))
        .collect();
    for (unit, p) in new {
        let path = p.path.display().to_string();
        lines.insert(
            path.clone(),
            format!("{} {} {} {path}", hex(&unit.key), hex(&p.key), hex(&p.id)),
        );
    }
    let text = lines.into_values().collect::<Vec<_>>().join("\n");
    // without it only the sample is missed
    let _ = fs::write(file, text);
}

fn go() -> Result<bool, String> {
    let start = Instant::now();
    // a quarter of the processor: the laptop stays usable
    let quarter = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(4));
    let mut o = Options {
        all: false,
        list: false,
        wait: false,
        online: false,
        verbose: false,
        jobs: 0,
        timeout: Duration::from_secs(900),
        words: vec![],
    };
    let mut args = env::args().skip(1);
    while let Some(a) = args.next() {
        let mut number = || {
            let n = args.next().and_then(|x| x.parse::<f64>().ok()).filter(|&n| n > 0.0);
            n.ok_or(format!("{a} needs a number\n{USAGE}"))
        };
        match a.as_str() {
            "--all" => o.all = true,
            "--list" => o.list = true,
            "--wait" => o.wait = true,
            "--online" => o.online = true,
            "--verbose" => o.verbose = true,
            "--jobs" => o.jobs = (number()? as usize).max(1),
            "--timeout" => o.timeout = Duration::from_secs_f64(number()?.min(1e6)),
            x if x.starts_with('-') => return Err(USAGE.into()),
            _ => o.words.push(a),
        }
    }
    if o.jobs == 0 {
        // a benchmark would measure this program too
        o.jobs = if process::benchmark_runs() { 2.min(quarter) } else { quarter };
        if o.jobs < quarter && !o.list {
            println!("a benchmark runs, so this takes only {} threads and longer", o.jobs);
        }
    }
    let known = ["check", "prove", "ready", "pushed", "scratch", "audit"];
    let what = match o.words.first() {
        Some(w) if known.contains(&w.as_str()) => o.words.remove(0),
        _ => "check".into(),
    };
    if what == "ready" && !o.words.is_empty() {
        return Err(format!("ready proves everything, so it takes no words\n{USAGE}"));
    }
    if ["scratch", "audit"].contains(&&*what) {
        o.all = true;
    }
    let here = env::current_dir().map_err(|e| e.to_string())?;
    let root = here.ancestors().find(|d| d.join("checks.txt").is_file());
    let root = root.ok_or("no checks.txt here or above")?.to_path_buf();
    let store = Store::open()?;
    let outside = Outside::of(&root, store.0.join("outside"));
    let app = App { options: o, root, store, outside, start };
    match what.as_str() {
        "prove" => app.check(true),
        "ready" => app.ready(),
        "pushed" => app.pushed(),
        "scratch" => app.scratch(),
        "audit" => app.audit(),
        _ => app.check(false),
    }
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
