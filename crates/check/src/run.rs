//! Runs checks: cargo builds once, and programs that don't disturb each other run side by side.

use crate::app::Options;
use crate::cargo::{Built, Toolchain, built};
use crate::plan::{self, Plan, Rule, Test, Unit, Work, program_key, tool_name, variable};
use crate::process::{Ended, benchmark_runs, command, run, run_and_read};
use crate::proofs::{Lock, Store};
use crate::sha::Id;
use crate::times::{BUILD, LINT};
use crate::tree::Folder;
use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    Passed,
    /// Its test program came out the same as one that passed.
    Same,
    Failed,
    /// Some of it was left out, so nothing is proved.
    Skipped,
    /// A benchmark uses the graphics card.
    Waiting,
}

pub struct Done<'a> {
    pub unit: &'a Unit,
    pub end: End,
    pub ms: u128,
    pub tests: usize,
    pub ignored: usize,
    pub program: Option<Program>,
}

/// A test program that was built.
#[derive(Clone)]
pub struct Program {
    pub path: PathBuf,
    pub id: Id,
    /// The program with everything it can meet.
    pub key: Id,
}

/// Everything a run works with.
pub struct Place<'a> {
    pub folder: &'a Folder,
    pub plan: &'a Plan,
    pub rust: Option<&'a Toolchain>,
    pub outside: &'a plan::Outside,
    pub store: &'a Store,
    pub options: &'a Options,
    /// Every test program alone, and with only the files that its key has.
    pub strict: bool,
}

enum Job<'a> {
    Rule(&'a Rule, Vec<&'a Unit>),
    Test(&'a Unit, Program),
}

/// Jobs that wait for a thread. Closed: no more will come.
#[derive(Default)]
struct Queue<'a> {
    jobs: Mutex<(VecDeque<Job<'a>>, bool)>,
    news: Condvar,
}

impl<'a> Queue<'a> {
    fn add(&self, job: Job<'a>) {
        self.jobs.lock().unwrap().0.push_back(job);
        self.news.notify_one();
    }
    fn close(&self) {
        self.jobs.lock().unwrap().1 = true;
        self.news.notify_all();
    }
    fn next(&self) -> Option<Job<'a>> {
        let mut jobs = self.jobs.lock().unwrap();
        loop {
            match jobs.0.pop_front() {
                Some(j) => return Some(j),
                None if jobs.1 => return None,
                None => jobs = self.news.wait(jobs).unwrap(),
            }
        }
    }
}

/// Moves files of a clean copy away, so that a test sees only those it may read.
struct Curtain {
    root: PathBuf,
    away: PathBuf,
    all: BTreeSet<String>,
    hidden: BTreeSet<String>,
}

impl Curtain {
    fn new(folder: &Folder) -> Curtain {
        let away = folder.root.with_extension("hidden");
        let _ = fs::remove_dir_all(&away);
        let (root, all) = (folder.root.clone(), folder.files.clone());
        Curtain { root, away, all, hidden: BTreeSet::new() }
    }

    fn show(&mut self, only: impl Fn(&String) -> bool) -> Result<(), String> {
        for f in &self.all {
            let (here, there) = (self.root.join(f), self.away.join(f));
            let say = |e: std::io::Error| format!("{f} can't be hidden or shown: {e}");
            match (only(f), self.hidden.contains(f)) {
                (true, true) => {
                    fs::rename(&there, &here).map_err(say)?;
                    self.hidden.remove(f);
                }
                (false, false) => {
                    fs::create_dir_all(there.parent().unwrap()).map_err(say)?;
                    fs::rename(&here, &there).map_err(say)?;
                    self.hidden.insert(f.clone());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        let _ = self.show(|_| true);
    }
}

/// Does the work only if exactly these files are to be seen: a test that sees more could pass
/// with a file that its key lacks.
fn behind<T>(
    curtain: &mut Curtain,
    reads: &BTreeSet<String>,
    work: impl FnOnce() -> T,
) -> Result<T, String> {
    curtain.show(|f| reads.contains(f))?;
    Ok(work())
}

impl<'a> Place<'a> {
    /// Cargo with a folder for what it builds that nothing else uses (see times.rs).
    fn cargo(&self, rust: &Toolchain, folder: &str, jobs: usize) -> Command {
        let mut c = rust.command("cargo", jobs);
        c.env("CARGO_TARGET_DIR", self.folder.root.join(folder));
        c.current_dir(&self.folder.root);
        c
    }

    fn command(&self, rule: &Rule, units: &[&Unit]) -> Command {
        let mut words = vec![];
        for w in &rule.command {
            match w.as_str() {
                "{*}" | "{}" => words.extend(units.iter().map(|u| u.file.clone())),
                _ => words.push(w.clone()),
            }
        }
        let first = words.iter().position(|w| variable(w).is_none()).unwrap_or(0);
        let program = &words[first];
        let jobs = self.options.jobs;
        let mut c = match self.rust {
            // What the lint makes is of no use to a build, and in a folder of its own it need not
            // wait for one
            Some(r) if rule.rust && is_lint(rule) => self.cargo(r, LINT, jobs.div_ceil(2)),
            Some(r) if rule.rust && program == "cargo" => self.cargo(r, BUILD, jobs),
            Some(r) if rule.rust && r.has(program) => r.command(program, jobs),
            _ if program.contains('/') => {
                let found = self.outside.find(program);
                command(found.unwrap_or_else(|| self.folder.root.join(program)))
            }
            _ => command(program),
        };
        let mut words = words.clone();
        if is_cargo(rule) {
            // after the subcommand: says what was built, for the comparison with the key
            words.insert(first + 2, JSON.into());
        }
        c.args(&words[first + 1..]).envs(words[..first].iter().filter_map(|w| variable(w)));
        c.current_dir(&self.folder.root).env("PYTHONUTF8", "1");
        if !rule.online {
            c.env("HF_HUB_OFFLINE", "1"); // no other check downloads a model
        }
        c
    }

    fn test_command(&self, test: &Test, program: &Path) -> Command {
        let mut c = command(program);
        let dir = self.folder.root.join(&test.dir);
        c.arg("--show-output").current_dir(&dir).env("CARGO_MANIFEST_DIR", &dir);
        if !test.needs.is_empty() && self.missing(test).is_empty() {
            c.arg("--include-ignored");
        }
        for need in test.needs.iter().map(|n| &self.plan.needs[n]) {
            if let Some(place) = need.place.as_ref().filter(|_| !need.variable.is_empty()) {
                c.env(&need.variable, place);
            }
        }
        c.env("RUST_TEST_THREADS", self.options.jobs.to_string());
        c
    }

    /// The needs of a test that are not there. Whether there is a card shows when it runs.
    fn missing<'t>(&self, test: &'t Test) -> Vec<&'t str> {
        let is_missing = |name: &&String| {
            let need = &self.plan.needs[*name];
            need.place.is_none() && !need.variable.is_empty()
        };
        test.needs.iter().filter(is_missing).map(String::as_str).collect()
    }

    fn tell(&self, name: &str, ms: u128, result: &Result<(), (End, String)>) {
        match result {
            Err((End::Failed, text)) => println!("FAILED {name} ({ms} ms)\n{text}\n"),
            Err((_, text)) => println!("NOT ALL RUN {name} ({ms} ms)\n{text}\n"),
            Ok(()) if self.options.verbose => println!("passed {name} ({ms} ms)"),
            Ok(()) => {}
        }
    }

    fn do_rule(&self, rule: &'a Rule, units: Vec<&'a Unit>) -> Vec<Done<'a>> {
        let name = match &units[..] {
            [one] => one.name.clone(),
            many => format!("{} files ({})", many.len(), tool_name(rule)),
        };
        let start = Instant::now();
        let (mut wrong, mut built_any) = (None, !is_cargo(rule));
        let ended = run_and_read(self.command(rule, &units), self.options.timeout, |line| {
            if let Some(b) = built(&self.folder.root, line).filter(|_| is_cargo(rule)) {
                built_any = true;
                wrong = wrong.take().or(self.uses_only(&b, &units[0].inputs).err());
            }
        });
        let result = match ended {
            Err(e) => Err((End::Failed, e)),
            Ok(e) if e.good && wrong.is_some() => Err((End::Failed, wrong.unwrap())),
            Ok(e) if e.good && !built_any => {
                Err((End::Failed, "cargo does not say what it looked at".into()))
            }
            Ok(e) if !e.good => Err((End::Failed, e.tail())),
            Ok(e) => match e.skipped() {
                s if s.is_empty() => Ok(()),
                s => Err((End::Skipped, s.join("\n"))),
            },
        };
        let ms = start.elapsed().as_millis();
        self.tell(&name, ms, &result);
        let end = result.err().map_or(End::Passed, |e| e.0);
        let done = |unit| Done { unit, end, ms, tests: 0, ignored: 0, program: None };
        units.into_iter().map(done).collect()
    }

    pub fn do_test(&self, unit: &'a Unit, program: Program) -> Done<'a> {
        let start = Instant::now();
        let test = unit.test().unwrap();
        let command = self.test_command(test, &program.path);
        let result =
            run(command, self.options.timeout).map_err(|e| (End::Failed, e)).and_then(judge);
        let missing = self.missing(test);
        let result = result.and_then(|(tests, ignored)| {
            if ignored == 0 || missing.is_empty() {
                return Ok((tests, ignored));
            }
            let why = format!("{ignored} tests are ignored, not there: {}", missing.join(", "));
            Err((End::Skipped, why))
        });
        let ms = start.elapsed().as_millis();
        let (tests, ignored) = result.as_ref().copied().unwrap_or_default();
        let result = result.map(|_| ());
        self.tell(&unit.name, ms, &result);
        let end = result.err().map_or(End::Passed, |e| e.0);
        Done { unit, end, ms, tests, ignored, program: Some(program) }
    }

    /// Builds all test programs. Those that must run go to the queues as soon as each is there;
    /// `done` hears of the others. After an error with `true` nothing about this build is sure;
    /// with `false` cargo failed, and what was built before that was built right.
    fn build(
        &self,
        units: &[&'a Unit],
        send: impl Fn(&'a Unit, Program),
        done: impl Fn(Done<'a>),
    ) -> Result<(), (bool, String)> {
        let unsure = |e: String| (true, e);
        let rust = self.rust.ok_or_else(|| unsure("tests without cargo".into()))?;
        let mut cargo = self.cargo(rust, BUILD, self.options.jobs);
        // The same programs as from `cargo test --no-run`, but that would stop at the first error,
        // and what can be built is worth testing
        cargo.args(["build", "--offline", "--workspace", "--tests", "--keep-going", "-q", JSON]);

        let (mut all, mut wrong) = (Vec::<Built>::new(), None);
        let mut left: Vec<&'a Unit> = units.to_vec();
        let mut look = |b: Built| {
            // the crates that this one uses came before it, so they were looked at
            self.compare(&b)?;
            all.push(b);
            // An outer test can start the programs of its crate, which may come after it
            let is_ready = |t: &Test| {
                all.iter().any(|b| b.test && is_of(b, t))
                    && (t.kind != "test"
                        || Some(&programs_of(t, &all).count()) == self.plan.programs_in.get(&t.dir))
            };
            let (now, later) = left.iter().partition(|u| u.test().is_some_and(is_ready));
            left = later;
            let now: Vec<&'a Unit> = now;
            for unit in now {
                let program = self.program(unit, &all)?;
                match self.store.get(&program.key).filter(|_| !self.options.all) {
                    None => send(unit, program),
                    Some(p) => done(Done {
                        unit,
                        end: End::Same,
                        ms: p.ms,
                        tests: p.tests,
                        ignored: p.ignored,
                        program: Some(program),
                    }),
                }
            }
            Ok(())
        };
        let e = run_and_read(cargo, self.options.timeout, |line| {
            if wrong.is_none()
                && let Some(b) = built(&self.folder.root, line)
            {
                wrong = look(b).err();
            }
        });
        let e = e.map_err(unsure)?;
        if let Some(e) = wrong {
            return Err(unsure(e));
        }
        if !e.good {
            return Err((false, Ended { out: String::new(), ..e }.tail()));
        }
        let count = all.iter().filter(|b| b.test).count();
        let want = self.plan.units.iter().filter(|u| u.test().is_some()).count();
        if count != want {
            return Err(unsure(format!("cargo has {count} test programs, not {want}")));
        }
        match left.first() {
            Some(u) => Err(unsure(format!("cargo did not build {} with its programs", u.name))),
            None => Ok(()),
        }
    }

    /// The key of a test program that was built, and of the programs of its crate.
    fn program(&self, unit: &Unit, all: &[Built]) -> Result<Program, String> {
        let test = unit.test().unwrap();
        let read = |p: &PathBuf| {
            let bytes = fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
            Ok::<Id, String>(crate::program::id(&bytes))
        };
        let own = all.iter().find(|b| b.test && is_of(b, test)).and_then(|b| b.program.clone());
        let path = own.ok_or(format!("cargo did not build {}", unit.name))?;
        let id = read(&path)?;
        let others = programs_of(test, all).map(read).collect::<Result<Vec<_>, _>>()?;
        let needs: Vec<Id> = test.needs.iter().map(|n| self.plan.needs[n].id).collect();
        let key = program_key(self.folder, test, &needs, &[&[id][..], &others].concat());
        Ok(Program { path, id, key })
    }

    /// The keys were made before the build, from what the plan expected. Here rustc says what it
    /// really used.
    fn compare(&self, b: &Built) -> Result<(), String> {
        let mut units = self.plan.units.iter();
        let allowed = match b.test {
            true => units.find(|u| u.test().is_some_and(|t| is_of(b, t))).map(|u| &u.inputs),
            false => self.plan.parts.get(&b.dir),
        };
        self.uses_only(b, allowed.ok_or(format!("{}{} is not in the plan", b.dir, b.name))?)
    }

    fn uses_only(&self, b: &Built, allowed: &BTreeSet<String>) -> Result<(), String> {
        for f in b.uses(&self.folder.root)? {
            if !allowed.contains(&f) {
                return Err(format!(
                    "{}{} is built from {f}, which its key does not have: name it in checks.txt \
                     with @files",
                    b.dir, b.name
                ));
            }
        }
        Ok(())
    }

    /// Waits for the card, or says that it is not free.
    fn card(&self) -> Result<Option<Lock>, String> {
        if self.options.no_card {
            return Ok(None);
        }
        let lock = Lock::wait(self.store.0.join("card.lock"), "the graphics card")?;
        let mut told = false;
        while benchmark_runs() {
            if !self.options.wait {
                return Ok(None);
            }
            if !told {
                println!("waiting for the benchmark that uses the graphics card");
                told = true;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        Ok(Some(lock))
    }

    fn do_job(&self, job: Job<'a>) -> Vec<Done<'a>> {
        match job {
            Job::Rule(rule, units) => self.do_rule(rule, units),
            Job::Test(unit, program) => vec![self.do_test(unit, program)],
        }
    }

    fn do_card_job(&self, job: Job<'a>) -> Vec<Done<'a>> {
        let end = match self.card() {
            Ok(Some(_lock)) => return self.do_job(job),
            Ok(None) => End::Waiting,
            Err(e) => {
                println!("{e}");
                End::Failed
            }
        };
        let (units, program) = match job {
            Job::Rule(_, units) => (units, None),
            Job::Test(unit, program) => (vec![unit], Some(program)),
        };
        let done = |unit: &'a Unit| {
            let why = match self.options.no_card {
                true => "it needs the graphics card (--no-card)",
                false => "a benchmark uses the graphics card (--wait waits)",
            };
            println!("NOT RUN {}: {why}", unit.name);
            Done { unit, end, ms: 0, tests: 0, ignored: 0, program: program.clone() }
        };
        units.into_iter().map(done).collect()
    }

    /// Runs all of these, and returns how each ended.
    pub fn run(&self, units: &[&'a Unit]) -> Vec<Done<'a>> {
        let (mut cargo, mut lint, mut rules) = (vec![], vec![], vec![]);
        for (r, rule) in self.plan.rules.iter().enumerate() {
            let mine = units.iter().filter(|u| matches!(u.work, Work::Rule(i) if i == r));
            for part in groups(rule, mine.copied().collect()) {
                let list = match is_cargo(rule) {
                    true if is_lint(rule) => &mut lint,
                    true => &mut cargo,
                    false => &mut rules,
                };
                list.push((rule, part));
            }
        }
        let tests: Vec<&Unit> = units.iter().copied().filter(|u| u.test().is_some()).collect();
        let (any, card, results) = (Queue::default(), Queue::default(), Mutex::new(vec![]));
        let (alone, failed) = (Mutex::new(vec![]), Mutex::new(None));
        for (rule, units) in rules {
            let queue = if rule.card { &card } else { &any };
            queue.add(Job::Rule(rule, units));
        }
        std::thread::scope(|s| {
            s.spawn(|| {
                if !tests.is_empty() {
                    let start = Instant::now();
                    let send = |unit: &'a Unit, program| match (self.strict, unit.card()) {
                        (true, _) => alone.lock().unwrap().push((unit, program)),
                        (_, true) => card.add(Job::Test(unit, program)),
                        (_, false) => any.add(Job::Test(unit, program)),
                    };
                    let same = |done| results.lock().unwrap().push(done);
                    if let Err((unsure, e)) = self.build(&tests, send, same) {
                        let ms = start.elapsed().as_millis();
                        println!("FAILED to build the tests ({ms} ms)\n{e}\n");
                        *failed.lock().unwrap() = Some(unsure);
                    }
                }
                any.close();
                card.close();
                for (rule, units) in cargo {
                    let done = self.do_rule(rule, units);
                    results.lock().unwrap().extend(done);
                }
            });
            s.spawn(|| {
                for (rule, units) in lint {
                    let done = self.do_rule(rule, units);
                    results.lock().unwrap().extend(done);
                }
            });
            for _ in 0..self.options.jobs {
                s.spawn(|| {
                    while let Some(job) = any.next() {
                        let done = self.do_job(job);
                        results.lock().unwrap().extend(done);
                    }
                });
            }
            s.spawn(|| {
                while let Some(job) = card.next() {
                    let done = self.do_card_job(job);
                    results.lock().unwrap().extend(done);
                }
            });
        });
        let mut results = results.into_inner().unwrap();
        let alone = alone.into_inner().unwrap();
        let mut curtain = (!alone.is_empty()).then(|| Curtain::new(self.folder));
        for (unit, program) in alone {
            let reads = &unit.test().unwrap().reads;
            let job = Job::Test(unit, program.clone());
            let work = || if unit.card() { self.do_card_job(job) } else { self.do_job(job) };
            let done = behind(curtain.as_mut().unwrap(), reads, work).unwrap_or_else(|e| {
                println!("NOT RUN {}: {e}", unit.name);
                let program = Some(program);
                vec![Done { unit, end: End::Skipped, ms: 0, tests: 0, ignored: 0, program }]
            });
            if done.iter().any(|d| d.end == End::Failed) {
                println!(
                    "It saw only the files that its key has. If it misses one, name it in \
                     checks.txt with @test.\n"
                );
            }
            results.extend(done);
        }
        drop(curtain);
        if let Some(unsure) = failed.into_inner().unwrap() {
            if unsure {
                results.retain(|d: &Done| d.unit.test().is_none());
            }
            let done: BTreeSet<&str> = results.iter().map(|d| d.unit.name.as_str()).collect();
            let left = tests.iter().filter(|u| !done.contains(u.name.as_str()));
            let left: Vec<Done> = left
                .map(|&unit| Done {
                    unit,
                    end: End::Failed,
                    ms: 0,
                    tests: 0,
                    ignored: 0,
                    program: None,
                })
                .collect();
            results.extend(left);
        }
        results
    }
}

/// Makes cargo say what it built, and show errors as always.
const JSON: &str = "--message-format=json-render-diagnostics";

fn is_cargo(rule: &Rule) -> bool {
    rule.rust && rule.program() == Some("cargo")
}

fn is_lint(rule: &Rule) -> bool {
    rule.command.iter().any(|w| w == "clippy")
}

fn is_of(b: &Built, t: &Test) -> bool {
    t.dir == b.dir && t.kind == b.kind && t.target == b.name
}

/// The programs of its crate, which an outer test can start. Tests inside the crate can't.
fn programs_of<'b>(test: &Test, all: &'b [Built]) -> impl Iterator<Item = &'b PathBuf> {
    let mine = all.iter().filter(|b| test.kind == "test" && b.dir == test.dir && b.kind == "bin");
    mine.filter(|b| !b.test).filter_map(|b| b.program.as_ref())
}

/// Reads what the test program says about itself: how many tests ran, and how many are ignored.
fn judge(e: Ended) -> Result<(usize, usize), (End, String)> {
    if !e.good {
        return Err((End::Failed, e.tail()));
    }
    let skipped = e.skipped();
    if !skipped.is_empty() {
        return Err((End::Skipped, skipped.join("\n")));
    }
    let line = e.out.lines().rev().find_map(|l| l.strip_prefix("test result: ok. "));
    let count = |what: &str| {
        let part = line?.split("; ").find_map(|p| p.strip_suffix(what))?;
        part.trim().parse::<usize>().ok()
    };
    match (count("passed"), count("ignored")) {
        (Some(0), Some(n)) if n > 0 => Err((End::Skipped, format!("all {n} tests are ignored"))),
        (Some(passed), Some(ignored)) => Ok((passed, ignored)),
        _ => Err((End::Failed, "it does not say how its tests went".into())),
    }
}

fn groups<'a>(rule: &Rule, units: Vec<&'a Unit>) -> Vec<Vec<&'a Unit>> {
    if !rule.command.iter().any(|w| w == "{*}") {
        return units.into_iter().map(|u| vec![u]).collect();
    }
    // a Windows command line holds at most 32,767 characters
    let (mut groups, mut size) = (Vec::<Vec<&Unit>>::new(), usize::MAX);
    for u in units {
        if size > 20_000 {
            groups.push(vec![]);
            size = 0;
        }
        size += u.file.len() + 3;
        groups.last_mut().unwrap().push(u);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::files;
    use std::os::windows::fs::OpenOptionsExt;

    fn ended(good: bool, out: &str, err: &str) -> Ended {
        Ended { good, out: out.into(), err: err.into(), why: "exit code: 1".into() }
    }

    #[test]
    fn test_programs_are_judged() {
        let ok = "\nrunning 3 tests\n\ntest result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; \
            0 filtered out; finished in 0.10s\n\n";
        assert!(matches!(judge(ended(true, ok, "")), Ok((3, 1))));
        assert!(matches!(judge(ended(false, ok, "")), Err((End::Failed, _))));
        // said by the test itself, or by what it printed while it passed
        let skipped = |e| matches!(judge(e), Err((End::Skipped, _)));
        assert!(skipped(ended(true, ok, "\nskipped: no card\n")));
        assert!(skipped(ended(true, &format!("---- x stdout ----\nskipped: no card\n{ok}"), "")));
        assert!(skipped(ended(true, &ok.replace("3 passed", "0 passed"), "")));
        assert!(matches!(judge(ended(true, "fine", "")), Err((End::Failed, _))));
    }

    #[test]
    fn nothing_runs_if_a_file_cannot_be_hidden() {
        let dir = std::env::temp_dir().join(format!("curtain-{}", std::process::id()));
        /// Deletes the folder, also if the test fails.
        struct Gone<'a>(&'a Path);
        impl Drop for Gone<'_> {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(self.0);
            }
        }
        let _gone = Gone(&dir);
        let (root, away) = (dir.join("tree"), dir.join("hidden"));
        fs::create_dir_all(&root).unwrap();
        ["a", "b", "c"].iter().for_each(|f| fs::write(root.join(f), f).unwrap());
        let mut curtain = Curtain::new(&Folder::read(&root));
        let reads = BTreeSet::from(["a".to_string()]);
        // somebody holds the file, so it can't be moved
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(root.join("b")).unwrap();
        assert!(behind(&mut curtain, &reads, || panic!("it ran")).is_err());
        drop(held);
        let seen = behind(&mut curtain, &reads, || files(&root)).unwrap();
        assert_eq!(seen, reads);
        drop(curtain);
        assert_eq!((files(&root).len(), files(&away).len()), (3, 0));
    }
}
