//! The command line. Run it from the root of the repository.

use bench::engines::Config;
use bench::first::{self, Roles};
use bench::load::{KINDS, LIMIT, Load, burn_card, burn_processor, wait_for_quiet};
use bench::report::{Session, split};
use bench::rounds::{self, Lab, Log};
use bench::rules::judge;
use bench::session::{self, Contestant, Pause, Plan, Pool, Results};
use bench::sets::{Lists, Set};
use bench::util::{Fallible, Fields, now, read_lines};
use bench::watch::Watch;
use bench::{old, worker};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const USAGE: &str = "usage, from the root of the repository:
  bench run SET...         times faster-whisper, the Rust Murmur and the Python Murmur
  bench load SET...        the same with the processor, the card and both busy
  bench report FILE        the overall tables of a result file
  bench first FILE         the first-text table from the lines of live runs
  bench judge FILE FIRST   applies the rules to both; --record IDEA also logs the verdict
  bench changes FILE A B   what engine B fixed and broke in the texts of A; --show prints them
  bench clock FILE         do slow phrases begin on a sleepy card?
  bench check FILE...      scores saved texts again and lists every difference
  bench score FILE...      scores saved texts, first texts too
  bench round ROUND.json   runs a round of experiments on tuning speech
  bench final ROUND.json   measures its winner on final speech; --first FILE adds live times
  bench log                every result so far

options:
  --names none|equal|full  which lists to try, can be repeated. none: no list. equal: the same
                           names for all. full: Murmur gets pronunciations too. Default: none
  --engine NAME=CONFIG     times these instead, can be repeated. CONFIG is
                           'clips fw|murmur-rust|murmur-nano MODEL DEVICE PRECISION BEAM OPTIONS',
                           OPTIONS '-' or names=1,said=1,extra=150,how=correct|sound|step|fit
  --repeats 3  --recordings 0 (all)
  --warm 8                 untimed calls after loading, and again when all engines are ready
  --pause 0|SECONDS|real   rest before every phrase, so that a sleeping card shows
  --minutes 30             most time under load, for load
  --avoid WORD             load: wait while a program with this in its command line works
  --no-card                do not ask nvidia-smi about the card
  --out FILE               default ../speech/results/bench-TIME.jsonl
  --sets FOLDER            default ../speech/sets
  --lists FOLDER           names.json and rare_words.json, default lab/murmur
  --whisper FILE           Whisper's tokenizer.json, default ../models/fw-turbo/tokenizer.json
  --log FILE               default lab/results/experiments.jsonl
  --ours NAME --base NAME --python NAME   the engines in the lines of live runs";

struct Args {
    plain: Vec<String>,
    options: Vec<(String, String)>,
}

impl Args {
    fn read(args: impl Iterator<Item = String>) -> Fallible<Args> {
        const SWITCHES: [&str; 2] = ["no-card", "show"];
        const OPTIONS: [&str; 18] = [
            "names",
            "engine",
            "repeats",
            "warm",
            "recordings",
            "pause",
            "minutes",
            "avoid",
            "out",
            "sets",
            "lists",
            "whisper",
            "log",
            "first",
            "record",
            "ours",
            "base",
            "python",
        ];
        let (mut plain, mut options, mut args) = (vec![], vec![], args);
        while let Some(arg) = args.next() {
            match arg.strip_prefix("--") {
                Some(name) if SWITCHES.contains(&name) => options.push((name.into(), "1".into())),
                Some(name) if OPTIONS.contains(&name) => {
                    let value = args.next().ok_or(format!("{arg} needs a value"))?;
                    options.push((name.into(), value));
                }
                Some(_) => return Err(format!("unknown option {arg}")),
                None => plain.push(arg),
            }
        }
        Ok(Args { plain, options })
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.options.iter().filter(|o| o.0 == name).map(|o| &o.1[..]).collect()
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.all(name).last().copied()
    }

    fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn path(&self, name: &str, default: &str) -> PathBuf {
        self.get(name).unwrap_or(default).into()
    }

    fn number(&self, name: &str, default: usize) -> Fallible<usize> {
        let parse = |x: &str| x.parse().map_err(|_| format!("--{name} needs a number, not {x}"));
        self.get(name).map_or(Ok(default), parse)
    }

    fn set(&self, name: &str) -> PathBuf {
        self.path("sets", "../speech/sets").join(name)
    }

    fn whisper(&self) -> PathBuf {
        self.path("whisper", "../models/fw-turbo/tokenizer.json")
    }

    fn lists(&self) -> Fallible<Lists> {
        Lists::open(&self.path("lists", "lab/murmur"), &self.whisper())
    }

    fn log(&self) -> Log {
        Log(self.path("log", "lab/results/experiments.jsonl"))
    }

    fn roles(&self) -> Roles {
        let name = |x| self.get(x).map(String::from);
        Roles { ours: name("ours"), base: name("base"), python: name("python") }
    }

    fn contestants(&self) -> Fallible<Vec<Contestant>> {
        let mut out: Vec<Contestant> =
            self.all("engine").into_iter().map(Contestant::parse).collect::<Fallible<_>>()?;
        let mut lists = self.all("names");
        if lists.is_empty() && out.is_empty() {
            lists.push("none");
        }
        const ENGINES: [(&str, &str); 3] = [
            ("faster-whisper", "clips fw ../models/fw-turbo cuda float16 1"),
            ("murmur", "clips murmur-rust ../models/nano cuda bfloat16 1"),
            ("python-murmur", "clips murmur-nano ../models/nano cuda bfloat16 1"),
        ];
        for list in lists {
            for (i, (name, config)) in ENGINES.into_iter().enumerate() {
                let (label, options) = match (list, i) {
                    ("none", _) => (name.to_string(), "-"),
                    ("equal", _) | ("full", 0) => (format!("{name}, names"), "names=1"),
                    ("full", _) => (format!("{name}, names and pronunciations"), "names=1,said=1"),
                    _ => return Err(format!("--names is none, equal or full, not {list}")),
                };
                if out.iter().all(|c| c.name != label) {
                    let config = Config::parse(&format!("{config} {options}"))?;
                    out.push(Contestant { name: label, config });
                }
            }
        }
        let mut names: Vec<&str> = out.iter().map(|c| &c.name[..]).collect();
        names.sort();
        names.dedup();
        if names.len() < out.len() { Err("two engines have the same name".into()) } else { Ok(out) }
    }

    fn results(&self) -> Fallible<(PathBuf, Results)> {
        let name = format!("../speech/results/bench-{}.jsonl", now(false)[..19].replace(':', ""));
        let path = self.path("out", &name);
        let results = Results::create(&path)?;
        Ok((path, results))
    }
}

/// Reads a result file and does something with each session in it.
fn each_session(
    args: &Args,
    path: &str,
    mut work: impl FnMut(&Session) -> Fallible<()>,
) -> Fallible<()> {
    let (lines, lists) = (read_lines(Path::new(path))?, args.lists()?);
    let sessions = split(&lines);
    if sessions.is_empty() {
        return Err(format!("{path}: no sessions"));
    }
    for lines in sessions {
        let set = Set::without_audio(&args.set(lines[0]["set"].as_str().unwrap_or_default()))?;
        work(&Session::read(lines, &set, &lists)?)?;
    }
    Ok(())
}

fn run(args: &Args, under_load: bool) -> Fallible<()> {
    let contestants = args.contestants()?;
    let (lists, watch) = (args.lists()?, Watch::start(!args.has("no-card")));
    let (path, mut out) = args.results()?;
    println!("results: {}", path.display());
    let mut pool = Pool::new(&args.whisper());
    let pause = Pause::parse(args.get("pause").unwrap_or("0"))?;
    let repeats = args.number("repeats", 3)?;
    if repeats == 0 {
        return Err("--repeats must be at least 1".into());
    }
    let mut left = Duration::from_secs(60 * args.number("minutes", 30)? as u64);
    let avoid: Vec<String> = args.all("avoid").into_iter().map(String::from).collect();
    if args.plain.is_empty() {
        return Err("name at least one set".into());
    }
    for name in &args.plain {
        let set = Set::open(&args.set(name))?;
        let turns: Vec<(&str, usize)> = if under_load {
            [KINDS, KINDS].concat().into_iter().map(|kind| (kind, 1)).collect()
        } else {
            vec![("none", repeats)]
        };
        for (kind, repeats) in turns {
            let mut load = None;
            if under_load {
                wait_for_quiet(&avoid)?;
            }
            let is_loaded = !["none", "idle"].contains(&kind);
            let began = Instant::now(); // the time of the load's programs starts now too
            if is_loaded {
                if left < LIMIT {
                    println!("no time under load is left, so '{kind}' is not measured");
                    continue;
                }
                let model = contestants.iter().find(|c| c.config.engine != "fw");
                let model = model.map_or("../models/nano", |c| &c.config.model);
                load = Some(Load::start(kind, model, LIMIT)?);
            }
            let from = out.lines.len();
            let plan = Plan {
                set: &set,
                lists: &lists,
                contestants: &contestants,
                repeats,
                warm: args.number("warm", 8)?,
                pause,
                recordings: args.number("recordings", 0)?,
                until: is_loaded.then(|| began + LIMIT - Duration::from_secs(15)),
                load: kind,
            };
            session::run(&mut pool, &watch, &plan, &mut out)?;
            if let Some(mut load) = load.take() {
                out.write(json!({"event": "load", "lasted": load.lasts()}))?;
                left = left.saturating_sub(began.elapsed());
            }
            println!("\n{}", Session::read(&out.lines[from..], &set, &lists)?.write());
        }
    }
    Ok(())
}

/// Rounds of experiments with the real engines.
struct Real<'a> {
    args: &'a Args,
    lists: Lists,
    log: Log,
}

impl Real<'_> {
    fn session(
        &self,
        configs: &[&str],
        set: &str,
        repeats: u64,
        limit: u64,
    ) -> Fallible<Vec<Value>> {
        let contestant = |(i, c): (usize, &&str)| -> Fallible<Contestant> {
            Ok(Contestant { name: format!("{i}: {c}"), config: Config::parse(c)? })
        };
        let contestants: Vec<Contestant> =
            configs.iter().enumerate().map(contestant).collect::<Fallible<_>>()?;
        let set = Set::open(&self.args.set(set))?;
        let watch = Watch::start(!self.args.has("no-card"));
        let (_, mut out) = self.args.results()?;
        let began = Instant::now();
        let limit = Duration::from_secs(limit);
        let mut pool = Pool::new(&self.args.whisper());
        pool.start_limit = limit;
        let plan = Plan {
            set: &set,
            lists: &self.lists,
            contestants: &contestants,
            repeats: repeats as usize,
            warm: self.args.number("warm", 8)?,
            pause: Pause::None,
            recordings: 0,
            until: Some(began + limit),
            load: "none",
        };
        session::run(&mut pool, &watch, &plan, &mut out)?;
        let session = Session::read(&out.lines, &set, &self.lists)?;
        Ok(session.all.iter().map(|m| session.result(m)).collect())
    }
}

impl Lab for Real<'_> {
    fn log(&self) -> Fallible<Vec<Value>> {
        self.log.read()
    }

    fn append(&mut self, entry: Fields) -> Fallible<()> {
        self.log.append(entry)
    }

    fn measure(&mut self, configs: &[&str], set: &str, repeats: u64, limit_s: u64) -> Vec<Value> {
        let mut results = self
            .session(configs, set, repeats, limit_s)
            .unwrap_or_else(|error| configs.iter().map(|_| rounds::failure(&error)).collect());
        for r in &mut results {
            // as before: an engine that silently runs on the processor is no result
            if r["device"] == "cuda" && r["gpu_mb"].as_f64().is_some_and(|mb| mb < 200.0) {
                *r = rounds::failure("ran on the processor, not the GPU");
            }
        }
        results
    }
}

fn round(args: &Args, path: &str, last: bool) -> Fallible<()> {
    let plan = rounds::read_plan(Path::new(path))?;
    let mut lab = Real { args, lists: args.lists()?, log: args.log() };
    if !last {
        return rounds::run(&plan, &mut lab);
    }
    let set = plan["final_set"].as_str().unwrap_or("final");
    let first = args
        .get("first")
        .map(|file| first::times(&read_lines(Path::new(file))?, set, args.roles()));
    let verdict = rounds::finals(&plan, &mut lab, first.transpose()?)?;
    println!("{}: {}", verdict.verdict, verdict.reason);
    Ok(())
}

/// Why a session can't meet the goal, however good its numbers are.
fn partly(s: &Session, live: &[Value]) -> Option<String> {
    let all = s.set.recordings.len();
    let heard = first::recordings(live, &s.set.name);
    let live = s.set.recordings.iter().filter(|r| heard.contains(&r.id)).count();
    let timed = s.refs.len();
    if timed < all || live < all {
        return Some(format!("only {timed} of {all} recordings timed, and {live} live"));
    }
    s.is_load_gone.then(|| "the load ended early".into())
}

/// Judges the overall times and the first texts together. Both are needed to meet the goal.
fn judge_files(args: &Args, overall: &str, live: &str) -> Fallible<()> {
    let live = read_lines(Path::new(live))?;
    each_session(args, overall, |s| {
        let set = &s.set.name;
        let first = first::times(&live, set, args.roles());
        let [ours, theirs, old] = first.unwrap_or_else(|error| {
            println!("{set}: {error}");
            Default::default()
        });
        let partly = partly(s, &live);
        for m in s.all.iter().filter(|m| m.config.engine == "murmur-rust") {
            let base = s.all.iter().find(|b| b.config.engine == "fw" && b.names == m.names);
            let no_base = || json!({"error": "faster-whisper was not timed with this list"});
            let (mut result, mut base) = (s.result(m), base.map_or_else(no_base, |b| s.result(b)));
            let complete = base.get("error").is_none();
            for (to, times) in [(&mut result, &ours), (&mut base, &theirs)] {
                if to.get("error").is_none() {
                    to["first_ms"] = times.clone();
                }
            }
            let python = json!({"first_ms": old});
            let mut verdict = judge(&json!({}), &result, &base, Some(&python));
            if let Some(why) = partly.as_ref().filter(|_| verdict.kept()) {
                verdict.verdict = "promising";
                let comma = if verdict.reason.is_empty() { "" } else { ", " };
                verdict.reason = format!("{}{comma}{why}", verdict.reason);
            }
            println!(
                "{set}, {}: {} {:?} {}",
                m.name, verdict.verdict, verdict.scores, verdict.reason
            );
            if m.names > 0 {
                println!("  the live lines do not say whether they had this list of names");
            }
            if let Some(idea) = args.get("record") {
                if !complete {
                    println!("  the baseline is not complete, which is recorded too");
                }
                let log = args.log();
                let number = bench::rules::next_round(&log.read()?) - 1;
                let mut entry = vec![("event", json!("final")), ("round", json!(number))];
                entry.push(("set", json!(set)));
                entry.push(("idea", json!(idea)));
                entry.push(("config", json!(m.config.text)));
                entry.push(("baseline", base));
                entry.push(("result", result));
                log.append([entry, verdict.fields()].concat())?;
            }
        }
        Ok(())
    })
}

/// Scores result files again. `compare`: with the scores that were saved.
fn again(args: &Args, files: &[String], compare: bool) -> Fallible<()> {
    let lists = args.lists()?;
    let mut sets: HashMap<String, Option<Set>> = HashMap::new();
    let mut checked = old::Checked::default();
    for file in files {
        let name = Path::new(file).file_stem().unwrap_or_default().to_string_lossy().to_string();
        for (i, row) in read_lines(Path::new(file))?.iter().enumerate() {
            let set = row["set"].as_str().unwrap_or_default().to_string();
            let set = sets
                .entry(set.clone())
                .or_insert_with(|| Set::without_audio(&args.set(&set)).ok())
                .as_ref();
            let engine = row["engine"].as_str().or(row["mode"].as_str()).unwrap_or("?");
            let label = format!("{name} line {} ({engine})", i + 1);
            if compare {
                checked.line(&label, row, &lists, set);
            } else {
                match old::describe(&label, row, &lists, set) {
                    Ok(text) => print!("{text}"),
                    Err(error) => println!("{error}"),
                }
            }
        }
    }
    if compare {
        for line in &checked.skipped {
            println!("not compared, {line}");
        }
        for line in &checked.differences {
            println!("DIFFERENT, {line}");
        }
        println!(
            "{} rows with texts, {} numbers compared, {} differences, {} rows without texts",
            checked.rows,
            checked.scores,
            checked.differences.len(),
            checked.skipped.len()
        );
    }
    Ok(())
}

fn work() -> Fallible<()> {
    let mut all = std::env::args().skip(1);
    let command = all.next().unwrap_or_default();
    let args = Args::read(all)?;
    let plain: Vec<&str> = args.plain.iter().map(|x| &x[..]).collect();
    let time = |s: &str| {
        let s: f64 = s.parse().map_err(|_| "not a number of seconds")?;
        Fallible::Ok(Duration::from_secs_f64(s.clamp(0.0, LIMIT.as_secs_f64())))
    };
    match (&command[..], &plain[..]) {
        ("run", _) => run(&args, false),
        ("load", _) => run(&args, true),
        ("report", [file]) => each_session(&args, file, |s| {
            println!("{}", s.write());
            Ok(())
        }),
        ("first", [file]) => {
            print!("{}", first::report(&read_lines(Path::new(file))?, args.roles())?);
            Ok(())
        }
        ("judge", [overall, live]) => judge_files(&args, overall, live),
        ("changes", [file, a, b]) => each_session(&args, file, |s| {
            print!("{}", s.changes(a, b, args.has("show"))?);
            Ok(())
        }),
        ("clock", [file]) => each_session(&args, file, |s| {
            print!("{}", s.clock());
            Ok(())
        }),
        ("check", [_, ..]) => again(&args, &args.plain, true),
        ("score", [_, ..]) => again(&args, &args.plain, false),
        ("round", [file]) => round(&args, file, false),
        ("final", [file]) => round(&args, file, true),
        ("log", []) => {
            print!("{}", rounds::describe(&args.log().read()?));
            Ok(())
        }
        // what this program starts itself
        ("worker", []) => {
            worker::serve(&mut std::io::stdin().lock(), &mut std::io::stdout().lock())
        }
        ("burn", [seconds]) => {
            burn_processor(time(seconds)?);
            Ok(())
        }
        ("burn-card", [model, seconds]) => burn_card(Path::new(model), time(seconds)?),
        _ => Err(USAGE.into()),
    }
}

fn main() {
    if let Err(error) = work() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contestants(args: &str) -> Vec<(String, String)> {
        let args = Args::read(args.split_whitespace().map(String::from)).unwrap();
        let all = args.contestants().unwrap().into_iter();
        all.map(|c| (c.name, format!("{} {}", c.config.engine, c.config.options))).collect()
    }

    #[test]
    fn presets_compare_like_with_like() {
        let plain = contestants("x");
        assert_eq!(plain.len(), 3);
        assert!(plain.iter().all(|c| c.1.ends_with(" -")));
        // faster-whisper with a list is the same engine for both kinds of list
        let all = contestants("x --names none --names equal --names full");
        assert_eq!(all.len(), 8);
        let with = |options: &str| all.iter().filter(|c| c.1.ends_with(options)).count();
        assert_eq!((with(" names=1"), with(" names=1,said=1")), (3, 2));
        assert_eq!(all.iter().filter(|c| c.1.starts_with("fw ")).count(), 2);
    }
}
