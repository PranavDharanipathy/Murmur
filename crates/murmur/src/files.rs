//! The files that Murmur needs, with their sizes and checksums: data/files.txt.

use crate::end::{Result, Stop, of_file};
use crate::sha::{self, Sha};
use std::fs::File;
use std::path::Path;

const LIST: &str = include_str!("../data/files.txt");

#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub name: String,
    pub size: u64,
    pub sha: String,
}

/// A file inside NVIDIA's package.
#[derive(Clone, Debug, PartialEq)]
pub struct Packed {
    pub file: Wanted,
    pub inside: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    /// The address before the names of the model's files.
    pub base: String,
    pub model: Vec<Wanted>,
    /// NVIDIA's package, whose name is a whole address, and what Murmur takes out of it.
    pub package: Wanted,
    pub compiler: Vec<Packed>,
}

impl List {
    /// The list of this version of Murmur.
    pub fn own() -> List {
        #[cfg(feature = "test-files")]
        if let Some(file) = std::env::var_os("MURMUR_TEST_FILES") {
            let text = std::fs::read_to_string(file).expect("MURMUR_TEST_FILES");
            return List::read(&text).expect("MURMUR_TEST_FILES");
        }
        List::read(LIST).expect("the list was tested when Murmur was built")
    }

    pub fn read(text: &str) -> std::result::Result<List, String> {
        let nothing = Wanted { name: String::new(), size: 0, sha: String::new() };
        let mut list =
            List { base: String::new(), model: vec![], package: nothing, compiler: vec![] };
        for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            let wrong = || format!("wrong line: {line}");
            let words: Vec<&str> = line.split_whitespace().collect();
            if let ["base", base] = words[..] {
                list.base = base.trim_end_matches('/').into();
                continue;
            }
            let [kind, name, size, sha, ref more @ ..] = words[..] else { return Err(wrong()) };
            let size = size.parse().map_err(|_| wrong())?;
            if sha.len() != 64 || !sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                return Err(wrong());
            }
            let file = Wanted { name: name.into(), size, sha: sha.into() };
            // these become names of files on disk
            let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
            let safe = name.chars().all(plain) && !name.starts_with('.');
            match (kind, more) {
                ("model", []) if safe => list.model.push(file),
                ("package", []) => list.package = file,
                ("compiler", [inside]) if safe => {
                    list.compiler.push(Packed { file, inside: (*inside).into() });
                }
                _ => return Err(wrong()),
            }
        }
        if list.model.is_empty() || list.compiler.is_empty() || list.package.name.is_empty() {
            return Err("the list is not complete".into());
        }
        Ok(list)
    }

    /// Bytes of the model.
    pub fn model_size(&self) -> u64 {
        self.model.iter().map(|f| f.size).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Right,
    Missing,
    /// Not of the right size, or with other contents.
    Wrong,
}

impl Wanted {
    /// Compares only the size, which takes no time.
    pub fn glance(&self, folder: &Path) -> State {
        match std::fs::metadata(folder.join(&self.name)) {
            Ok(m) if m.is_file() && m.len() == self.size => State::Right,
            Ok(_) => State::Wrong,
            Err(_) => State::Missing,
        }
    }

    /// Reads the whole file.
    pub fn check(&self, folder: &Path) -> Result<State> {
        let seen = self.glance(folder);
        if seen != State::Right {
            return Ok(seen);
        }
        let path = folder.join(&self.name);
        let mut sha = Sha::new();
        let read = File::open(&path).and_then(|f| sha::read(&mut sha, f));
        read.map_err(|e| of_file("reading", &path, &e))?;
        Ok(if sha.hex() == self.sha { State::Right } else { State::Wrong })
    }
}

/// data/files.txt with the model's files as they are in a folder. For new releases of the model.
pub fn list_of(folder: &Path) -> Result<String> {
    let old = List::own();
    let mut out = String::new();
    let mut put = false;
    for line in LIST.lines() {
        if !line.starts_with("model ") {
            out += &format!("{line}\n");
            continue;
        }
        if std::mem::replace(&mut put, true) {
            continue;
        }
        for file in &old.model {
            let (path, mut sha) = (folder.join(&file.name), Sha::new());
            let read = File::open(&path).and_then(|f| sha::read(&mut sha, f));
            read.map_err(|e| of_file("reading", &path, &e))?;
            let size = sha.size;
            out += &format!("model {} {size} {}\n", file.name, sha.hex());
        }
    }
    List::read(&out).map_err(Stop::odd)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_right() {
        let list = List::own();
        for name in ["model.safetensors", "guess.safetensors", "tokenizer.json", "NOTICE.txt"] {
            assert!(list.model.iter().any(|f| f.name == name), "{name}");
        }
        assert!(list.base.starts_with("https://github.com/PranavDharanipathy/Murmur/releases/"));
        assert!(list.package.name.starts_with("https://files.pythonhosted.org/"));
        assert_eq!(list.compiler.len(), 3);
    }

    #[test]
    fn wrong_lists_are_refused() {
        let sha = "0".repeat(64);
        let list = |model: &str| {
            let rest = format!("package x 1 {sha}\ncompiler y 1 {sha} in/y\nbase http://z/");
            List::read(&format!("# words\n{model}\n\n{rest}"))
        };
        let right = list(&format!("model a 5 {sha}")).unwrap();
        assert_eq!((right.model_size(), &*right.base), (5, "http://z"));
        let names = ["../a", "a/b", "a\\b", "C:a", "..", ".a"];
        for wrong in names.map(|n| format!("model {n} 5 {sha}")) {
            assert!(list(&wrong).is_err(), "{wrong}");
        }
        for wrong in ["", "model a 5 123", "model a", "other a 5"] {
            assert!(list(wrong).is_err(), "{wrong}");
        }
        assert!(list(&format!("model a b {sha}")).is_err());
    }

    #[test]
    fn files_are_judged_by_size_and_contents() {
        let folder = crate::made::tests::folder("judged");
        let file = Wanted { name: "a".into(), size: 3, sha: sha::hex(b"abc") };
        assert_eq!(file.check(&folder), Ok(State::Missing));
        for (bytes, state) in
            [(&b"abc"[..], State::Right), (b"abd", State::Wrong), (b"ab", State::Wrong)]
        {
            std::fs::write(folder.join("a"), bytes).unwrap();
            assert_eq!(file.check(&folder), Ok(state));
        }
        std::fs::remove_file(folder.join("a")).unwrap();
        std::fs::create_dir(folder.join("a")).unwrap();
        assert_eq!(file.check(&folder), Ok(State::Wrong));
    }
}
