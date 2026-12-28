//! The command line.

use crate::end::{Result, Stop};
use crate::transcribe::Options;
use live::dictate::OPTIONS;
use std::ffi::OsString;
use std::path::PathBuf;

pub enum Command {
    Setup {
        yes: bool,
        json: bool,
    },
    Transcribe(Options),
    /// Its options are read by the dictation itself.
    Dictate(Vec<String>),
    Doctor {
        json: bool,
    },
    Uninstall {
        yes: bool,
        keep_model: bool,
        dry_run: bool,
    },
    /// Something to print.
    Say(String),
    /// Two tools for the people who make Murmur.
    List(PathBuf),
    Compile(Vec<i32>),
}

pub const HELP: &str = "\
Murmur turns speech into text on your own computer.

usage: murmur COMMAND [options]

  setup        downloads the speech model and prepares the graphics card. Run this once
  transcribe   transcribes sound files
  dictate      transcribes what you say into the microphone
  doctor       checks that everything works, and says what to do if it does not
  uninstall    deletes the files that setup downloaded and created

Run murmur COMMAND --help for details, or murmur --version for the version.

Files are kept in %LOCALAPPDATA%\\Murmur. These variables change that:
  MURMUR_HOME    another folder for all of them
  MURMUR_MODEL   a folder with the speech model
  MURMUR_NVRTC   a folder with NVIDIA's compiler (nvrtc64_*.dll)
  MURMUR_CACHE   a folder for the prepared kernels

exit codes: 0 success, 1 unexpected error, 2 wrong arguments, 3 no suitable NVIDIA card or driver,
4 model or compiler missing or damaged, 5 sound file missing or unreadable, 6 network,
7 microphone, 130 stopped with Ctrl-C";

const SETUP: &str = "\
usage: murmur setup [--yes] [--json]

Downloads the speech model (from Murmur's releases on GitHub) and NVIDIA's kernel compiler (from
NVIDIA's package on PyPI), checks both, and prepares the graphics card. It first shows how much it
will download, and asks. If it is interrupted, run it again and it continues where it stopped. If
nothing is missing, it only checks that everything works.

  --yes    does not ask for confirmation. Needed in scripts. It also accepts NVIDIA's terms for the
           compiler, which only an adult may do: https://docs.nvidia.com/cuda/eula/
  --json   prints one JSON object per line
  MURMUR_DOWNLOADS=ADDRESS   downloads all files from ADDRESS/NAME instead, such as from a mirror";

const TRANSCRIBE: &str = "\
usage: murmur transcribe FILE... [--json] [--output FILE] [--names FILE]

Transcribes sound files in English, of any length. It writes one line for each piece of speech
between pauses. WAV files are read directly. mp3, m4a, flac, aac, wma, mp4 and other formats are
read through Windows, if it can play them. `*` and `?` in a file name are wildcards: *.mp3

  --json          prints one JSON object per line: each piece with its start and end in seconds,
                  then the whole file. Plain ASCII, so that every program reads it correctly
  --output FILE   writes to this file instead of the screen. If the work is interrupted, the text
                  written so far is kept in a file next to it, and a line `kept:` says where
  --names FILE    names to expect, one per line, with the pronunciation if needed: Caoimhe = kweeva

The text is UTF-8. Windows PowerShell 5.1 can garble letters such as \u{e9} when you use `>`, `|` or
`$text = murmur ...`, so use --output FILE there.
If the end of a file seems to be missing, a note says so, but not for every kind of file.";

const DICTATE: &str = "\
usage: murmur dictate [options]

Speak, and see the text a moment after you stop. The microphone is off until you press Enter, and
off again when you press Enter a second time. Sound stays in memory until its phrase has been
transcribed. Nothing is saved or sent.
";

const DOCTOR: &str = "\
usage: murmur doctor [--json]

Checks Windows, the graphics card, its driver and free memory, the speech model and the compiler,
and transcribes a short built-in recording. It downloads nothing and never opens the microphone.";

const UNINSTALL: &str = "\
usage: murmur uninstall [--yes] [--keep-model] [--dry-run]

Deletes the files that Murmur created in its own folder, and nothing else.

  --yes          does not ask for confirmation. Needed in scripts
  --keep-model   keeps the speech model, which is the largest part
  --dry-run      only shows what would be deleted";

/// The arguments of one command, sorted.
struct Args {
    command: &'static str,
    plain: Vec<OsString>,
    flags: Vec<&'static str>,
    values: Vec<(&'static str, OsString)>,
}

impl Args {
    fn read(
        command: &'static str,
        from: &[OsString],
        flags: &[&'static str],
        values: &[&'static str],
    ) -> Result<Args> {
        let mut out = Args { command, plain: vec![], flags: vec![], values: vec![] };
        let mut from = from.iter();
        while let Some(arg) = from.next() {
            let text = arg.to_string_lossy();
            if text == "--" {
                out.plain.extend(from.cloned());
                break;
            }
            if !text.starts_with('-') || text == "-" {
                out.plain.push(arg.clone());
                continue;
            }
            let (name, given) = match text.split_once('=') {
                Some((name, value)) => (name, Some(OsString::from(value))),
                None => (&*text, None),
            };
            if let (Some(flag), None) = (flags.iter().find(|f| **f == name), &given) {
                out.flags.push(flag);
            } else if let Some(value) = values.iter().find(|v| **v == name) {
                let given = given.or_else(|| from.next().cloned()).filter(|v| !v.is_empty());
                let given = given
                    .ok_or_else(|| Stop::arguments(format!("{name} needs a value"), command))?;
                out.values.push((value, given));
            } else {
                return Err(Stop::arguments(format!("unknown option {text}"), command));
            }
        }
        Ok(out)
    }

    fn has(&self, flag: &str) -> bool {
        self.flags.contains(&flag)
    }

    fn path(&self, name: &str) -> Option<PathBuf> {
        self.values.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| v.into())
    }

    fn no_more(self) -> Result<Args> {
        match self.plain.first() {
            Some(x) => {
                let what =
                    format!("{} does not take the argument {}", self.command, x.to_string_lossy());
                Err(Stop::arguments(what, self.command))
            }
            None => Ok(self),
        }
    }
}

pub fn read(args: &[OsString]) -> Result<Command> {
    let Some((command, rest)) = args.split_first() else {
        return Err(Stop::arguments("no command was given", ""));
    };
    let command = command.to_string_lossy();
    let help = rest.iter().take_while(|a| *a != "--").any(|a| a == "--help" || a == "-h");
    let say = |text: &str| Ok(Command::Say(text.into()));
    Ok(match &*command {
        "--version" | "-V" | "version" => {
            return say(concat!("murmur ", env!("CARGO_PKG_VERSION")));
        }
        "--help" | "-h" | "help" => match rest.first() {
            Some(of) if command == "help" => return read(&[of.clone(), "--help".into()]),
            _ => return say(HELP),
        },
        "setup" | "download" if help => return say(SETUP),
        "transcribe" if help => return say(TRANSCRIBE),
        "dictate" if help => return say(&format!("{DICTATE}\n{OPTIONS}")),
        "doctor" if help => return say(DOCTOR),
        "uninstall" if help => return say(UNINSTALL),
        "setup" | "download" => {
            let a = Args::read("setup", rest, &["--yes", "--json"], &[])?.no_more()?;
            Command::Setup { yes: a.has("--yes"), json: a.has("--json") }
        }
        "transcribe" => {
            let a = Args::read("transcribe", rest, &["--json"], &["--output", "--names"])?;
            if a.plain.is_empty() {
                return Err(Stop::arguments("transcribe needs a sound file", "transcribe"));
            }
            Command::Transcribe(Options {
                files: a.plain.iter().map(PathBuf::from).collect(),
                json: a.has("--json"),
                output: a.path("--output"),
                names: a.path("--names"),
            })
        }
        "dictate" => {
            Command::Dictate(rest.iter().map(|a| a.to_string_lossy().into_owned()).collect())
        }
        "doctor" => {
            let a = Args::read("doctor", rest, &["--json"], &[])?.no_more()?;
            Command::Doctor { json: a.has("--json") }
        }
        "uninstall" => {
            let flags = ["--yes", "--keep-model", "--dry-run"];
            let a = Args::read("uninstall", rest, &flags, &[])?.no_more()?;
            Command::Uninstall {
                yes: a.has("--yes"),
                keep_model: a.has("--keep-model"),
                dry_run: a.has("--dry-run"),
            }
        }
        "dev-list" if rest.len() == 1 => Command::List(PathBuf::from(&rest[0])),
        "dev-compile" => {
            let number = |a: &OsString| {
                let wrong = || Stop::arguments("dev-compile takes numbers, such as 86", "");
                a.to_str().and_then(|a| a.parse().ok()).ok_or_else(wrong)
            };
            Command::Compile(rest.iter().map(number).collect::<Result<_>>()?)
        }
        other => return Err(Stop::arguments(format!("unknown command {other}"), "")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::end::Code;

    fn of(line: &[&str]) -> Result<Command> {
        read(&line.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn commands_and_options() {
        assert!(matches!(of(&["setup"]), Ok(Command::Setup { yes: false, json: false })));
        assert!(matches!(of(&["download", "--yes"]), Ok(Command::Setup { yes: true, .. })));
        let Ok(Command::Transcribe(o)) =
            of(&["transcribe", "a b.wav", "--json", "--output=x=y", "--names", "n", "--", "--c"])
        else {
            panic!()
        };
        assert_eq!(o.files, [PathBuf::from("a b.wav"), "--c".into()]);
        assert_eq!((o.output, o.names, o.json), (Some("x=y".into()), Some("n".into()), true));
        let uninstall = of(&["uninstall", "--dry-run", "--keep-model"]);
        assert!(matches!(
            uninstall,
            Ok(Command::Uninstall { yes: false, keep_model: true, dry_run: true })
        ));
        assert!(
            matches!(of(&["dictate", "--names", "x"]), Ok(Command::Dictate(a)) if a.len() == 2)
        );
    }

    #[test]
    fn mistakes_are_told_with_the_right_help() {
        for (line, next) in [
            (&["transcribe"][..], "murmur transcribe --help"),
            (&["transcribe", "a", "--output"], "murmur transcribe --help"),
            (&["transcribe", "a", "--loud"], "murmur transcribe --help"),
            (&["transcribe", "a", "--json=1"], "murmur transcribe --help"),
            (&["setup", "now"], "murmur setup --help"),
            (&["doctor", "-x"], "murmur doctor --help"),
            (&["play"], "murmur --help"),
            (&[], "murmur --help"),
            (&["help", "play"], "murmur --help"),
        ] {
            let stop = of(line).err().unwrap();
            assert_eq!((stop.code, &*stop.next), (Code::Arguments, next), "{line:?}");
        }
    }

    #[test]
    fn every_command_has_help() {
        for command in ["setup", "transcribe", "dictate", "doctor", "uninstall"] {
            for line in [[command, "--help"], ["help", command]] {
                let Ok(Command::Say(text)) = of(&line) else { panic!("{line:?}") };
                assert!(text.starts_with(&format!("usage: murmur {command}")));
                assert!(text.lines().all(|l| l.chars().count() <= 100), "{command}");
            }
            assert!(HELP.contains(&format!("\n  {command} ")));
        }
        for line in [&["--help"][..], &["--version"], &["help"]] {
            assert!(matches!(of(line), Ok(Command::Say(_))));
        }
    }
}
