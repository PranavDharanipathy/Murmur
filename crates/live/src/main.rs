//! Live dictation in a console, and the measurement of it with recorded speech.

use live::awake::AwakeRules;
use live::child::{Child, Echo, serve};
use live::hear::Detector;
use live::keys::Keys;
use live::path::{Event, Rules, Show, Shown};
use live::real::Murmur;
use live::replay::{self, Labels, Plan, Set};
use live::run::{Clock, Message, Open, Runner};
use live::screen::Screen;
use live::system::{self, Card, FineTimers, Monitor};
use live::texts::read_names;
use live::work::Engine;
use live::{mic, path};
use std::collections::HashSet;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HELP: &str = "\
usage: live dictate MODEL_FOLDER [options]
       live replay SET_FOLDER --model MODEL_FOLDER [options]
       live replay SET_FOLDER --name NAME --rule RULE [options] --child PROGRAM [ARGUMENTS]

dictate: speak, and see the text a moment after you stop. The microphone is off until you press
Enter, and off again after the next Enter. Sound stays in memory until its phrase is written.
Nothing is saved or sent.

replay: plays recorded speech at normal speed, without the microphone, and measures each phrase.
  --name NAME        the engine's name in the results (murmur)
  --rule RULE        when texts are shown: early (default), python (the old Python Murmur's
                     rule) or pause (for engines that need the whole pause)
  --child PROGRAM    measures an engine in another program; everything after it belongs to it
  --count N          only the first N recordings
  --runs N           plays the set N times (1)
  --run N            the number of the first run (1)
  --silence SECONDS  silence before each recording (0)
  --out FILE         adds one line of JSON for each phrase to this file (standard output)
  --texts            also writes the first and the final text
  --no-card          does not read the graphics card's state

both:
  --names FILE       expected names, one per line, with how they are said: Caoimhe = kweeva
  --keep-common      a common name that was heard, such as Miller, only gives way to an expected
                     one if the sound is clear. Fewer false names if expected ones sound like
                     common ones, but a few right ones less. Off without this
  --awake SECONDS    longest time without work for the graphics card while listening (0.1);
                     0: lets it sleep
  --rest SECONDS     lets the card sleep after this long without any sound (never; 120 when
                     dictating on battery)
  --deadline MS      shows an unfinished text after this time
  --first-after N    quiet blocks of 32 ms before the first text (1)
  --pad N            lets the first text hear N more blocks like the last quiet one (0)
  --captions 0       writes and shows the text only now and then while you talk, to save power
                     (1, but 0 on battery)
  --instant N        shows a draft at once if at most N blocks of sound follow it (2), and then
                     checks it; 0: never
  --normal           does not raise this program, and an engine in another one, above others
                     when the computer is busy";

#[derive(Default)]
struct Args {
    plain: Vec<String>,
    named: Vec<(String, String)>,
    child: Vec<String>,
}

const FLAGS: [&str; 4] = ["--texts", "--no-card", "--normal", "--keep-common"];
const BOTH: [&str; 8] = [
    "--names",
    "--awake",
    "--rest",
    "--deadline",
    "--first-after",
    "--pad",
    "--instant",
    "--captions",
];
const REPLAY: [&str; 8] =
    ["--model", "--name", "--rule", "--count", "--runs", "--run", "--silence", "--out"];

impl Args {
    fn read(mut from: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut out = Args::default();
        while let Some(arg) = from.next() {
            if arg == "--child" {
                out.child = from.by_ref().collect();
            } else if FLAGS.contains(&&*arg) {
                out.named.push((arg, String::new()));
            } else if BOTH.contains(&&*arg) || REPLAY.contains(&&*arg) {
                let value = from.next().ok_or(format!("{arg} needs a value"))?;
                out.named.push((arg, value));
            } else if arg.starts_with("--") {
                return Err(format!("unknown option {arg}"));
            } else {
                out.plain.push(arg);
            }
        }
        Ok(out)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.named.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn number(&self, name: &str) -> Result<Option<f64>, String> {
        let read = |v: &str| v.parse().ok().filter(|x: &f64| x.is_finite() && *x >= 0.0);
        self.get(name).map(|v| read(v).ok_or(format!("{name}: {v} is no number"))).transpose()
    }

    fn count(&self, name: &str, usual: usize) -> Result<usize, String> {
        let read = |v: &str| v.parse().map_err(|_| format!("{name}: {v} is no whole number"));
        self.get(name).map_or(Ok(usual), read)
    }

    fn rules(&self, mut rules: Rules) -> Result<Rules, String> {
        if let Some(ms) = self.number("--deadline")? {
            rules.deadline = ms / 1e3;
        }
        rules.first = self.count("--first-after", rules.first)?.clamp(1, rules.pause);
        rules.pad = self.count("--pad", rules.pad)?.min(rules.keep);
        rules.instant = self.count("--instant", rules.instant)?;
        rules.captions = self.count("--captions", rules.captions as usize)? > 0;
        if let Some(every) = self.number("--awake")? {
            let usual = rules.awake.unwrap_or_default();
            rules.awake = (every > 0.0).then_some(AwakeRules { every, ..usual });
        }
        if let (Some(rest), Some(awake)) = (self.number("--rest")?, &mut rules.awake) {
            awake.rest = rest;
        }
        Ok(rules)
    }

    fn names(&self) -> Result<Vec<(String, Vec<String>)>, String> {
        let Some(file) = self.get("--names") else { return Ok(vec![]) };
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let (names, mut said) = read_names(&text);
        let mut ways = |name: String| {
            let at = said.iter().position(|(n, _)| *n == name);
            let ways = at.map(|i| said.swap_remove(i).1).unwrap_or_default();
            (name, ways)
        };
        Ok(names.into_iter().map(&mut ways).collect())
    }

    fn murmur(&self, model: PathBuf) -> Result<Open, String> {
        let (names, keep_common) = (self.names()?, self.get("--keep-common").is_some());
        if keep_common && names.is_empty() {
            return Err("--keep-common needs --names".into());
        }
        Ok(Box::new(move || {
            Ok(Box::new(Murmur::open(&model, &names, keep_common)?) as Box<dyn Engine>)
        }))
    }
}

/// Reads the card's state every 0.1 s until dropped.
struct Watch {
    stop: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<(f64, Card)>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watch {
    fn start(clock: Clock) -> Watch {
        let (stop, log) = (Arc::new(AtomicBool::new(false)), Arc::default());
        let (until, to): (_, Arc<Mutex<Vec<_>>>) = (stop.clone(), Arc::clone(&log));
        let thread = std::thread::spawn(move || {
            let Some(monitor) = Monitor::open() else { return };
            while !until.load(Relaxed) {
                if let (Some(card), Ok(mut to)) = (monitor.read(), to.lock()) {
                    to.push((clock.now(), card));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Watch { stop, log, thread: Some(thread) }
    }

    fn end(mut self) -> Vec<(f64, Card)> {
        self.stop.store(true, Relaxed);
        let _ = self.thread.take().map(|t| t.join());
        self.log.lock().map(|mut log| std::mem::take(&mut *log)).unwrap_or_default()
    }
}

fn replay(args: &Args) -> Result<(), String> {
    let [folder] = &args.plain[..] else { return Err(HELP.into()) };
    let (name, rules) = match args.get("--rule").unwrap_or("early") {
        "early" => ("murmur", Rules::murmur()),
        "python" => ("murmur-python", Rules::python()),
        "pause" => ("other", Rules::pause()),
        other => return Err(format!("unknown rule {other}")),
    };
    let rules = args.rules(rules)?;
    let name = args.get("--name").unwrap_or(name);
    let mut set = Set::read(Path::new(folder), args.count("--count", usize::MAX)?)?;
    let plan = Plan::new(&set, args.number("--silence")?.unwrap_or(0.0));
    let raise = args.get("--normal").is_none();
    let open: Open = match (args.get("--model"), args.child.is_empty()) {
        (Some(model), true) => args.murmur(model.into())?,
        (None, false) => {
            let command = args.child.clone();
            Box::new(move || Ok(Box::new(Child::open(&command, raise)?) as Box<dyn Engine>))
        }
        _ => return Err("replay needs either --model or --child".into()),
    };
    if raise && !system::above_normal() {
        eprintln!("this program could not be raised above others");
    }
    let _timers = FineTimers::begin();
    let clock = Clock::start();
    let mut detector = Detector::open()?;
    replay::find_phrases(&mut set, &plan, &mut detector, rules.pause);
    let runner = Runner::open(open, clock)?;
    let first_run = args.count("--run", 1)?;
    for run in first_run..first_run + args.count("--runs", 1)? {
        detector.reset();
        let watch = args.get("--no-card").is_none().then(|| Watch::start(clock));
        let (mut shown, mut troubles) = (vec![], 0);
        let began = clock.now() + 0.5;
        let stop = AtomicBool::new(false);
        let counts = std::thread::scope(|scope| {
            scope.spawn(|| replay::play(&set, &plan, clock, began, &runner.sender, &stop));
            let ended = runner.listen(rules.clone(), &mut detector, |event| match event {
                Event::Text(text) => shown.push(text),
                Event::Trouble(text) => {
                    troubles += 1;
                    eprintln!("trouble: {text}");
                }
            });
            stop.store(true, Relaxed); // also when the engine broke
            ended
        })?;
        let lasted = clock.now() - began;
        let cards = watch.map(Watch::end).unwrap_or_default();
        let rows = replay::rows(&set, &plan, &shown, began);
        let labels = Labels { engine: name, run, texts: args.get("--texts").is_some() };
        let lines = rows.iter().map(|r| format!("{}\n", replay::line(&set, r, &labels, &cards)));
        write(args.get("--out"), &lines.collect::<String>())?;
        report(&set, &plan, &rows, &shown, &cards);
        eprintln!(
            "{} drafts, {} times tiny work, {:.1} % of the time at work, {} troubles",
            counts.drafts,
            counts.pokes,
            100.0 * counts.work_s / lasted,
            troubles
        );
    }
    Ok(())
}

fn write(to: Option<&str>, lines: &str) -> Result<(), String> {
    let Some(file) = to else {
        print!("{lines}");
        return Ok(());
    };
    let open = std::fs::OpenOptions::new().append(true).create(true).open(file);
    open.and_then(|mut f| f.write_all(lines.as_bytes())).map_err(|e| format!("{file}: {e}"))
}

fn report(set: &Set, plan: &Plan, rows: &[replay::Row], shown: &[Shown], cards: &[(f64, Card)]) {
    let say = |name: &str, ms: Option<[f64; 3]>| {
        if let Some([half, slow, most]) = ms {
            eprintln!("{name}: {half} ms typical, {slow} slowest 5 %, {most} slowest");
        }
    };
    say("first text", replay::spread(rows.iter().filter_map(|r| r.first_ms)));
    say("final text", replay::spread(rows.iter().filter_map(|r| r.final_ms)));
    let [first, last] = replay::errors(set, plan, shown, 0..set.recordings.len());
    let words = last.hits + last.substitutions + last.deletions;
    eprintln!(
        "word errors: first {:.2} %, final {:.2} % of {words} words",
        replay::rate(&first),
        replay::rate(&last)
    );
    let count = |kind| shown.iter().filter(|s| s.kind == kind).count();
    let used: HashSet<u64> = rows.iter().filter_map(|r| Some(r.first.as_ref()?.phrase)).collect();
    let others = shown.iter().filter(|s| s.kind == Show::Final && !used.contains(&s.phrase));
    eprintln!(
        "{} phrases, {} without text, {} texts elsewhere, {} late, {} put right early",
        rows.len(),
        rows.iter().filter(|r| r.first.is_none()).count(),
        others.count(),
        count(Show::Late),
        count(Show::Fixed)
    );
    if !cards.is_empty() {
        let watts = cards.iter().map(|c| c.1.watts).sum::<f64>() / cards.len() as f64;
        eprintln!("the card used {watts:.1} W on average");
    }
}

fn dictate(args: &Args) -> Result<(), String> {
    let [model] = &args.plain[..] else { return Err(HELP.into()) };
    if !std::io::stdin().is_terminal() {
        // a file or another program must never start the microphone
        return Err("dictate only works in a console".into());
    }
    if REPLAY.iter().chain(&["--texts", "--no-card"]).any(|o| args.get(o).is_some()) {
        return Err("dictate has only the options for both".into());
    }
    if !system::prepare_console() {
        return Err("this console is too old to rewrite text; use Windows Terminal".into());
    }
    if args.get("--normal").is_none() {
        system::above_normal();
    }
    let open = args.murmur(model.into())?;
    println!("Loading the model. The microphone is off.");
    let (keys, (typed, lines)) = (Arc::new(Keys::default()), channel());
    let to = keys.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if to.typed(&line) && typed.send(line).is_err() {
                return;
            }
        }
        to.stop.store(true, Relaxed); // the console was closed
    });
    let clock = Clock::start();
    let mut detector = Detector::open()?;
    let runner = Runner::open(open, clock)?;
    loop {
        keys.ask();
        println!("The microphone is off. Enter starts it; q and Enter ends the program.");
        match lines.recv() {
            Ok(line) if line.trim().is_empty() => {}
            Ok(line) if line.trim() != "q" => continue,
            _ => return Ok(()),
        }
        let mut rules = Rules::murmur();
        if system::on_battery() {
            rules.awake = rules.awake.map(|a| AwakeRules { rest: 120.0, ..a });
            rules.captions = false;
        }
        let rules = args.rules(rules)?;
        hear(&runner, rules, &mut detector, &keys.stop)?;
    }
}

/// From Enter to Enter.
fn hear(
    runner: &Runner,
    rules: path::Rules,
    detector: &mut Detector,
    stop: &AtomicBool,
) -> Result<(), String> {
    let _timers = FineTimers::begin();
    detector.reset();
    let mut screen = Screen::default();
    let (sender, clock) = (&runner.sender, runner.clock);
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            let tell = |m| drop(sender.send(m));
            let started = || println!("Listening. The sound is not saved. Enter stops.\n");
            let send = |block, at| tell(Message::Sound(block, at));
            let lost = || tell(Message::Trouble("too busy: some sound may be missing".into()));
            if let Err(e) = mic::listen(stop, clock, started, send, lost) {
                tell(Message::Trouble(format!("{e}. The microphone is off.")));
            }
            tell(Message::Stop);
        });
        let ended = runner.listen(rules, detector, |event| {
            let width = system::console_width();
            let out = match event {
                Event::Text(text) => screen.text(&text, width),
                Event::Trouble(text) => screen.note(&text, width),
            };
            print!("{out}");
            let _ = std::io::stdout().flush();
        });
        stop.store(true, Relaxed); // also when the engine broke
        ended
    });
    println!();
    result.map(|_| ())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let done = Args::read(args).and_then(|args| match &*mode {
        "dictate" => dictate(&args),
        "replay" => replay(&args),
        // the other side of --child without an engine, for tests
        "echo" => serve(&mut Echo, std::io::stdin().lock(), std::io::stdout().lock())
            .map_err(|e| e.to_string()),
        _ => Err(HELP.into()),
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
