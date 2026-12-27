//! Checks the project, and proves that what is staged was checked. Start the program itself, not
//! a script: `target/release/check.exe` (build it with `cargo build --release -p check`).
//!
//! Everything is a check with a key: each test program, the lint, the format of each file, and
//! the lines of checks.txt (see plan.rs). A key is a hash of everything the result depends on:
//! sources, those of the crates it uses, manifests, data files, the version of Rust, settings,
//! the model, the graphics driver, and this program itself. A check that passed is a proof for
//! its key, in every copy of the project on this computer. A check that failed, or that said it
//! skipped something, is never a proof.
//!
//! What makes a proof safe to rely on:
//!
//! - rustc's own list of the files it used is compared with the key after every build.
//! - A test program is known by its content too: if a change leaves it the same, with the same
//!   data, it does not run again.
//! - `ready` compares git's index with the folder by content. If any file differs, or is not
//!   known to git, it works in a clean copy of what is staged instead, outside the project. At
//!   the end it compares again. READY means that nothing failed, was left out, waits or changed.
//! - Cargo goes by times and keys by content: times.rs keeps the two together.
//! - Checks see only a few known variables, and settings above the project are refused.
//! - A proof rests on others: if one is found wrong, all that were built on it end, up to those
//!   of whole commits.
//! - `scratch` trusts nothing: it builds everything anew in a clean copy, and runs every test
//!   program with only the files that its key has. A file that a key lacks makes a test fail.
//! - `ready` runs one proved test again each time, and `audit` as many as you like.
//!
//! It is the maintainer's program and works on Windows only: it asks Windows for the exact file
//! times and for the programs that run. Nothing else in the project needs it; CONTRIBUTING.md has
//! the plain cargo commands.

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod cargo;
#[cfg(windows)]
mod pattern;
#[cfg(windows)]
mod plan;
#[cfg(windows)]
mod process;
#[cfg(windows)]
mod program;
#[cfg(windows)]
mod proofs;
#[cfg(windows)]
mod run;
#[cfg(windows)]
mod sha;
#[cfg(windows)]
mod times;
#[cfg(windows)]
mod tree;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("check works on Windows only; CONTRIBUTING.md has the plain cargo commands");
    std::process::ExitCode::from(2)
}
