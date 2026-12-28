//! murmur: see `murmur --help`, and args.rs for all texts.

#![deny(clippy::print_stdout, clippy::print_stderr)] // say.rs tells why

use murmur::args::{self, Command};
use murmur::end::{Code, Result, Stop};
use murmur::folders::{Folders, shown};
use murmur::{dictate, doctor, files, say, setup, system, transcribe, uninstall};
use nano::engine::KERNELS;
use nano::gpu::compile_for;
use std::ffi::OsString;
use std::io::IsTerminal;
use std::process::ExitCode;

/// Returns the exit code of a command that has told everything itself.
fn run(command: Command) -> Result<u8> {
    match command {
        Command::Say(text) => say::out(text),
        Command::Setup { yes, json } => setup::run(yes, json)?,
        Command::Transcribe(options) => transcribe::run(&options)?,
        Command::Dictate(options) => dictate::run(options)?,
        Command::Doctor { json } => return doctor::run(json),
        Command::Uninstall { yes, keep_model, dry_run } => {
            uninstall::run(yes, keep_model, dry_run)?;
        }
        Command::List(folder) => say::out(files::list_of(&folder)?.trim_end()),
        Command::Compile(cards) => {
            let folder = Folders::find()?.compiler.at;
            for sm in cards {
                let made = compile_for(sm, KERNELS, &folder);
                match made {
                    Ok(code) => say::out(format!("sm_{sm}: {} bytes", code.len())),
                    Err(e) => {
                        let why = e.0.lines().take(8).collect::<Vec<_>>().join("\n  ");
                        say::out(format!("sm_{sm}: {why}"));
                    }
                }
            }
            say::err(format!("with the compiler in {}", shown(&folder)));
        }
    }
    Ok(0)
}

/// A double click opens a window that would close again at once.
fn explain_the_console() {
    if std::io::stdin().is_terminal() && system::has_own_window() {
        say::err(
            "\nMurmur works in a console. Open Windows Terminal in this folder (right click, \"Open \
             in Terminal\")\nand type: .\\murmur setup\n\nEnter closes this window.",
        );
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

fn main() -> ExitCode {
    system::only_windows_own_libraries();
    live::system::keep_output();
    system::end_on_ctrl_c();
    let line: Vec<OsString> = std::env::args_os().skip(1).collect();
    // another program that asked for JSON also gets its errors that way
    let json = line.iter().take_while(|a| *a != "--").any(|a| a == "--json");
    say::mistakes_end_with_1(json);
    if line.is_empty() {
        say::err(args::HELP);
        explain_the_console();
        return ExitCode::from(Code::Arguments as u8);
    }
    let stop: Stop = match args::read(&line).and_then(run) {
        Ok(code) => return ExitCode::from(code),
        Err(stop) => stop,
    };
    if json {
        say::out(say::json(&stop.json()));
    }
    say::err(&stop);
    ExitCode::from(stop.code as u8)
}
