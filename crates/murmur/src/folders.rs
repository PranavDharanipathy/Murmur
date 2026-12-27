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
            std::path::absolute(&path).map_err(|e| Stop::odd(format!("{}: {e}", path.display())))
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

/// A path for messages, without the person's name in it where Windows has a word for that part.
pub fn shown(path: &Path) -> String {
    for name in ["LOCALAPPDATA", "USERPROFILE"] {
        if let Some(from) = std::env::var_os(name).filter(|v| !v.is_empty())
            && let Ok(rest) = path.strip_prefix(&from)
        {
            return Path::new(&format!("%{name}%")).join(rest).display().to_string();
        }
    }
    path.display().to_string()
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
}
