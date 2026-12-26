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
//!   known to git, it works in a clean copy of what is staged instead, outside the project. At
//!   the end it compares again. READY means that nothing failed, was left out, waits or changed.
//! - Cargo goes by times and keys by content: times.rs keeps the two together.
//! - Checks see only a few known variables, and settings above the project are refused.
//! - A proof rests on others: if one is found wrong, all that were built on it end, up to those
//!   of whole commits.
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
mod times;
mod tree;

use cargo::Toolchain;
use plan::{Config, Outside, Plan, Unit};
use proofs::{Lock, Proof, Store};
use run::{Done, End, Place, Program};
use sha::{from_hex, hex};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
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
  --message FILE a commit message for the programs that `ready` starts
  --no-card      leave the graphics card alone; what needs it counts as not run
  --online       also what downloads something
  --wait         wait while a benchmark uses the graphics card
  --verbose      also name the checks that pass
  WORD           only checks whose name contains one of the words";

pub struct Options {
    all: bool,
    list: bool,
    wait: bool,
    online: bool,
    no_card: bool,
    message: Option<PathBuf>,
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

impl View {
    /// Whether cargo builds something for it, in the folders of times.rs.
    fn builds(&self, u: &Unit) -> bool {
        match u.work {
            plan::Work::Test(_) => true,
            plan::Work::Rule(r) => {
                let rule = &self.plan.rules[r];
                rule.rust && rule.program() == Some("cargo")
            }
        }
    }

    /// All files that cargo may build from.
    fn built_from(&self) -> BTreeSet<String> {
        let units = self.plan.units.iter().filter(|u| self.builds(u));
        units.flat_map(|u| u.inputs.iter().cloned()).collect()
    }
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

impl Summary {
    /// Everything that was to run did, and passed.
    fn is_good(&self) -> bool {
        self.failed + self.skipped + self.waiting + self.changed == 0
    }
}

fn chance() -> usize {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    usize::try_from(now.as_nanos() / 100 % 1_000_003).unwrap_or(0)
}

impl App {
    /// All about a folder comes from this one look at it.
    fn view(&self, folder: Folder) -> Result<View, String> {
        let root = &folder.root;
        if plan::is_outdated(&folder) {
            let how = "cargo build --release --offline -p check";
            return Err(format!("this program is not the version in {}: {how}", root.display()));
        }
        let config: Config = plan::read_config(&folder.text("checks.txt"))?;
        let (mut rust, mut crates) = (None, vec![]);
        if folder.files.contains("Cargo.toml") {
            plan::above(&folder)?;
            let found = Toolchain::find(root, &self.outside.memory)?;
            crates = cargo::crates(&folder, &found)?;
            rust = Some(found);
        }
        let rusty = rust.as_ref().map(|r| (r, &crates[..]));
        let plan = plan::plan(&folder, &self.outside, rusty, &config)?;
        Ok(View { folder, rust, plan })
    }

    /// Runs the checks that `pick` wants. If cargo must build, files may need new times first,
    /// and then the folder is looked at again; the view that was used comes back.
    fn run_some(
        &self,
        mut v: View,
        pick: &dyn Fn(&View, &Unit) -> bool,
        strict: bool,
    ) -> Result<(View, Summary), String> {
        let began = times::now();
        for _ in 0..5 {
            let units: Vec<&Unit> = v.plan.units.iter().filter(|u| pick(&v, u)).collect();
            let builds = units.iter().any(|u| v.builds(u));
            if !builds || !times::settle(&v.folder, &v.built_from(), began)? {
                if units.is_empty() {
                    return Ok((v, Summary::default()));
                }
                let s = self.run(&v, &units, strict, builds)?;
                return Ok((v, s));
            }
            v = self.view(Folder::read(&v.folder.root))?;
        }
        Err("the files change all the time".into())
    }

    /// One run at a time in a folder: another could replace programs that this one starts.
    fn lock(&self, root: &Path) -> Result<Lock, String> {
        Lock::wait(root.join("target/checks/lock"), "this folder")
    }

    fn is_chosen(&self, u: &Unit) -> bool {
        let words = &self.options.words;
        words.is_empty() || words.iter().any(|w| u.name.contains(w.as_str()))
    }

    /// It needs the card, which this run must leave alone.
    fn is_card(&self, u: &Unit) -> bool {
        self.options.no_card && u.card()
    }

    fn is_proved(&self, u: &Unit) -> bool {
        self.store.get(&u.key).is_some()
    }

    /// It would need the internet, which nobody allowed.
    fn is_open(&self, v: &View, u: &Unit) -> bool {
        let online = matches!(u.work, plan::Work::Rule(r) if v.plan.rules[r].online);
        online && !self.options.online && !self.is_proved(u)
    }

    fn open(&self, v: &View, chosen: impl Fn(&Unit) -> bool) -> Vec<String> {
        let open = v.plan.units.iter().filter(|u| chosen(u) && self.is_open(v, u));
        open.map(|u| format!("NOT CHECKED: {} needs the internet (--online)", u.name)).collect()
    }

    /// Runs these checks and remembers what passed.
    fn run(
        &self,
        v: &View,
        units: &[&Unit],
        strict: bool,
        builds: bool,
    ) -> Result<Summary, String> {
        let place = Place {
            folder: &v.folder,
            plan: &v.plan,
            rust: v.rust.as_ref(),
            outside: &self.outside,
            store: &self.store,
            options: &self.options,
            strict,
        };
        if builds {
            times::open(&v.folder.root)?;
        }
        let done = place.run(units);
        // A pass counts only if nothing it depends on changed while it ran, also if that was
        // undone since
        let after = Folder::read(&v.folder.root);
        if builds {
            times::close(&v.folder, &after, &v.built_from())?;
        }
        let after = self.view(after)?;
        let keys: BTreeSet<_> = after.plan.units.iter().map(|u| u.key).collect();
        let stayed = |u: &Unit| {
            keys.contains(&u.key)
                && u.inputs.iter().all(|f| v.folder.is_same(&after.folder, f, strict))
        };
        let mut s = Summary::default();
        let mut programs = vec![];
        for d in &done {
            match d.end {
                End::Failed => {
                    s.failed += 1;
                    if d.unit.test().is_some() && d.program.is_none() {
                        continue; // it was not even built
                    }
                    let mut wrong = self.store.refute(&d.unit.key)?;
                    if let Some(p) = &d.program {
                        wrong |= self.store.refute(&p.key)?;
                    }
                    if wrong {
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
            if !stayed(d.unit) {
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
            Proof { name, tests: d.tests, ignored: d.ignored, ms: d.ms, ..Proof::default() };
        if let Some(program) = &d.program {
            if d.end == End::Passed {
                self.store.put(&program.key, &p)?;
            }
            // if this is found wrong later, all that had the same program were wrong
            p.on = vec![program.key];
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
        let v = self.view(Folder::read(&self.root))?;
        let named = !self.options.words.is_empty();
        let late = |v: &View, u: &Unit| {
            u.card() || matches!(u.work, plan::Work::Rule(r) if v.plan.rules[r].late)
        };
        // a check that is asked for by its name is wanted, whatever it needs
        let chosen = |v: &View, u: &Unit| self.is_chosen(u) && (full || named || !late(v, u));
        let stale = |v: &View, u: &Unit| {
            chosen(v, u) && !self.is_open(v, u) && (self.options.all || !self.is_proved(u))
        };
        let count = |what: &dyn Fn(&View, &Unit) -> bool| {
            v.plan.units.iter().filter(|u| what(&v, u)).count()
        };
        if count(&chosen) == 0 {
            return Err(format!("no check is called {}", self.options.words.join(" or ")));
        }
        let open = self.open(&v, |u| chosen(&v, u));
        let same = count(&chosen) - count(&stale) - open.len();
        let left = count(&|v, u| self.is_chosen(u) && !chosen(v, u) && !self.is_proved(u));
        if self.options.list {
            v.plan.units.iter().filter(|u| stale(&v, u)).for_each(|u| println!("{}", u.name));
            println!("{} to run, {same} unchanged", count(&stale));
            return Ok(true);
        }
        let (_, mut s) = self.run_some(v, &stale, false)?;
        s.unchanged = same;
        let left = if left > 0 { format!("; {left} left for `prove`") } else { "".into() };
        println!("{}{left}", self.summary(&s));
        open.iter().for_each(|o| println!("{o}"));
        // what was asked for by its name and did not run is no success either
        Ok(s.is_good() && !(named && !open.is_empty()))
    }

    /// Where the clean copy of this folder is: outside the project, whose settings would count
    /// for a folder inside it.
    fn copy(&self) -> Result<PathBuf, String> {
        let all = std::path::absolute(self.store.0.join("copies")).map_err(|e| e.to_string())?;
        if all.starts_with(&self.root) {
            return Err("the folder for proofs must be outside the project".into());
        }
        // those of projects that are gone, such as old worktrees
        for old in fs::read_dir(&all).into_iter().flatten().flatten().map(|e| e.path()) {
            let of = fs::read_to_string(old.join("of.txt"));
            if of.is_ok_and(|of| !Path::new(&of).exists()) {
                let _ = fs::remove_dir_all(&old);
            }
        }
        let of = self.root.display().to_string();
        let own = all.join(&hex(&sha::sha(of.as_bytes()))[..12]);
        fs::create_dir_all(&own)
            .and_then(|()| fs::write(own.join("of.txt"), of))
            .map_err(|e| format!("{}: {e}", own.display()))?;
        Ok(own)
    }

    /// The files exactly as they are staged, here or in the clean copy.
    fn exact(&self, index: &tree::Index, always_copy: bool) -> Result<(View, String), String> {
        let folder = Folder::read(&self.root);
        let mut differ = tree::differences(&folder, index);
        if differ.is_empty() && !always_copy {
            let v = self.view(folder)?;
            // Ignored files are no difference, unless a check would use one
            let used = v.plan.units.iter().flat_map(|u| &u.inputs);
            match used.filter(|f| !index.contains_key(*f)).min() {
                None => return Ok((v, "this folder is exactly what is staged".into())),
                Some(f) => differ.push(f.clone()),
            }
        }
        let copy = self.copy()?.join("tree");
        tree::export(&self.root, index, &copy)?;
        let folder = Folder::read(&copy);
        if !tree::differences(&folder, index).is_empty() {
            return Err("the clean copy changed".into());
        }
        let some = differ.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ");
        let why = match differ.len() {
            0 => "in a clean copy".into(),
            n => format!("in a clean copy, because {n} files here are not as staged ({some})"),
        };
        Ok((self.view(folder)?, why))
    }

    /// Proves the staged tree.
    fn ready(&self) -> Result<bool, String> {
        let _lock = self.lock(&self.root)?;
        let index = tree::staged(&self.root)?;
        let id = tree::tree_id(&index);
        let (v, how) = self.exact(&index, false)?;
        println!("tree {}, {how}", &hex(&id)[..12]);
        let open = self.open(&v, |_| true);
        let stale =
            |v: &View, u: &Unit| !self.is_open(v, u) && (self.options.all || !self.is_proved(u));
        let proved: Vec<Unit> = v
            .plan
            .units
            .iter()
            .filter(|u| !stale(&v, u) && !self.is_open(&v, u))
            .cloned()
            .collect();
        if self.options.list {
            let stale: Vec<&Unit> = v.plan.units.iter().filter(|u| stale(&v, u)).collect();
            stale.iter().for_each(|u| println!("{}", u.name));
            println!("{} to run, {} proved", stale.len(), proved.len());
            return Ok(true);
        }
        let (v, mut s) = self.run_some(v, &stale, false)?;
        s.unchanged = proved.len();
        let (sample, sample_good) = self.sample(&v, &proved)?;

        // Everything that speaks against it
        let mut against = vec![];
        let all: Vec<&Unit> = v.plan.units.iter().filter(|u| !self.is_open(&v, u)).collect();
        let missing: Vec<&str> =
            all.iter().filter(|u| !self.is_proved(u)).map(|u| u.name.as_str()).collect();
        if !missing.is_empty() {
            against.push(format!("{} not proved: {}", missing.len(), missing.join(", ")));
        }
        if !s.is_good() {
            against.push("not everything that ran was good".into());
        }
        if !sample_good {
            against.push("a proof was wrong".into());
        }
        for (name, command) in &v.plan.programs {
            match self.program(command) {
                Ok(ms) => println!("{name} passed ({ms} ms)"),
                Err(e) => {
                    println!("FAILED {name}\n{e}\n");
                    against.push(format!("{name} did not say that all is well"));
                }
            }
        }
        // The last look: at the same files as the first, by content
        let last = Folder::read(&v.folder.root);
        for folder in [&v.folder, &last] {
            let differ = tree::differences(folder, &index);
            if !differ.is_empty() {
                against.push(format!("files changed meanwhile: {}", differ.join(", ")));
            }
        }
        if tree::staged(&self.root).map(|i| tree::tree_id(&i)) != Ok(id) {
            against.push("something else was staged meanwhile".into());
        }

        println!("{}{sample}", self.summary(&s));
        open.iter().for_each(|o| println!("{o}"));
        if !against.is_empty() {
            println!("NOT READY: {}", against.join("; "));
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
            on: all.iter().map(|u| u.key).collect(),
            note: open.join("\n"),
        };
        self.store.put(&plan::tree_key(&id), &proof)?;
        let but = if open.is_empty() { "" } else { ", except what is NOT CHECKED above" };
        println!("READY: {} checks with {tests} tests hold ({ignored} ignored){but}", all.len());
        Ok(true)
    }

    /// Another program that has a say. Returns how long it took.
    fn program(&self, command: &[String]) -> Result<u128, String> {
        let path = match command[0].contains('/') {
            true => self.outside.find(&command[0]).unwrap_or_else(|| self.root.join(&command[0])),
            false => PathBuf::from(&command[0]),
        };
        if command[0].contains('/') {
            let built = fs::metadata(&path).and_then(|m| m.modified());
            let built = built.map_err(|_| format!("{} is not there: build it", command[0]))?;
            // one of ours, built from another source than the one that is here
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let source = self.root.join("crates").join(name);
            for f in tree::files(&source) {
                let time = fs::metadata(source.join(&f)).and_then(|m| m.modified());
                if time.map_or(true, |t| t > built) {
                    return Err(format!("{} is older than its {f}: build it again", command[0]));
                }
            }
        }
        let mut c = process::command(path);
        for w in &command[1..] {
            match (w.as_str(), &self.options.message) {
                ("{message}", Some(file)) => drop(c.arg(file)),
                ("{message}", None) => {}
                _ => drop(c.arg(w)),
            }
        }
        c.current_dir(&self.root);
        let start = Instant::now();
        let e = process::run(c, self.options.timeout)?;
        match e.good && e.skipped().is_empty() {
            true => Ok(start.elapsed().as_millis()),
            false => Err(e.tail()),
        }
    }

    /// Runs one quick test again whose proof was just relied on, if its program is still there.
    /// False: it did not pass.
    fn sample(&self, v: &View, proved: &[Unit]) -> Result<(String, bool), String> {
        let text = fs::read_to_string(v.folder.root.join(PROGRAMS)).unwrap_or_default();
        let mut found = vec![];
        for line in text.lines() {
            let [key, program, id, path] = line.splitn(4, ' ').collect::<Vec<_>>()[..] else {
                continue;
            };
            let unit = proved.iter().find(|u| hex(&u.key) == key && !u.card());
            let quick = |u: &&Unit| self.store.get(&u.key).is_some_and(|p| p.ms < 1000);
            if let (Some(unit), Some(program), Some(id)) =
                (unit.filter(quick), from_hex(program), from_hex(id))
            {
                found.push((unit, Program { path: path.into(), id, key: program }));
            }
        }
        if found.is_empty() {
            return Ok((String::new(), true));
        }
        let (unit, program) = found.swap_remove(chance() % found.len());
        let bytes = fs::read(&program.path).unwrap_or_default();
        if program::id(&bytes) != program.id {
            return Ok((String::new(), true)); // built again since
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
            self.store.refute(&unit.key)?;
            self.store.refute(&program.key)?;
            println!("A PROOF WAS WRONG: {} was run again and did not pass\n", unit.name);
        }
        Ok((format!("; ran {} again", unit.name), d.end == End::Passed))
    }

    /// Everything from nothing.
    fn scratch(&self) -> Result<bool, String> {
        let _lock = self.lock(&self.root)?;
        let index = tree::staged(&self.root)?;
        let clean = self.copy()?;
        fs::remove_dir_all(&clean).map_err(|e| format!("{}: {e}", clean.display()))?;
        let (v, how) = self.exact(&index, true)?;
        println!("tree {}, {how}, without any proof", &hex(&tree::tree_id(&index))[..12]);
        let chosen = |v: &View, u: &Unit| self.is_chosen(u) && !self.is_open(v, u);
        let count = v.plan.units.iter().filter(|u| chosen(&v, u)).count();
        let open = self.open(&v, |u| self.is_chosen(u));
        let (_, s) = self.run_some(v, &chosen, true)?;
        println!("{}", self.summary(&s));
        open.iter().for_each(|o| println!("{o}"));
        Ok(s.is_good() && s.passed == count)
    }

    fn audit(&self) -> Result<bool, String> {
        let count = self.options.words.first().map_or(Ok(5), |w| w.parse::<usize>());
        let count = count.map_err(|_| "audit needs a number")?;
        let _lock = self.lock(&self.root)?;
        let v = self.view(Folder::read(&self.root))?;
        let proved = v.plan.units.iter().filter(|u| self.is_proved(u) && !self.is_card(u));
        let mut proved: Vec<sha::Id> = proved.map(|u| u.key).collect();
        let (all, mut chosen) = (proved.len(), vec![]);
        while chosen.len() < count && !proved.is_empty() {
            // a prime step, because the time changes little from one choice to the next
            let at = (chance() + 7919 * chosen.len()) % proved.len();
            chosen.push(proved.swap_remove(at));
        }
        if chosen.is_empty() {
            return Err("nothing is proved here yet".into());
        }
        let (_, s) = self.run_some(v, &|_, u| chosen.contains(&u.key), false)?;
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
        no_card: false,
        message: None,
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
            "--no-card" => o.no_card = true,
            "--message" => {
                let file = args.next().ok_or("--message needs a file")?;
                o.message = Some(std::path::absolute(&file).map_err(|e| e.to_string())?);
            }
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
