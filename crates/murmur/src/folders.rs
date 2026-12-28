//! Where Murmur keeps its files.

use crate::end::{Result, Stop};
use nano::engine::Files;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// One of the three folders, which a variable may put elsewhere. Then it belongs to the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub at: PathBuf,
    /// Murmur's own, below its home.
    pub own: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folders {
    pub home: PathBuf,
    pub model: Place,
    pub compiler: Place,
    pub kernels: Place,
}

pub const MODEL: &str = "model";
pub const COMPILER: &str = "compiler";
pub const KERNELS: &str = "kernels";

impl Folders {
    pub fn find() -> Result<Folders> {
        Folders::from(|name| std::env::var_os(name))
    }

    /// `variable`: the environment. An empty variable counts as none.
    pub fn from(variable: impl Fn(&str) -> Option<OsString>) -> Result<Folders> {
        let folder = |name: &str| variable(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let whole = |path: PathBuf| {
            std::path::absolute(&path).map_err(|e| Stop::odd(format!("{}: {e}", shown(&path))))
        };
        let home = match (folder("MURMUR_HOME"), folder("LOCALAPPDATA")) {
            (Some(home), _) => home,
            (None, Some(local)) => local.join("Murmur"),
            (None, None) => {
                return Err(Stop::new(
                    crate::end::Code::Unexpected,
                    "Windows names no folder for the files of programs (LOCALAPPDATA)",
                    "set MURMUR_HOME to a folder for Murmur's files",
                ));
            }
        };
        let home = whole(home)?;
        let place = |name: &str, own: &str| {
            Ok(match folder(name) {
                Some(at) => Place { at: whole(at)?, own: false },
                None => Place { at: home.join(own), own: true },
            })
        };
        Ok(Folders {
            model: place("MURMUR_MODEL", MODEL)?,
            compiler: place("MURMUR_NVRTC", COMPILER)?,
            kernels: place("MURMUR_CACHE", KERNELS)?,
            home,
        })
    }

    /// The same for the engine.
    pub fn engine(&self) -> Files {
        Files {
            model: self.model.at.clone(),
            cache: self.kernels.at.clone(),
            compiler: Some(self.compiler.at.clone()),
        }
    }
}

/// A path for messages and reports, without the name of the person: where Windows has a word for
/// the first part, that word stands there.
pub fn shown(path: &Path) -> String {
    Hides::from(|name| std::env::var_os(name)).path(path)
}

/// The same for a file that a person named: its own name stays as it is, whatever is in it.
pub fn shown_file(path: &Path) -> String {
    Hides::from(|name| std::env::var_os(name)).file(path)
}

/// The same for a text that may have paths in it, such as an error of the engine.
pub fn without_names(text: &str) -> String {
    Hides::from(|name| std::env::var_os(name)).text(text, false)
}

/// What is not shown.
struct Hides {
    /// Folders and the words that stand for them, the inner one first.
    places: Vec<(&'static str, Vec<char>)>,
    /// The person's name, as Windows and the folder have it.
    names: Vec<Vec<char>>,
}

const PERSON: &str = "%USERNAME%";

fn is_slash(c: char) -> bool {
    c == '\\' || c == '/'
}

/// Windows takes capitals and small letters, and both kinds of slashes, for the same.
fn starts(text: &[char], with: &[char]) -> bool {
    let plain = |c: char| if c == '/' { '\\' } else { c.to_lowercase().next().unwrap_or(c) };
    text.len() >= with.len() && text.iter().zip(with).all(|(&a, &b)| plain(a) == plain(b))
}

/// Without the `\\?\` or `\\.\` that some programs write before a path.
fn plain(path: &Path) -> String {
    let text = path.display().to_string();
    let rest = [r"\\?\", r"\\.\"].iter().find_map(|p| text.strip_prefix(p));
    match rest {
        Some(rest) if rest.starts_with(r"UNC\") => format!(r"\\{}", &rest[4..]),
        Some(rest) if rest.chars().nth(1) == Some(':') => rest.into(),
        _ => text,
    }
}

/// The path as the disk knows it: no short names, which end in ~ and a number, and no links.
/// The end of it may not be there yet.
fn real(path: &Path) -> Option<String> {
    let known = |a: &Path| Some((a.to_path_buf(), std::fs::canonicalize(a).ok()?));
    let (there, known) = path.ancestors().find_map(known)?;
    let rest = path.strip_prefix(there).ok()?;
    Some(plain(&if rest.as_os_str().is_empty() { known } else { known.join(rest) }))
}

impl Hides {
    /// `variable`: the environment.
    fn from(variable: impl Fn(&str) -> Option<OsString>) -> Hides {
        let get = |name| variable(name).filter(|v| !v.is_empty());
        let mut hides = Hides { places: vec![], names: vec![] };
        for name in ["LOCALAPPDATA", "USERPROFILE"] {
            let Some(folder) = get(name).map(PathBuf::from) else { continue };
            for text in [Some(plain(&folder)), real(&folder)].into_iter().flatten() {
                let text: Vec<char> = text.trim_end_matches(is_slash).chars().collect();
                if text.len() > 3 {
                    hides.places.push((name, text));
                }
            }
        }
        let folder = get("USERPROFILE").and_then(|p| Some(Path::new(&p).file_name()?.to_owned()));
        for name in [get("USERNAME"), folder].into_iter().flatten() {
            let name = name.to_string_lossy().to_lowercase();
            // a word that Murmur's own paths have says nothing about anybody
            let ours = ["murmur", MODEL, COMPILER, KERNELS, "users", "username"];
            if name.chars().count() > 1 && !ours.contains(&&*name) {
                hides.names.push(name.chars().collect());
            }
        }
        hides
    }

    fn path(&self, path: &Path) -> String {
        let text = plain(path);
        let hidden = self.text(&text, true);
        // a short name or a link may hide where it is
        if path.is_absolute()
            && !hidden.starts_with('%')
            && (hidden != text || text.contains('~'))
            && let Some(real) = real(path)
        {
            return self.text(&real, true);
        }
        hidden
    }

    fn file(&self, path: &Path) -> String {
        let (all, text) = (self.path(path), plain(path));
        let at = text.rfind(is_slash).map_or(0, |i| i + 1);
        let (folder, name) = text.split_at(at);
        // a disk, or a folder that has a word of its own
        if name.is_empty() || self.places.iter().any(|(word, _)| all == format!("%{word}%")) {
            return all;
        }
        let Some(slash) = folder.chars().last() else { return text };
        let mut shown = self.path(Path::new(folder));
        if !shown.ends_with(is_slash) {
            shown.push(slash); // the path as the disk knows it has none at its end
        }
        shown + name
    }

    /// `is_path`: all of it is one path. Otherwise names are only hidden where a path seems to be.
    fn text(&self, text: &str, is_path: bool) -> String {
        let text: Vec<char> = text.chars().collect();
        let ends = |c: Option<&char>| c.is_none_or(|c| !c.is_alphanumeric());
        // a folder Ann is not the beginning of a folder Ann-Marie
        let folder_ends = |c: Option<&char>| {
            c.is_none_or(|&c| is_slash(c) || c.is_whitespace() || "\"'`:,;)".contains(c))
        };
        let users: Vec<char> = r"\users\".chars().collect();
        let mut out = String::new();
        let (mut at, mut in_path) = (0, is_path);
        while let Some(&c) = text.get(at) {
            let (before, rest) = text.split_at(at);
            let begins = ends(before.last());
            let is_place = |(_, from): &&(_, Vec<char>)| {
                begins && starts(rest, from) && folder_ends(rest.get(from.len()))
            };
            if let Some((name, from)) = self.places.iter().find(is_place) {
                out += &format!("%{name}%");
                (at, in_path) = (at + from.len(), true);
                continue;
            }
            // in another place, such as D:\Ann or a share
            let after_slash = before.last().is_some_and(|&c| is_slash(c));
            in_path = is_path || after_slash || (in_path && !c.is_whitespace() && c != '"');
            let is_name = |n: &&Vec<char>| starts(rest, n) && ends(rest.get(n.len()));
            if in_path
                && begins
                && let Some(name) = self.names.iter().find(is_name)
            {
                out += PERSON;
                at += name.len();
                continue;
            }
            // whoever it is, below the folder of all people
            if after_slash && at >= users.len() && starts(&text[at - users.len()..], &users) {
                let end = rest.iter().position(|&c| is_slash(c) || "\"'`:\n".contains(c));
                let end = end.unwrap_or(rest.len());
                let name: String = rest[..end].iter().collect();
                if end > 0 && !name.eq_ignore_ascii_case("public") && !name.starts_with('%') {
                    out += "..."; // not the folder that %USERNAME% stands for
                    at += end;
                    continue;
                }
            }
            out.push(c);
            at += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(set: &[(&str, &str)]) -> Result<Folders> {
        Folders::from(|name| set.iter().find(|(n, _)| *n == name).map(|(_, v)| v.into()))
    }

    #[test]
    fn variables_move_the_folders() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let [local, home, model] = ["l", "h \u{e9}", "m"].map(|n| format!("{root}{n}"));
        let usual = folders(&[("LOCALAPPDATA", &local), ("MURMUR_HOME", "")]).unwrap();
        assert_eq!(usual.home, Path::new(&local).join("Murmur"));
        assert_eq!(usual.kernels, Place { at: usual.home.join("kernels"), own: true });
        let moved = [("LOCALAPPDATA", &*local), ("MURMUR_HOME", &home), ("MURMUR_MODEL", &model)];
        let moved = folders(&moved).unwrap();
        assert_eq!(moved.compiler, Place { at: Path::new(&home).join("compiler"), own: true });
        assert_eq!(moved.model, Place { at: model.into(), own: false });
        assert!(folders(&[]).is_err());
        assert!(folders(&[("MURMUR_HOME", "here")]).unwrap().home.is_absolute());
    }

    fn hides(name: &str, profile: &str) -> Hides {
        let local = format!(r"{profile}\AppData\Local");
        Hides::from(|v| match v {
            "LOCALAPPDATA" => Some((&local).into()),
            "USERPROFILE" => Some(profile.into()),
            "USERNAME" => Some(name.into()),
            _ => None,
        })
    }

    #[cfg(windows)]
    #[test]
    fn nobodys_name_is_shown() {
        // written with signs, so that no example looks like the folder of a real person
        let real_form = |text: &str| {
            let signs = [('@', "Users"), ('&', "users"), ('#', "USERS"), ('+', "~")];
            signs.iter().fold(text.to_string(), |t, (sign, word)| t.replace(*sign, word))
        };
        let hides = hides("Zoe Q", &real_form(r"C:\@\zoeq.HOME"));
        for (path, seen) in [
            (r"C:\@\zoeq.HOME\AppData\Local\Murmur\model", r"%LOCALAPPDATA%\Murmur\model"),
            (r"c:\&\ZOEQ.home\appdata\LOCAL\Murmur", r"%LOCALAPPDATA%\Murmur"),
            ("C:/#/zoeq.home/a.wav", "%USERPROFILE%/a.wav"),
            (r"C:\@\zoeq.HOME", "%USERPROFILE%"),
            (r"\\?\C:\@\zoeq.HOME\a", r"%USERPROFILE%\a"),
            (r"\\.\C:\@\zoeq.HOME\a", r"%USERPROFILE%\a"),
            (r"\\?\UNC\server\Zoe Q\a", r"\\server\%USERNAME%\a"),
            (r"\\localhost\c$\@\zoeq.HOME\a", r"\\localhost\c$\@\%USERNAME%\a"),
            (r"D:\zoe q\model", r"D:\%USERNAME%\model"),
            (r"D:\old zoe q-2\model", r"D:\old %USERNAME%-2\model"),
            (r"D:\of_zoeq.home\a", r"D:\of_%USERNAME%\a"),
            (r"C:\@\zoeq.HOME2\a", r"C:\@\...\a"),
            (r"C:\@\ZOEQ+1.HOM\a", r"C:\@\...\a"),
            (r"C:\@\Somebody Else\a", r"C:\@\...\a"),
            (r"C:\@\Public\a", r"C:\@\Public\a"),
            (r"D:\models\a", r"D:\models\a"),
        ] {
            let (path, seen) = (real_form(path), real_form(seen));
            assert_eq!(hides.path(Path::new(&path)), seen, "{path}");
        }
        for (path, seen) in [
            (r"C:\@\zoeq.HOME\talk with zoe q.mp3", r"%USERPROFILE%\talk with zoe q.mp3"),
            (r"D:\zoe q\zoe q.mp3", r"D:\%USERNAME%\zoe q.mp3"),
            ("zoe q.mp3", "zoe q.mp3"),
            ("zoe q/zoe q.mp3", "%USERNAME%/zoe q.mp3"),
            (r"C:\@\zoeq.HOME", "%USERPROFILE%"),
            ("D:\\", "D:\\"),
        ] {
            let (path, seen) = (real_form(path), real_form(seen));
            assert_eq!(hides.file(Path::new(&path)), seen, "{path}");
        }
        // a folder that is really there takes another way
        let there = crate::made::tests::folder("shown");
        let folder = there.join("zoe q");
        std::fs::create_dir_all(&folder).unwrap();
        let seen = hides.file(&folder.join("zoe q.mp3"));
        assert!(seen.ends_with(r"\%USERNAME%\zoe q.mp3"), "{seen}");
        let text = r#"C:\@\zoeq.HOME\m\a.bin: not found (in "D:/Zoe Q/x", asked by Zoe Q)"#;
        let seen = r#"%USERPROFILE%\m\a.bin: not found (in "D:/%USERNAME%/x", asked by Zoe Q)"#;
        assert_eq!(hides.text(&real_form(text), false), seen);
    }

    /// Names that Murmur's own folders have, too.
    #[test]
    fn a_person_named_like_a_folder() {
        assert_eq!(
            hides("model", "/home/x/murmur").text("/data/model/murmur", true),
            "/data/model/murmur"
        );
    }

    #[cfg(windows)]
    #[test]
    fn links_do_not_hide_a_place() {
        let all = crate::made::tests::folder("shown");
        let profile = all.join("somebody");
        std::fs::create_dir(&profile).unwrap();
        let hides = hides("somebody", profile.to_str().unwrap());
        // the temporary folder itself may have a short name, as on GitHub's computers
        let other = std::fs::canonicalize(&profile).unwrap();
        assert_eq!(hides.path(&other.join(r"not\yet")), r"%USERPROFILE%\not\yet");
    }
}
