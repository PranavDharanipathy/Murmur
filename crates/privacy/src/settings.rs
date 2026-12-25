//! The personal part of the rules, kept in a file inside the git folder and never in the project.
//!
//! One `key=value` per line:
//! - `public`: the full id of the commit up to which everything is public and not ours. No
//!   branch, because a branch moves, and then its new commits would never be looked at.
//! - `email`: an own address
//! - `name`: `BEFORE|NAME|AFTER`, see `rules::Name`
//! - `computer`, `folder`: more words to find, besides the names the computer tells itself
//! - `accept`: `KIND|COUNT|PATH`, a finding the owner agreed to. COUNT is a number or `any`.
//! - `lines`: how many lines stand before this last one, so that a cut file is noticed
use std::path::Path;
use std::{fs, io};

use crate::rules::{KINDS, Name};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub public: String,
    pub emails: Vec<String>,
    pub names: Vec<Name>,
    pub computers: Vec<String>,
    pub folders: Vec<String>,
    pub accepts: Vec<Accept>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Accept {
    pub kind: String,
    /// None for any count
    pub count: Option<u64>,
    pub path: String,
}

impl Accept {
    /// Only for exactly this file: `place` is a short commit id, a colon and the path.
    pub fn covers(&self, kind: &str, place: &str, count: u64) -> bool {
        let Some((commit, path)) = place.split_once(':') else { return false };
        let commit = commit == "staged" || commit.len() == 7 && is_hex(commit);
        commit
            && kind == self.kind
            && path == self.path
            && self.count.is_none_or(|agreed| agreed == count)
    }
}

pub fn is_hex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The full id of a git object
pub fn is_id(text: &str) -> bool {
    is_hex(text) && matches!(text.len(), 40 | 64)
}

impl Settings {
    /// Errors name the line and never show it.
    pub fn parse(text: &str) -> Result<Settings, String> {
        let mut settings = Settings::default();
        let lines: Vec<&str> = text.lines().collect();
        let Some((last, lines)) = lines.split_last() else { return Err("it is empty".into()) };
        if *last != format!("lines={}", lines.len()) {
            return Err("the last line does not give the number of the lines before it".into());
        }
        for (i, line) in lines.iter().enumerate() {
            settings.add(line).ok_or(format!("line {} is not understood", i + 1))?;
        }
        if settings.public.is_empty() || settings.emails.is_empty() || settings.names.is_empty() {
            return Err("it needs a public commit, an email and a name".into());
        }
        Ok(settings)
    }

    fn add(&mut self, line: &str) -> Option<()> {
        let (key, value) = line.split_once('=')?;
        if value.trim() != value || value.is_empty() {
            return None;
        }
        let parts: Vec<&str> = value.split('|').collect();
        match (key, &parts[..]) {
            ("public", [id]) if self.public.is_empty() && is_id(id) => {
                self.public = id.to_string();
            }
            ("email", [email]) => self.emails.push(email.to_string()),
            ("computer", [word]) => self.computers.push(word.to_string()),
            ("folder", [word]) => self.folders.push(word.to_string()),
            ("name", [before, name, after]) if !name.is_empty() => self.names.push(Name {
                before: before.to_string(),
                name: name.to_string(),
                after: after.to_string(),
            }),
            ("accept", [kind, count, path]) if KINDS.contains(kind) && !path.is_empty() => {
                let count = match *count {
                    "any" => None,
                    n => Some(n.parse().ok()?),
                };
                self.accepts.push(Accept { kind: kind.to_string(), count, path: path.to_string() });
            }
            _ => return None,
        }
        Some(())
    }

    pub fn load(file: &Path) -> Result<(Settings, String), String> {
        let text = fs::read_to_string(file).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => {
                "there are no privacy settings yet: run `privacy settings`".to_string()
            }
            _ => format!("the privacy settings can't be read: {e}"),
        })?;
        let settings =
            Settings::parse(&text).map_err(|e| format!("the privacy settings are damaged: {e}"))?;
        Ok((settings, text))
    }

    pub fn to_text(&self) -> String {
        let mut lines = vec![format!("public={}", self.public)];
        lines.extend(self.emails.iter().map(|e| format!("email={e}")));
        let name = |n: &Name| format!("name={}|{}|{}", n.before, n.name, n.after);
        lines.extend(self.names.iter().map(name));
        lines.extend(self.computers.iter().map(|w| format!("computer={w}")));
        lines.extend(self.folders.iter().map(|w| format!("folder={w}")));
        lines.extend(self.accepts.iter().map(|a| {
            let count = a.count.map_or("any".to_string(), |n| n.to_string());
            format!("accept={}|{count}|{}", a.kind, a.path)
        }));
        lines.push(format!("lines={}\n", lines.len()));
        lines.join("\n")
    }

    /// Takes the values out of the old hook and the old Python scan. Anything that does not look
    /// exactly as expected is an error, so that no rule gets lost.
    pub fn from_old(hook: &str, scan: &str, public: &str) -> Result<Settings, String> {
        let missing = |what: &str| format!("the old files don't show {what} in the known form");
        let emails = between(hook, "MY_EMAILS=\"", "\"").ok_or(missing("the emails"))?;
        between(hook, "\"main..$lsha\"", ")").ok_or(missing("the range"))?;
        let pattern = |kind: &str| {
            let line = scan.lines().find(|l| l.trim().starts_with(&format!("\"{kind}\":")))?;
            between(line, "r\"", "\"")
        };
        let mut settings = Settings {
            public: public.to_string(),
            emails: emails.split(',').filter(|e| !e.is_empty()).map(str::to_string).collect(),
            ..Settings::default()
        };
        let names = pattern("my real name").ok_or(missing("the names"))?;
        for part in names.split('|') {
            settings.names.push(old_name(part).ok_or(missing("a name"))?);
        }
        // its first part is the name of this computer, which the program finds itself
        let computers = pattern("computer name").ok_or(missing("the computer names"))?;
        for word in computers.split('|').filter(|w| !w.is_empty()) {
            settings.computers.push(plain(word).ok_or(missing("a computer name"))?);
        }
        let folders = pattern("user folder path").ok_or(missing("the folders"))?;
        settings.folders.extend(folders.split('|').filter_map(plain));
        // the other three are the general patterns in `rules`
        if folders.split('|').filter(|f| plain(f).is_none()).count() != 3 {
            return Err(missing("the folders"));
        }
        // `assigned secret .*:PATH` and `^  KIND +COUNT  [0-9a-f]{7}:PATH[[:space:]]*$`
        let any = between(hook, "|assigned secret .*:", "\"").ok_or(missing("an exception"))?;
        settings.accepts.push(Accept {
            kind: "assigned secret".into(),
            count: None,
            path: any.replace("\\.", "."),
        });
        for line in hook.split("'^  ").skip(1) {
            let accept = (|| {
                let (kind, rest) = line.split_once(" +")?;
                let (count, rest) = rest.split_once("  [0-9a-f]{7}:")?;
                let path = rest.split_once("[[:space:]]*$'")?.0;
                let count = Some(count.parse().ok()?);
                Some(Accept { kind: kind.into(), count, path: path.replace("\\.", ".") })
            })();
            settings.accepts.push(accept.ok_or(missing("an exception"))?);
        }
        // the same checks as for a file, and proof that the file gives the same back
        match Settings::parse(&settings.to_text()) {
            Ok(read) if read == settings => Ok(settings),
            _ => Err(missing("every value")),
        }
    }
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    Some(text.split_once(start)?.1.split_once(end)?.0)
}

/// A pattern that is only a word
fn plain(pattern: &str) -> Option<String> {
    let word = !pattern.is_empty() && pattern.chars().all(char::is_alphanumeric);
    word.then(|| pattern.to_string())
}

/// `(?<!BEFORE)NAME(?!AFTER)`, where both brackets may be missing
fn old_name(pattern: &str) -> Option<Name> {
    let (before, rest) = match pattern.strip_prefix("(?<!") {
        Some(rest) => rest.split_once(')').map(|(b, r)| (plain(b), r))?,
        None => (Some(String::new()), pattern),
    };
    let (name, after) = match rest.split_once("(?!") {
        Some((name, after)) => (name, plain(after.strip_suffix(')')?)),
        None => (rest, Some(String::new())),
    };
    Some(Name { before: before?, name: plain(name)?, after: after? })
}
