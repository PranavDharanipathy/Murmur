//! Puts the program and its hook into the git folder, and takes them out again.
//!
//! The hook runs a copy of the program, so that no build or other branch can take it away.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use crate::cache;
use crate::git::Git;
use crate::rules::{KINDS, Rules};
use crate::settings::Settings;
use crate::who::Who;

const FOLDER: &str = "privacy";
/// A hook and the command it runs
const PUSH: (&str, &str) = ("pre-push", "pre-push");
const COMMIT: (&str, &str) = ("commit-msg", "staged");

/// Finds the program from the hook's own place, so that nothing else has to start on the way.
/// Without the program the hook fails, and git does not push.
fn hook(command: &str) -> String {
    let program = format!("${{0%/*}}/../{FOLDER}/{}", program_name());
    format!("#!/bin/sh\n# Installed by crates/privacy\nexec \"{program}\" {command} \"$@\"\n")
}

fn program_name() -> String {
    format!("privacy{}", env::consts::EXE_SUFFIX)
}

pub fn folder(git: &Git) -> PathBuf {
    git.common.join(FOLDER)
}

fn hooks(git: &Git) -> PathBuf {
    git.common.join("hooks")
}

/// Where the hook that was there before is kept
fn backup(git: &Git, name: &str) -> PathBuf {
    folder(git).join("before").join(name)
}

fn failed(what: &str, file: &Path) -> impl Fn(std::io::Error) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let text = format!("can't {what} {name}");
    move |e| format!("{text}: {e}")
}

fn read(file: &Path) -> Result<Vec<u8>, String> {
    fs::read(file).map_err(failed("read", file))
}

/// In one step, so that there is never half a file
fn write(file: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(failed("create", folder))?;
    }
    let new = file.with_extension("new");
    fs::write(&new, content).map_err(failed("write", &new))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let runs = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&new, runs).map_err(failed("write", &new))?;
    }
    fs::rename(&new, file).map_err(failed("replace", file))
}

/// Writes the settings file from the old hook, also from its backup, and the old scan.
pub fn write_settings(git: &Git, replace: bool) -> Result<String, String> {
    let file = folder(git).join("settings");
    if file.exists() && !replace {
        return Err("there are settings already; --replace writes them anew".into());
    }
    let text = |file: PathBuf| fs::read_to_string(&file).map_err(failed("read", &file));
    let kept = backup(git, PUSH.0);
    let old_hook = text(if kept.exists() { kept } else { hooks(git).join(PUSH.0) })?;
    let old_scan = text(hooks(git).join("scan_personal.py"))?;
    let settings = Settings::from_old(&old_hook, &old_scan)?;
    write(&file, settings.to_text().as_bytes())?;
    Ok(format!(
        "settings written: {} emails, {} names, {} more computer names, {} folders, {} exceptions",
        settings.emails.len(),
        settings.names.len(),
        settings.computers.len(),
        settings.folders.len(),
        settings.accepts.len()
    ))
}

/// The caller has made sure that the settings can be used.
pub fn install(git: &Git, also_commit: bool) -> Result<String, String> {
    let used = git.text(&["rev-parse", "--path-format=absolute", "--git-path", "hooks"])?;
    let used = fs::canonicalize(used.trim()).ok();
    if used.is_none() || used != fs::canonicalize(hooks(git)).ok() {
        return Err("git looks for hooks in another folder (core.hooksPath)".into());
    }
    let program = folder(git).join(program_name());
    let this = env::current_exe().map_err(|e| format!("can't find this program: {e}"))?;
    if fs::canonicalize(&this).ok() != fs::canonicalize(&program).ok() {
        write(&program, &read(&this)?)?;
    }
    let mut done = Vec::new();
    for (name, command) in [Some(PUSH), also_commit.then_some(COMMIT)].into_iter().flatten() {
        let (file, kept) = (hooks(git).join(name), backup(git, name));
        let text = hook(command);
        if file.exists() {
            let old = read(&file)?;
            if old != text.as_bytes() {
                if kept.exists() {
                    return Err(format!("{name} was changed since the install: uninstall first"));
                }
                write(&kept, &old)?;
            }
        }
        write(&file, text.as_bytes())?;
        done.push(name);
    }
    Ok(format!("installed: {}", done.join(", ")))
}

/// Puts back what was there before. The settings and the program stay for another time.
pub fn uninstall(git: &Git) -> Result<String, String> {
    let mut done = Vec::new();
    for (name, command) in [PUSH, COMMIT] {
        let (file, kept) = (hooks(git).join(name), backup(git, name));
        if kept.exists() {
            write(&file, &read(&kept)?)?;
            fs::remove_file(&kept).map_err(failed("remove", &kept))?;
            done.push(format!("{name} is the old one again"));
        } else if fs::read(&file).is_ok_and(|now| now == hook(command).as_bytes()) {
            fs::remove_file(&file).map_err(failed("remove", &file))?;
            done.push(format!("{name} removed, there was none before"));
        }
    }
    Ok(if done.is_empty() { "nothing was installed".into() } else { done.join("; ") })
}

/// Shows that the installed hook is this program, that git starts it, that it blocks what it does
/// not understand, and that the rules with the present settings find a sample of every kind.
pub fn verify(git: &Git, settings: &Settings, who: &Who) -> Result<String, String> {
    if read(&hooks(git).join(PUSH.0))? != hook(PUSH.1).as_bytes() {
        return Err("the pre-push hook is not the installed one".into());
    }
    let program = folder(git).join(program_name());
    let output = Command::new(&program).arg("version").output().map_err(failed("run", &program))?;
    if String::from_utf8_lossy(&output.stdout).trim() != cache::version() {
        return Err("the installed program has another version: install again".into());
    }
    self_test(settings, who)?;
    let input = folder(git).join("verify.tmp");
    write(&input, b"not a line of git\n")?;
    let option = format!("--to-stdin={}", input.display());
    let mut run = git.command(&["hook", "run", &option, PUSH.0, "--", "origin", "nowhere"]);
    let output = run.output();
    _ = fs::remove_file(&input);
    let output = output.map_err(|e| format!("git can't be started: {e}"))?;
    // git sends what a hook prints to its own stderr
    let said = [output.stdout, output.stderr].concat();
    if output.status.success() || !String::from_utf8_lossy(&said).contains("Push blocked") {
        return Err("git does not start the hook, or the hook lets nonsense pass".into());
    }
    Ok(format!("the hook works, and all {} kinds are found", KINDS.len()))
}

fn self_test(settings: &Settings, who: &Who) -> Result<(), String> {
    let rules = Rules::new(settings, &who.users, &who.computers);
    let mut samples = samples();
    let mut add = |kind, words: &[String]| samples.extend(words.iter().map(|w| (kind, w.clone())));
    add(0, &settings.emails);
    add(2, &who.users);
    add(3, &who.computers);
    add(3, &settings.computers);
    add(4, &settings.names.iter().map(|n| n.name.clone()).collect::<Vec<_>>());
    add(5, &settings.folders);
    for (kind, name) in KINDS.iter().enumerate() {
        let mut own = samples.iter().filter(|s| s.0 == kind).peekable();
        if own.peek().is_none() || own.any(|s| rules.count(s.1.as_bytes())[kind] == 0) {
            return Err(format!("the rule for `{name}` does not work"));
        }
    }
    Ok(())
}

/// Made-up findings for all rules without personal settings, with the number of the kind. They
/// are put together only here, or this file could not be pushed.
pub fn samples() -> Vec<(usize, String)> {
    let long = "Ab1".repeat(14);
    let (at, slash) = ("@", "/");
    vec![
        (1, format!("some.one{at}gmail.com")),
        (1, format!("x{at}protonmail.com")),
        (5, format!("C:{slash}Users{slash}x")),
        (5, format!("{slash}c{slash}Users{slash}x")),
        (5, format!("{slash}home{slash}x")),
        (5, ["App", "Data"].concat()),
        (6, format!("ABCDEF~{}", 1)),
        (7, format!("ghp_{long}")),
        (7, format!("github_pat_{long}")),
        (8, format!("hf_{long}")),
        (9, format!("sk-{long}")),
        (10, format!("AKIA{}", &long[..16])),
        (10, format!("ASIA{}", &long[..16])),
        (10, format!("AIza{}", &long[..35])),
        (10, format!("xoxb-{long}")),
        (11, format!("{}BEGIN RSA PRIVATE KEY-----", "-".repeat(5))),
        (12, format!("eyJ{long}.eyJ{long}")),
        (13, format!("https:{slash}{slash}me:word{at}host")),
        (14, format!("password{} \"{long}\"", ':')),
        (14, format!("api_key{}{long}", '=')),
        (15, [1; 4].map(|n| n.to_string()).join(".")),
        (15, ["0a"; 6].join(":")),
        (15, format!("GPU-{}", "0a".repeat(4))),
        (15, [8, 4, 4, 4, 12].map(|n| "0".repeat(n)).join("-")),
        (16, format!("session_{}abc", "01")),
        (16, format!("claude.ai{slash}code")),
        (17, format!("glpat-{long}")),
        (17, format!("npm_{long}")),
        (17, format!("sk_live_{long}")),
    ]
}
