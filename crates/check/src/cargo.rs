//! What cargo and rustc know: the toolchain, the crates with their tests, the programs that were
//! built, and which files went into them.

use crate::process::command;
use crate::sha::{Id, Sha, hex};
use crate::tree::{Folder, stamp};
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

fn output(program: &Path, args: &[&str], root: &Path) -> Result<String, String> {
    let out = command(program).args(args).current_dir(root).output();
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
        // Those of the user, and the project's own; `plan::above` refuses any between them
        let own = [".cargo/config.toml", ".cargo/config"].map(|n| root.join(n));
        let user = ["config.toml", "config"].map(|n| cargo.join(n));
        let configs: Vec<Vec<u8>> = own.into_iter().chain(user).map(read).collect();
        for dir in root.ancestors() {
            // where it is counts, because rustup's own settings can name folders
            choice.piece(dir.as_os_str().as_encoded_bytes());
            choice.piece(read(dir.join("rust-toolchain")));
            choice.piece(read(dir.join("rust-toolchain.toml")));
        }
        let stamp = |bin: &Path| Some(format!("{:?}", stamp(&bin.join("rustc.exe"))?));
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
        configs.iter().for_each(|c| id.piece(c));
        Ok(Toolchain { bin, id: id.end() })
    }

    pub fn has(&self, program: &str) -> bool {
        ["cargo", "rustc", "rustfmt"].contains(&program)
    }

    /// One of its programs, which finds the others without rustup's help.
    pub fn command(&self, program: &str, jobs: usize) -> Command {
        let mut c = command(self.bin.join(format!("{program}.exe")));
        let old = env::var_os("PATH").unwrap_or_default();
        let all = [self.bin.clone()].into_iter().chain(env::split_paths(&old));
        c.env("PATH", env::join_paths(all).unwrap_or(old));
        c.env("CARGO_BUILD_JOBS", jobs.to_string());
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
    if inside(root, &text(&all["workspace_root"])).as_deref() != Some("") {
        return Err("the project is part of a workspace in a folder above it".into());
    }
    // The files of such a crate would be in no key
    let foreign = |p: &&Value| p["source"].is_null() && !members.contains(&text(&p["id"]));
    if let Some(p) = list(&all["packages"]).find(foreign) {
        return Err(format!("{} is used by its path, but is not in the workspace", p["name"]));
    }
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
                // Its files are in the crate's keys. Nothing here sees what else it reads, so it
                // may only use files of its own crate
                "custom-build" => continue,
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
        "workspace_root": all["workspace_root"],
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
            // libraries, and all that is only looked at and not built
            let is_library = f.extension().is_some_and(|e| e == "rlib" || e == "rmeta");
            let name = name.strip_prefix("lib").filter(|_| is_library).unwrap_or(&name);
            // a program is copied out of deps/, and its note stays there
            let plain = name.replace('-', "_");
            // a build script lies in a folder that ends with the number of its note
            let folder = f.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
            let number = folder.rsplit('-').next().unwrap_or_default();
            let places =
                [format!("{name}.d"), format!("deps/{plain}.d"), format!("{plain}-{number}.d")];
            places.iter().find_map(|p| fs::read_to_string(f.with_file_name(p)).ok())
        });
        let note = note.ok_or(format!("rustc does not say what {} was built from", self.name))?;
        let (files, variables) = read_uses(root, &note);
        if files.is_empty() {
            return Err(format!("rustc names no files for {}", self.name));
        }
        // Cargo's come from the manifests. Clippy's are its arguments, which are in the key, and a
        // folder that nobody can set, because checks see only known variables
        let known = |v: &String| {
            v.starts_with("CARGO_") || ["CLIPPY_ARGS", "CLIPPY_CONF_DIR"].contains(&v.as_str())
        };
        if let Some(v) = variables.iter().find(|v| !known(v)) {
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
            json!({"workspace_members": ["i"], "workspace_root": "/p", "resolve": {"nodes": [{"id": "i", "deps": []}]},
                "packages": [{"id": "i", "name": "x", "edition": "2024",
                    "manifest_path": "/p/x/Cargo.toml",
                    "targets": [{"kind": [kind], "name": "x", "src_path": "/p/x/a.rs"}]}]})
        };
        assert_eq!(read_metadata(Path::new("/p"), &all("lib")).unwrap()[0].dir, "x/");
        assert!(read_metadata(Path::new("/p"), &all("proc-macro")).is_err());
        // a build script is no target of its own, but part of its crate
        assert!(
            read_metadata(Path::new("/p"), &all("custom-build")).unwrap()[0].targets.is_empty()
        );
        assert!(read_metadata(Path::new("/q"), &all("lib")).is_err());
        let mut foreign = all("lib");
        let other = json!({"id": "j", "name": "y", "source": null});
        foreign["packages"].as_array_mut().unwrap().push(other);
        assert!(read_metadata(Path::new("/p"), &foreign).unwrap_err().contains("by its path"));
    }
}
