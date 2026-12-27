//! Live dictation in a console, and the measurement of it with recorded speech.

use live::child::{Child, Echo, serve};
use live::dictate::{self, Args, OPTIONS, Trouble};
use live::hear::Detector;
use live::path::{Event, Rules, Show, Shown};
use live::replay::{self, Labels, Plan, Set};
use live::run::{Clock, Open, Runner};
use live::system::{self, Card, FineTimers, Monitor};
use live::work::Engine;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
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
";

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
    let [folder] = &args.plain[..] else { return Err(help()) };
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
    let [model] = &args.plain[..] else { return Err(help()) };
    let done = dictate::check(args).and_then(|()| {
        let open = args.murmur(model.into()).map_err(Trouble::Use)?;
        dictate::dictate(args, open)
    });
    done.map_err(|e| match e {
        Trouble::Use(e) | Trouble::Engine(e) | Trouble::Microphone(e) => e,
    })
}

fn help() -> String {
    format!("{HELP}{OPTIONS}")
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
        _ => Err(help()),
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
