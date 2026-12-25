//! Keeps personal details and keys out of what gets pushed.
//!
//! `scan` looks at commits, `rules` knows what to look for, `settings` holds the personal part
//! outside the project, and `cache` remembers what was clean.

pub mod cache;
pub mod git;
pub mod install;
pub mod rules;
pub mod scan;
pub mod settings;
mod sha256;
pub mod who;
