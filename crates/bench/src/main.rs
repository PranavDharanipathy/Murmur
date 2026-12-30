//! The command line. Run it from the root of the repository.

use bench::engines::Config;
use bench::first::{self, Roles};
use bench::load::{KINDS, LIMIT, Load, burn_card, burn_processor, wait_for_quiet};
use bench::report::{Session, split};
use bench::session::{self, Contestant, Pause, Plan, Pool, Results};
use bench::sets::{Lists, Set, build_set};
use bench::util::{Fallible, now, read_lines};
use bench::watch::Watch;
use bench::worker;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const USAGE: &str = "usage, from the root of the repository:
  bench run SET...         times faster-whisper and Murmur phrase by phrase
  bench load SET...        the same with the processor, the card and both busy
  bench set FOLDER WAV=TXT makes a benchmark set from 16 kHz mono WAV files and transcripts
  bench report FILE        the tables of a result file
  bench csv FILE           its times, one line for each phrase and run, without any words
  bench first FILE         the first-text table from the lines of `live replay`
  bench changes FILE A B   what engine B fixed and broke in the texts of A; --show prints them
  bench clock FILE         do slow phrases begin on a sleepy card?

options:
  --names none|equal|full  which lists to try, can be repeated. none: no list. equal: the same
                           names for all. full: Murmur gets pronunciations too. Default: none
  --engine NAME=CONFIG     times these instead, can be repeated. CONFIG is
                           'clips fw|murmur-rust MODEL DEVICE PRECISION BEAM OPTIONS',
                           OPTIONS '-' or names=1,said=1,extra=150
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
  --ours NAME --base NAME  the two engines in the lines of live runs, for first";

struct Args {
    plain: Vec<String>,
    options: Vec<(String, String)>,
}

impl Args {
    fn read(args: impl Iterator<Item = String>) -> Fallible<Args> {
        const SWITCHES: [&str; 2] = ["no-card", "show"];
        const OPTIONS: [&str; 14] = [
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
            "ours",
            "base",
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

    fn roles(&self) -> Roles {
        let name = |x| self.get(x).map(String::from);
        Roles { ours: name("ours"), base: name("base") }
    }

    fn contestants(&self) -> Fallible<Vec<Contestant>> {
        let mut out: Vec<Contestant> =
            self.all("engine").into_iter().map(Contestant::parse).collect::<Fallible<_>>()?;
        let mut lists = self.all("names");
        if lists.is_empty() && out.is_empty() {
            lists.push("none");
        }
        const ENGINES: [(&str, &str); 2] = [
            ("faster-whisper", "clips fw ../models/fw-turbo cuda float16 1"),
            ("murmur", "clips murmur-rust ../models/nano cuda bfloat16 1"),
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
    let mut pool = Pool::default();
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
        ("set", [folder, pairs @ ..]) => {
            let items: Vec<(PathBuf, PathBuf)> = pairs
                .iter()
                .map(|pair| {
                    let (wav, txt) = pair.split_once('=').ok_or("write FILE.wav=TEXT.txt")?;
                    if wav.is_empty() || txt.is_empty() {
                        return Err("write FILE.wav=TEXT.txt".into());
                    }
                    Ok((PathBuf::from(wav), PathBuf::from(txt)))
                })
                .collect::<Fallible<_>>()?;
            let set = build_set(Path::new(folder), &items)?;
            println!(
                "wrote {} recording(s) ({} phrase(s)) to {folder}",
                set.recordings.len(),
                set.phrases().len()
            );
            Ok(())
        }
        ("report", [file]) => each_session(&args, file, |s| {
            println!("{}", s.write());
            Ok(())
        }),
        ("csv", [file]) => {
            // One table for the whole file, so the columns must stay the same
            let mut head = None;
            each_session(&args, file, |s| {
                let own = s.csv_head();
                match &head {
                    None => println!("{own}"),
                    Some(first) if *first != own => {
                        let set = &s.set.name;
                        return Err(format!("the engines change at the set {set}: {own}"));
                    }
                    _ => {}
                }
                head = Some(own);
                print!("{}", s.csv());
                Ok(())
            })
        }
        ("first", [file]) => {
            print!("{}", first::report(&read_lines(Path::new(file))?, args.roles())?);
            Ok(())
        }
        ("changes", [file, a, b]) => each_session(&args, file, |s| {
            print!("{}", s.changes(a, b, args.has("show"))?);
            Ok(())
        }),
        ("clock", [file]) => each_session(&args, file, |s| {
            print!("{}", s.clock());
            Ok(())
        }),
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
        assert_eq!(plain.len(), 2);
        assert!(plain.iter().all(|c| c.1.ends_with(" -")));
        // faster-whisper with a list is the same engine for both kinds of list
        let all = contestants("x --names none --names equal --names full");
        assert_eq!(all.len(), 5);
        let with = |options: &str| all.iter().filter(|c| c.1.ends_with(options)).count();
        assert_eq!((with(" names=1"), with(" names=1,said=1")), (2, 1));
        assert_eq!(all.iter().filter(|c| c.1.starts_with("fw ")).count(), 2);
    }
}
