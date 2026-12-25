//! `privacy`: see USAGE. Shows the kind, the count and the place of a finding, never its text.
//! Anything unexpected ends with an error, and git then does not push.
use std::io::Read;
use std::path::Path;
use std::process::{ExitCode, exit};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use privacy::cache::{Cache, key, version};
use privacy::git::Git;
use privacy::install;
use privacy::rules::Rules;
use privacy::scan::{Findings, Scanner};
use privacy::settings::Settings;
use privacy::who::{Who, who};

const USAGE: &str = "usage: privacy COMMAND [--threads N] [--timeout SECONDS] [--no-cache]
  scan [RANGE]       look at a range of commits (default: all of ours) and print every finding
  staged [MESSAGE]   look at what `git commit` would take, and at the message in a file
  tree PATH ...      look at files as they are now
  settings           write the personal settings from the old hook (--replace: again;
                     --public COMMIT: the last one that is not ours, else that of main)
  install            put this program and its pre-push hook in place (--commit: also commit-msg)
  verify             show that the installed hook works
  uninstall          put the old hook back
  pre-push NAME URL  what one hook runs; returns 42 and not 0 if all is clean
  commit-msg FILE    what the other runs, the same way: `staged` with the message
  version            the hash of this program's source";

struct Options {
    words: Vec<String>,
    threads: usize,
    timeout: u64,
    no_cache: bool,
    replace: bool,
    commit: bool,
    public: Option<String>,
}

fn options() -> Result<Options, String> {
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    let mut options = Options {
        words: Vec::new(),
        threads: cores.min(4),
        timeout: 120,
        no_cache: false,
        replace: false,
        commit: false,
        public: None,
    };
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.into_string().map_err(|_| "an argument is no text")?;
        let mut number = || {
            let n = args.next().and_then(|n| n.to_str()?.parse::<u64>().ok()).filter(|n| *n > 0);
            n.ok_or(format!("{arg} needs a number"))
        };
        match arg.as_str() {
            "--threads" => options.threads = number()? as usize,
            "--timeout" => options.timeout = number()?,
            "--no-cache" => options.no_cache = true,
            "--replace" => options.replace = true,
            "--commit" => options.commit = true,
            "--public" => {
                let commit = args.next().and_then(|c| c.into_string().ok());
                options.public = Some(commit.ok_or("--public needs a commit")?);
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}\n{USAGE}")),
            _ => options.words.push(arg),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let command = env::args_os().nth(1).unwrap_or_default();
    let pushing = command == "pre-push";
    let hook = pushing || command == "commit-msg";
    let blocked = if pushing { "Push blocked, " } else { "" };
    let result = options().and_then(|options| {
        let limit = Duration::from_secs(options.timeout);
        thread::spawn(move || {
            thread::sleep(limit);
            println!("{blocked}privacy: this took too long");
            exit(1);
        });
        run(&options)
    });
    match result {
        Ok(true) if hook => ExitCode::from(install::CLEAN),
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            println!("{blocked}privacy: {e}");
            ExitCode::FAILURE
        }
    }
}

/// True if all went well and nothing was found
fn run(options: &Options) -> Result<bool, String> {
    let start = Instant::now();
    let words: Vec<&str> = options.words.iter().map(|w| &w[..]).collect();
    let here = Path::new(".");
    let done = |text: String| {
        println!("{text}");
        Ok(true)
    };
    match words[..] {
        ["version"] => return done(version()),
        ["settings"] => {
            let public = options.public.as_deref();
            return install::write_settings(&Git::open(here)?, options.replace, public)
                .and_then(done);
        }
        ["uninstall"] => return install::uninstall(&Git::open(here)?).and_then(done),
        ["install" | "verify" | "staged" | "scan"] => {}
        ["staged" | "scan", _] | ["tree", _, ..] | ["commit-msg", _] | ["pre-push", _, _] => {}
        _ => return Err(USAGE.into()),
    }
    let git = Git::open(here)?;
    let (settings, text) = Settings::load(&install::folder(&git).join("settings"))?;
    let who = who()?;
    match words[..] {
        ["install"] => return install::install(&git, options.commit).and_then(done),
        ["verify"] => return install::verify(&git, &settings, &who).and_then(done),
        _ => {}
    }
    let cache = match options.no_cache {
        true => Cache::none(),
        false => open_cache(&git, &text, &who)?,
    };
    let rules = Rules::new(&settings, &who.users, &who.computers);
    let public = settings.public.clone();
    let mut scanner = Scanner { git, rules, cache, public, threads: options.threads };
    let found = match words[..] {
        ["pre-push", _, _] => {
            let mut input = String::new();
            let read = io::stdin().read_to_string(&mut input);
            read.map_err(|e| format!("the refs can't be read: {e}"))?;
            scanner.push(&input)?
        }
        ["scan"] => scanner.range(&format!("{}..HEAD", settings.public))?,
        ["scan", range] => scanner.range(range)?,
        ["staged"] => scanner.staged(None)?,
        ["staged" | "commit-msg", message] => scanner.staged(Some(Path::new(message)))?,
        _ => scanner.tree(here, &options.words[1..])?,
    };
    scanner.cache.save();
    Ok(report(&found, &settings, words[0], start))
}

/// The key holds all that decides what is found in an object.
fn open_cache(git: &Git, settings: &str, who: &Who) -> Result<Cache, String> {
    let version = version();
    let (users, computers) = (who.users.join("\n"), who.computers.join("\n"));
    let mut parts = vec![version, settings.to_string(), users, computers];
    // both change what git takes for the parents of a commit
    for name in ["shallow", "info/grafts"] {
        parts.push(match fs::read_to_string(git.common.join(name)) {
            Ok(text) => format!("there: {text}"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => "none".into(),
            Err(e) => return Err(format!("{name} can't be read: {e}")),
        });
    }
    let parts: Vec<&str> = parts.iter().map(|p| &p[..]).collect();
    Ok(Cache::open(install::folder(git).join("cache"), key(&parts)))
}

fn report(found: &Findings, settings: &Settings, command: &str, start: Instant) -> bool {
    let forbidden = found.forbidden(&settings.accepts);
    let clean = forbidden.hits.is_empty();
    if command == "scan" {
        // the same lines as the old scan
        println!("blobs/files checked: {}", found.files);
        found.lines().iter().for_each(|line| println!("{line}"));
        if found.hits.is_empty() {
            println!("  CLEAN");
        }
    } else if !clean {
        let what = if command == "pre-push" { "Push blocked, personal" } else { "Personal" };
        println!("{what} info or keys found:");
        forbidden.lines().iter().for_each(|line| println!("{line}"));
    }
    println!(
        "privacy: {} commits ({} known as clean), {} files, {} findings, {} of them agreed, {:.2} s",
        found.commits,
        found.known,
        found.files,
        found.hits.len(),
        found.hits.len() - forbidden.hits.len(),
        start.elapsed().as_secs_f64()
    );
    clean
}
