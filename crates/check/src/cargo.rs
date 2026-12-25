//! What cargo and rustc know: the toolchain, the crates with their tests, the programs that were
//! built, and which files went into them.

use crate::sha::{Id, Sha, hex};
use crate::tree::Folder;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// The programs of one Rust version. They are started directly: `cargo` and `rustc` on the PATH
/// are usually rustup's, which start the real ones, and a start is slow here.
pub struct Toolchain {
    bin: PathBuf,
    /// Its version, and all settings outside the project that change what it builds.
    pub id: Id,
}

/// Variables that change how or what cargo builds.
fn settings() -> Vec<String> {
    let harmless = |n: &str| {
        let own = ["CARGO", "CARGO_HOME", "CARGO_TARGET_DIR", "CARGO_BUILD_JOBS"];
        // set by cargo for the programs it starts, such as the tests of this one
        let given =
            ["CARGO_PKG_", "CARGO_MANIFEST_", "CARGO_BIN_", "CARGO_CRATE_", "CARGO_PRIMARY_"];
        own.contains(&n) || given.iter().any(|g| n.starts_with(g))
    };
    let about = |n: &str| {
        ["CARGO", "RUSTC", "RUSTFLAGS", "RUSTDOC"].iter().any(|p| n.starts_with(p)) && !harmless(n)
    };
    let mut all: Vec<String> = env::vars_os()
        .map(|(n, v)| (n.to_string_lossy().to_uppercase(), v))
        .filter(|(n, _)| about(n))
        .map(|(n, v)| format!("{n}={}", v.to_string_lossy()))
        .collect();
    all.sort();
    all
}

fn output(program: &Path, args: &[&str], root: &Path) -> Result<String, String> {
    let out = Command::new(program).args(args).current_dir(root).output();
    let out = out.map_err(|e| format!("{}: {e}", program.display()))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

impl Toolchain {
    /// Asks rustc only if something changed that decides which rustc it is.
    pub fn find(root: &Path, memory: &Path) -> Result<Toolchain, String> {
        let user = PathBuf::from(env::var_os("USERPROFILE").unwrap_or_default());
        let folder =
            |name: &str, usual| env::var_os(name).map_or_else(|| user.join(usual), PathBuf::from);
        let (rustup, cargo) = (folder("RUSTUP_HOME", ".rustup"), folder("CARGO_HOME", ".cargo"));
        let read = |p: PathBuf| fs::read(p).unwrap_or_default();
        let mut choice = Sha::new();
        choice.piece(read(rustup.join("settings.toml")));
        for name in ["RUSTUP_TOOLCHAIN", "PATH"] {
            choice.piece(env::var_os(name).unwrap_or_default().as_encoded_bytes());
        }
        // By content: a clean copy inside the project finds the project's settings too
        let mut configs = BTreeSet::from([read(cargo.join("config.toml"))]);
        for dir in root.ancestors() {
            // where it is counts, because rustup's own settings can name folders
            choice.piece(dir.as_os_str().as_encoded_bytes());
            choice.piece(read(dir.join("rust-toolchain")));
            choice.piece(read(dir.join("rust-toolchain.toml")));
            for name in [".cargo/config.toml", ".cargo/config"] {
                configs.insert(read(dir.join(name)));
            }
        }
        let stamp = |bin: &Path| {
            let about = fs::metadata(bin.join("rustc.exe")).ok()?;
            Some(format!("{} {:?}", about.len(), about.modified().ok()?))
        };
        let note = memory.join(format!("rust-{}", hex(&choice.end())));
        let known = fs::read_to_string(&note).ok().and_then(|t| {
            let [bin, time, version] = t.splitn(3, '\n').collect::<Vec<_>>()[..] else {
                return None;
            };
            let bin = PathBuf::from(bin);
            (stamp(&bin)? == time).then(|| (bin, version.to_string()))
        });
        let (bin, version) = match known {
            Some(k) => k,
            None => {
                let place = output(Path::new("rustc"), &["--print", "sysroot"], root)?;
                let bin = Path::new(&place).join("bin");
                let version = output(&bin.join("rustc.exe"), &["-vV"], root)?;
                let time = stamp(&bin).ok_or("rustc is not where it says")?;
                let text = format!("{}\n{time}\n{version}", bin.display());
                fs::create_dir_all(memory)
                    .and_then(|()| fs::write(&note, text))
                    .map_err(|e| format!("{}: {e}", note.display()))?;
                (bin, version)
            }
        };
        let mut id = Sha::new();
        id.piece(version);
        configs.iter().filter(|c| !c.is_empty()).for_each(|c| id.piece(c));
        settings().iter().for_each(|s| id.piece(s));
        Ok(Toolchain { bin, id: id.end() })
    }

    pub fn has(&self, program: &str) -> bool {
        ["cargo", "rustc", "rustfmt"].contains(&program)
    }

    /// One of its programs, which finds the others without rustup's help.
    pub fn command(&self, program: &str, jobs: usize) -> Command {
        let mut c = Command::new(self.bin.join(format!("{program}.exe")));
        let old = env::var_os("PATH").unwrap_or_default();
        let all = [self.bin.clone()].into_iter().chain(env::split_paths(&old));
        c.env("PATH", env::join_paths(all).unwrap_or(old));
        c.env("CARGO_BUILD_JOBS", jobs.to_string());
        c.env_remove("CARGO_TARGET_DIR"); // one folder for all builds
        c
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Target {
    pub name: String,
    /// lib, bin, test or example.
    pub kind: String,
    pub source: String,
    pub test: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Crate {
    pub name: String,
    /// Its folder, ending in a slash unless it is the project's.
    pub dir: String,
    pub edition: String,
    /// Crates of the project that its code uses, directly.
    pub uses: Vec<String>,
    pub targets: Vec<Target>,
}

/// A path from cargo or rustc as this program writes them. None: outside the project.
fn inside(root: &Path, path: &str) -> Option<String> {
    let mut whole = PathBuf::new();
    for part in root.join(path).components() {
        match part {
            Component::ParentDir => drop(whole.pop()),
            Component::CurDir => {}
            part => whole.push(part),
        }
    }
    Some(whole.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/"))
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn read_metadata(root: &Path, all: &Value) -> Result<Vec<Crate>, String> {
    let members: BTreeSet<String> = list(&all["workspace_members"]).map(text).collect();
    let mine = || list(&all["packages"]).filter(|p| members.contains(&text(&p["id"])));
    let names: BTreeMap<String, String> =
        mine().map(|p| (text(&p["id"]), text(&p["name"]))).collect();
    let mut crates = vec![];
    for p in mine() {
        let (id, name) = (text(&p["id"]), text(&p["name"]));
        let manifest = inside(root, &text(&p["manifest_path"]));
        let manifest = manifest.ok_or(format!("the crate {name} is outside the project"))?;
        let node = list(&all["resolve"]["nodes"]).find(|n| text(&n["id"]) == id);
        let node = node.ok_or(format!("cargo does not say what {name} uses"))?;
        let mut targets = vec![];
        for t in list(&p["targets"]) {
            let kind = text(&t["kind"][0]);
            let kind = match kind.as_str() {
                "lib" | "rlib" => "lib",
                "bin" | "test" | "example" | "bench" => &kind,
                // Their results can depend on anything
                other => return Err(format!("{name}: a {other} target is not understood here")),
            };
            let source = inside(root, &text(&t["src_path"]));
            targets.push(Target {
                name: text(&t["name"]),
                kind: kind.into(),
                source: source.ok_or(format!("{name}: a target outside the project"))?,
                test: t["test"] == true,
            });
        }
        crates.push(Crate {
            dir: manifest.strip_suffix("Cargo.toml").unwrap_or_default().into(),
            edition: text(&p["edition"]),
            uses: list(&node["deps"])
                .filter_map(|d| names.get(&text(&d["pkg"])).cloned())
                .collect(),
            targets,
            name,
        });
    }
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(crates)
}

/// The crates of the project. Cargo is asked only if a manifest changed, or a Rust file was
/// added or removed: files in some folders are targets by their name.
pub fn crates(folder: &Folder, rust: &Toolchain) -> Result<Vec<Crate>, String> {
    let mut key = Sha::new();
    key.piece(crate::plan::version());
    key.piece(rust.id);
    for f in &folder.files {
        let manifest = f.ends_with("Cargo.toml") || f == "Cargo.lock";
        if manifest || f.ends_with(".rs") {
            key.piece(f);
        }
        if manifest {
            key.piece(folder.id(f));
        }
    }
    let note = folder.root.join("target/checks").join(format!("crates-{}", hex(&key.end())));
    let known = fs::read(&note).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    if let Some(all) = known.filter(|all| all["whole"] == true) {
        return read_metadata(&folder.root, &all);
    }
    let mut cargo = rust.command("cargo", 1);
    cargo.args(["metadata", "--format-version", "1", "--offline"]).current_dir(&folder.root);
    let out = cargo.output().map_err(|e| format!("cargo: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let all: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let crates = read_metadata(&folder.root, &all)?;
    // only what is read above, and paths as cargo gave them
    let keep = json!({
        "whole": true,
        "workspace_members": all["workspace_members"],
        "packages": list(&all["packages"]).filter(|p| p["source"].is_null()).collect::<Vec<_>>(),
        "resolve": {"nodes": all["resolve"]["nodes"]},
    });
    let _ = fs::create_dir_all(note.parent().unwrap())
        .and_then(|()| fs::write(&note, keep.to_string()));
    Ok(crates)
}

/// Something that cargo built from a crate of the project.
#[derive(Clone, Debug)]
pub struct Built {
    pub dir: String,
    pub kind: String,
    pub name: String,
    /// Built to run its tests.
    pub test: bool,
    pub program: Option<PathBuf>,
    files: Vec<PathBuf>,
}

/// Reads a line that cargo writes with --message-format json. None: it is about something else.
pub fn built(root: &Path, line: &str) -> Option<Built> {
    let m = serde_json::from_str::<Value>(line).ok()?;
    if m["reason"] != "compiler-artifact" {
        return None;
    }
    let manifest = inside(root, &text(&m["manifest_path"]))?;
    let kind = text(&m["target"]["kind"][0]);
    Some(Built {
        dir: manifest.strip_suffix("Cargo.toml").unwrap_or_default().into(),
        kind: if kind == "rlib" { "lib".into() } else { kind },
        name: text(&m["target"]["name"]),
        test: m["profile"]["test"] == true,
        program: m["executable"].as_str().map(PathBuf::from),
        files: list(&m["filenames"]).map(|f| PathBuf::from(text(f))).collect(),
    })
}

/// The files and variables that rustc says it used, from its .d file.
fn read_uses(root: &Path, text: &str) -> (Vec<Result<String, String>>, Vec<String>) {
    let (mut files, mut variables) = (vec![], vec![]);
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("# env-dep:") {
            variables.push(v.split('=').next().unwrap_or("").to_string());
        } else if let Some(file) = line.strip_suffix(':').filter(|f| !f.is_empty()) {
            let file = file.replace("\\ ", " ");
            files.push(inside(root, &file).ok_or(file));
        }
    }
    (files, variables)
}

impl Built {
    /// Files of the project that rustc used for this. The keys of proofs are made before
    /// anything is built; this shows that they had everything in them.
    pub fn uses(&self, root: &Path) -> Result<Vec<String>, String> {
        let note = self.files.iter().chain(&self.program).find_map(|f| {
            let name = f.file_stem()?.to_string_lossy().into_owned();
            let name = if self.kind == "lib" && !self.test {
                name.strip_prefix("lib").unwrap_or(&name)
            } else {
                &name
            };
            // a program is copied out of deps/, and its note stays there
            let places = [format!("{name}.d"), format!("deps/{}.d", name.replace('-', "_"))];
            places.iter().find_map(|p| fs::read_to_string(f.with_file_name(p)).ok())
        });
        let note = note.ok_or(format!("rustc does not say what {} was built from", self.name))?;
        let (files, variables) = read_uses(root, &note);
        if files.is_empty() {
            return Err(format!("rustc names no files for {}", self.name));
        }
        if let Some(v) = variables.iter().find(|v| !v.starts_with("CARGO_")) {
            return Err(format!("{} is built with the variable {v}, which no key has", self.name));
        }
        let used: Result<Vec<String>, String> = files.into_iter().collect();
        used.map_err(|f| format!("{} is built from {f}, which is outside the project", self.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_rustc_used() {
        let text = "/p/target/a.d: src/lib.rs src/a\\ b.json\n\n/p/target/a.exe: src/lib.rs\n\n\
            src/lib.rs:\nsrc/a\\ b.json:\ncrates/x/src/../../../data.bin:\n../y.rs:\n\n# env-dep:CARGO_PKG_NAME=x\n\
            # env-dep:HOME\n";
        let (files, variables) = read_uses(Path::new("/p"), text);
        assert_eq!(files[..2], [Ok("src/lib.rs".to_string()), Ok("src/a b.json".to_string())]);
        assert_eq!(files[2..], [Ok("data.bin".to_string()), Err("../y.rs".to_string())]);
        assert_eq!(variables, ["CARGO_PKG_NAME", "HOME"]);
    }

    #[test]
    fn reads_what_was_built() {
        let line = json!({"reason": "compiler-artifact", "manifest_path": "/p/crates/x/Cargo.toml",
            "target": {"kind": ["bin"], "name": "x"}, "profile": {"test": true},
            "executable": "/p/target/debug/deps/x-1.exe", "filenames": ["/p/target/debug/deps/x-1.exe"]});
        let b = built(Path::new("/p"), &line.to_string()).unwrap();
        assert_eq!((&*b.dir, &*b.name, b.test), ("crates/x/", "x", true));
        let other = json!({"reason": "compiler-artifact", "manifest_path": "/else/Cargo.toml"});
        assert!(built(Path::new("/p"), &other.to_string()).is_none());
        assert!(built(Path::new("/p"), "noise").is_none());
    }

    #[test]
    fn unknown_kinds_of_targets_are_refused() {
        let all = |kind: &str| {
            json!({"workspace_members": ["i"], "resolve": {"nodes": [{"id": "i", "deps": []}]},
                "packages": [{"id": "i", "name": "x", "edition": "2024",
                    "manifest_path": "/p/x/Cargo.toml",
                    "targets": [{"kind": [kind], "name": "x", "src_path": "/p/x/a.rs"}]}]})
        };
        assert_eq!(read_metadata(Path::new("/p"), &all("lib")).unwrap()[0].dir, "x/");
        assert!(read_metadata(Path::new("/p"), &all("custom-build")).is_err());
        assert!(read_metadata(Path::new("/q"), &all("lib")).is_err());
    }
}
