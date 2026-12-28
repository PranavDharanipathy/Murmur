//! The program `murmur`: gets its files, writes the text of sound files, and dictates.

#![deny(clippy::print_stdout, clippy::print_stderr)] // say.rs tells why

pub mod args;
pub mod cut;
pub mod dictate;
pub mod doctor;
pub mod download;
pub mod end;
pub mod files;
pub mod folders;
pub mod http;
pub mod inflate;
pub mod itself;
pub mod made;
pub mod media;
pub mod open;
pub mod resample;
pub mod say;
pub mod setup;
pub mod sha;
pub mod sound;
pub mod system;
pub mod transcribe;
pub mod uninstall;
pub mod wav;
