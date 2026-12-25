//! Common names that need no list from the person: first names and family names, about 28,000.
//!
//! They are never put into a text. The engine writes common names right by itself, and with so many
//! of them something always sounds a little like a rare word. They only protect what the engine
//! wrote: see `Names::keep_known`.

use std::collections::HashSet;

pub struct KnownNames(HashSet<&'static str>);

impl KnownNames {
    /// The names in `data/names.txt`. Reading them takes a few milliseconds; do it once.
    pub fn common() -> KnownNames {
        KnownNames(include_str!("../data/names.txt").lines().collect())
    }

    /// Whether every part of a name is common, whatever its capitals: "Anna Miller", "Smith-Jones".
    pub fn has(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        let mut parts = name.split([' ', '-']).filter(|p| !p.is_empty()).peekable();
        parts.peek().is_some() && parts.all(|p| self.0.contains(p))
    }
}
