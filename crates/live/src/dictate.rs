//! Dictation in a console, for the programs that offer it, and the options that it shares with the
//! measurement.

use crate::awake::AwakeRules;
use crate::hear::Detector;
use crate::keys::Keys;
use crate::mic;
use crate::path::{Event, Rules};
use crate::real::Murmur;
use crate::run::{Clock, Message, Open, Runner};
use crate::screen::Screen;
use crate::system::{self, FineTimers};
use crate::texts::{read_names, read_text};
use crate::work::Engine;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};

/// How the options of `dictate` are explained, without a heading.
pub const OPTIONS: &str = "\
\x20 --names FILE       names to expect, one per line, with the pronunciation if needed:
                     Caoimhe = kweeva
  --keep-common      replaces a common name, such as Miller, with an expected one only if the
                     sound is clear. This gives fewer false names if your list has names that
                     sound like common ones, but misses a few correct ones
  --awake SECONDS    longest time the graphics card is left without work while listening (0.1);
                     0: lets it sleep
  --rest SECONDS     lets the card sleep after this long without any sound (never; 120 when
                     dictating on battery)
  --deadline MS      shows an unfinished text after this time
  --first-after N    quiet blocks of 32 ms before the first text (1)
  --pad N            adds N more quiet blocks to the sound used for the first text (0)
  --captions 0       shows no text while you talk, only when you pause, to save power
                     (1, but 0 on battery)
  --instant N        shows a draft at once if at most N blocks of sound follow it (2), and then
                     checks it; 0: never
  --normal           does not raise Murmur's priority when the computer is busy";

/// Why dictation ended, other than by the person's wish.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// Wrong options, or not a console.
    Use(String),
    Engine(String),
    /// It never gave any sound.
    Microphone(String),
}

/// The command line.
#[derive(Default)]
pub struct Args {
    pub plain: Vec<String>,
    named: Vec<(String, String)>,
    pub child: Vec<String>,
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
    pub fn read(mut from: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut out = Args::default();
        while let Some(arg) = from.next() {
            if arg == "--child" {
                out.child = from.collect();
                break;
            }
            if FLAGS.contains(&&*arg) {
                out.named.push((arg, String::new()));
                continue;
            }
            let (name, given) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (&*arg, None),
            };
            if BOTH.contains(&name) || REPLAY.contains(&name) {
                let value = given.or_else(|| from.next()).filter(|v| !v.is_empty());
                let value = value.ok_or(format!("{name} needs a value"))?;
                out.named.push((name.into(), value));
            } else if arg.starts_with("--") {
                return Err(format!("unknown option {arg}"));
            } else {
                out.plain.push(arg);
            }
        }
        Ok(out)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.named.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn number(&self, name: &str) -> Result<Option<f64>, String> {
        let read = |v: &str| v.parse().ok().filter(|x: &f64| x.is_finite() && *x >= 0.0);
        self.get(name).map(|v| read(v).ok_or(format!("{name}: {v} is not a number"))).transpose()
    }

    pub fn count(&self, name: &str, usual: usize) -> Result<usize, String> {
        let read = |v: &str| v.parse().map_err(|_| format!("{name}: {v} is not a whole number"));
        self.get(name).map_or(Ok(usual), read)
    }

    pub fn rules(&self, mut rules: Rules) -> Result<Rules, String> {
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

    /// The expected names, each with how it is said.
    pub fn names(&self) -> Result<Vec<(String, Vec<String>)>, String> {
        let Some(file) = self.get("--names") else { return Ok(vec![]) };
        let text = read_text(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
        let (names, mut said) = read_names(&text);
        let mut ways = |name: String| {
            let at = said.iter().position(|(n, _)| *n == name);
            let ways = at.map(|i| said.swap_remove(i).1).unwrap_or_default();
            (name, ways)
        };
        Ok(names.into_iter().map(&mut ways).collect())
    }

    /// Whether common names that were heard stay.
    pub fn keep_common(&self) -> Result<bool, String> {
        let keep = self.get("--keep-common").is_some();
        if keep && self.get("--names").is_none() {
            return Err("--keep-common needs --names".into());
        }
        Ok(keep)
    }

    pub fn murmur(&self, model: PathBuf) -> Result<Open, String> {
        let (names, keep_common) = (self.names()?, self.keep_common()?);
        Ok(Box::new(move || {
            Ok(Box::new(Murmur::open(&model, &names, keep_common)?) as Box<dyn Engine>)
        }))
    }
}

/// Whether these options suit dictation, and whether this is a console. Before anything is loaded.
pub fn check(args: &Args) -> Result<(), Trouble> {
    let wrong = |text: &str| Err(Trouble::Use(text.into()));
    if REPLAY.iter().chain(&["--texts", "--no-card"]).any(|o| args.get(o).is_some())
        || !args.child.is_empty()
    {
        return wrong("dictate does not have this option");
    }
    args.rules(Rules::murmur()).map_err(Trouble::Use)?;
    args.keep_common().map_err(Trouble::Use)?;
    if !std::io::stdin().is_terminal() {
        // keeps out a file or a pipe. A program that opens a real console could still press Enter
        return wrong("dictate only works in a console");
    }
    if !system::prepare_console() {
        return wrong("this console is too old to rewrite text; use Windows Terminal");
    }
    Ok(())
}

/// println! would end the program if the console is gone, in the middle of its work.
fn say(text: &str) {
    let mut to = system::Output;
    let _ = to.write_all(text.as_bytes()).and_then(|()| to.flush());
}

/// From the start to `q`. Call `check` before. The microphone is off until the person presses Enter.
pub fn dictate(args: &Args, open: Open) -> Result<(), Trouble> {
    if args.get("--normal").is_none() {
        system::above_normal();
    }
    say("Loading the model. The microphone is off.\n");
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
    let mut detector = Detector::open().map_err(Trouble::Engine)?;
    let runner = Runner::open(open, clock).map_err(Trouble::Engine)?;
    let mut microphone = Microphone::default();
    loop {
        keys.ask();
        say("The microphone is off. Press Enter to start it, or q and Enter to quit.\n");
        match lines.recv() {
            Ok(line) if line.trim().is_empty() => {}
            Ok(line) if line.trim() != "q" => continue,
            _ => return microphone.end(),
        }
        let mut rules = Rules::murmur();
        if system::on_battery() {
            rules.awake = rules.awake.map(|a| AwakeRules { rest: 120.0, ..a });
            rules.captions = false;
        }
        let rules = args.rules(rules).map_err(Trouble::Use)?;
        hear(&runner, rules, &mut detector, &keys.stop, &mut microphone)?;
    }
}

/// Whether it ever worked, and why it did not.
#[derive(Default)]
struct Microphone {
    worked: OnceLock<()>,
    failed: OnceLock<String>,
}

impl Microphone {
    fn end(self) -> Result<(), Trouble> {
        match (self.worked.get(), self.failed.into_inner()) {
            (None, Some(why)) => Err(Trouble::Microphone(why)),
            _ => Ok(()),
        }
    }
}

/// From Enter to Enter.
fn hear(
    runner: &Runner,
    rules: Rules,
    detector: &mut Detector,
    stop: &AtomicBool,
    microphone: &mut Microphone,
) -> Result<(), Trouble> {
    let _timers = FineTimers::begin();
    detector.reset();
    let mut screen = Screen::default();
    let (sender, clock) = (&runner.sender, runner.clock);
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            let tell = |m| drop(sender.send(m));
            let started = || {
                let _ = microphone.worked.set(());
                say("Listening. The sound is not saved. Press Enter to stop.\n\n");
            };
            let send = |block, at| tell(Message::Sound(block, at));
            let lost = || {
                tell(Message::Trouble("the computer is too busy: some audio may be missing".into()))
            };
            if let Err(e) = mic::listen(stop, clock, started, send, lost) {
                tell(Message::Trouble(format!("{e}. The microphone is off.")));
                let _ = microphone.failed.set(e);
            }
            tell(Message::Stop);
        });
        let ended = runner.listen(rules, detector, |event| {
            let width = system::console_width();
            say(&match event {
                Event::Text(text) => screen.text(&text, width),
                Event::Trouble(text) => screen.note(&text, width),
            });
        });
        stop.store(true, Relaxed); // also when the engine broke
        ended
    });
    say("\n");
    result.map(|_| ()).map_err(Trouble::Engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(all: &str) -> Args {
        Args::read(all.split_whitespace().map(String::from)).unwrap()
    }

    #[test]
    fn a_microphone_that_never_worked_is_told() {
        let of = |worked: bool, failed: bool| {
            let m = Microphone::default();
            if worked {
                m.worked.set(()).unwrap();
            }
            if failed {
                m.failed.set("no microphone".into()).unwrap();
            }
            m.end()
        };
        assert_eq!(of(false, true), Err(Trouble::Microphone("no microphone".into())));
        // it was unplugged later, or never asked for
        assert_eq!([of(true, true), of(true, false), of(false, false)], [Ok(()), Ok(()), Ok(())]);
    }

    #[test]
    fn only_options_for_dictation() {
        for wrong in ["--texts", "--out x", "--pad x", "--keep-common", "--child x"] {
            assert!(matches!(check(&args(wrong)), Err(Trouble::Use(_))), "{wrong}");
        }
        for wrong in ["--names", "--names=", "--normal=1"] {
            assert!(Args::read([wrong.into()].into_iter()).is_err(), "{wrong}");
        }
        for right in ["--names a=b.txt --pad 1", "--names=a=b.txt --pad=1"] {
            let args = args(right);
            assert_eq!((args.get("--names"), args.count("--pad", 0)), (Some("a=b.txt"), Ok(1)));
        }
        assert!(Args::read(["--what".into()].into_iter()).is_err());
    }
}
