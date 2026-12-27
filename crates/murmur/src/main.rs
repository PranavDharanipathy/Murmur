//! murmur: see `murmur --help`, and args.rs for all texts.

use murmur::args::{self, Command};
use murmur::end::{Code, Result, Stop};
use murmur::folders::{Folders, shown};
use murmur::{dictate, doctor, files, setup, system, transcribe, uninstall};
use nano::engine::KERNELS;
use nano::gpu::compile_for;
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;

/// Returns the exit code of a command that has told everything itself.
fn run(command: Command) -> Result<u8> {
    match command {
        Command::Say(text) => println!("{text}"),
        Command::Setup { yes, json } => setup::run(yes, json)?,
        Command::Transcribe(options) => transcribe::run(&options)?,
        Command::Dictate(options) => dictate::run(options)?,
        Command::Doctor { json } => return doctor::run(json),
        Command::Uninstall { yes, keep_model, dry_run } => {
            uninstall::run(yes, keep_model, dry_run)?;
        }
        Command::List(folder) => print!("{}", files::list_of(&folder)?),
        Command::Compile(cards) => {
            let folder = Folders::find()?.compiler.at;
            for sm in cards {
                let made = compile_for(sm, KERNELS, &folder);
                match made {
                    Ok(code) => println!("sm_{sm}: {} bytes", code.len()),
                    Err(e) => println!(
                        "sm_{sm}: {}",
                        e.0.lines().take(8).collect::<Vec<_>>().join("\n  ")
                    ),
                }
            }
            eprintln!("with the compiler in {}", shown(&folder));
        }
    }
    Ok(0)
}

/// A double click opens a window that would close again at once.
fn explain_the_console() {
    if std::io::stdin().is_terminal() && system::has_own_window() {
        eprintln!(
            "\nMurmur works in a console. Open Windows Terminal in this folder (right click, \"Open \
             in Terminal\")\nand type: .\\murmur setup\n\nEnter closes this window."
        );
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

fn main() -> ExitCode {
    system::only_windows_own_libraries();
    system::end_on_ctrl_c();
    let line: Vec<OsString> = std::env::args_os().skip(1).collect();
    // another program that asked for JSON also gets its errors that way
    let json = line.iter().take_while(|a| *a != "--").any(|a| a == "--json");
    if line.is_empty() {
        eprintln!("{}", args::HELP);
        explain_the_console();
        return ExitCode::from(Code::Arguments as u8);
    }
    let stop: Stop = match args::read(&line).and_then(run) {
        Ok(code) => return ExitCode::from(code),
        Err(stop) => stop,
    };
    if json {
        let _ = writeln!(std::io::stdout(), "{}", stop.json());
    }
    eprintln!("{stop}");
    ExitCode::from(stop.code as u8)
}
