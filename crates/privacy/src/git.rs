//! Asks git, and takes nothing for an answer that is not complete.
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::{str, thread};

use crate::settings::is_id;

/// Larger files block the push. GitHub takes none above a tenth of this.
const LARGEST: usize = 1 << 30;

#[derive(Clone)]
pub struct Git {
    dir: PathBuf,
    /// The git folder that all work trees share
    pub common: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    File,
    /// Its id is a commit of another project
    Submodule,
    /// Only kept if nothing in it is listed, such as an empty one: its name shows nowhere else
    Folder,
}

/// One entry that a commit adds or changes
pub struct Change {
    pub id: String,
    pub kind: Kind,
    pub path: Vec<u8>,
}

/// No settings of the project or the user may hide a change from the check.
const SHOW_ALL: [&str; 5] = ["-r", "-t", "-z", "--no-renames", "--ignore-submodules=none"];

impl Git {
    pub fn open(dir: &Path) -> Result<Git, String> {
        let mut git = Git { dir: dir.into(), common: PathBuf::new() };
        let common = git.text(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        git.common = common.trim_end_matches(['\r', '\n']).into();
        Ok(git)
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.dir).args(args).stdin(Stdio::null()).stdout(Stdio::piped());
        // What is pushed counts: no stand-ins for objects, and nothing fetched on the way
        command.env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_NO_LAZY_FETCH", "1");
        command.env_remove("GIT_GRAFT_FILE");
        command
    }

    /// All that git prints, if it ends well
    pub fn run(&self, args: &[&str], input: &str) -> Result<Vec<u8>, String> {
        let mut child = self.start(args)?;
        let feeder = feed(&mut child, input.to_string());
        let mut output = Vec::new();
        let read = child.stdout.take().expect("piped").read_to_end(&mut output);
        end(child, feeder, args[0])?;
        read.map_err(|e| format!("git {} can't be read: {e}", args[0]))?;
        Ok(output)
    }

    pub fn text(&self, args: &[&str]) -> Result<String, String> {
        String::from_utf8(self.run(args, "")?).map_err(|_| format!("git {}: odd text", args[0]))
    }

    fn start(&self, args: &[&str]) -> Result<Child, String> {
        let mut command = self.command(args);
        command.stdin(Stdio::piped());
        command.spawn().map_err(|e| format!("git can't be started: {e}"))
    }

    pub fn commits(&self, args: &[&str], input: &str) -> Result<Vec<String>, String> {
        let output = self.run(&[&["rev-list"], args].concat(), input)?;
        let lines = output.split(|b| *b == b'\n').filter(|line| !line.is_empty());
        lines.map(id).collect()
    }

    /// What each commit changes against each of its parents. Commits without changes are left out.
    pub fn changes(&self, commits: &[String]) -> Result<Vec<(String, Vec<Change>)>, String> {
        let input: String = commits.iter().map(|c| format!("{c}\n")).collect();
        let args = [&["diff-tree", "--stdin", "--root", "-m"], &SHOW_ALL[..]].concat();
        parse_changes(&self.run(&args, &input)?)
    }

    /// What is staged, against a commit or tree
    pub fn staged(&self, against: &str) -> Result<Vec<Change>, String> {
        let args = [&["diff-index", "--cached"], &SHOW_ALL[..], &[against, "--"]].concat();
        // as if it were the only commit of `git diff-tree`
        let mut output = format!("{against}\0").into_bytes();
        output.extend(self.run(&args, "")?);
        Ok(parse_changes(&output)?.into_iter().flat_map(|(_, changes)| changes).collect())
    }

    /// Hands over the content of each object, in this order.
    pub fn read(
        &self,
        objects: &[(&str, &str)],
        each: impl FnMut(usize, &[u8]),
    ) -> Result<(), String> {
        let mut reading = self.start_reading(objects)?;
        let read = reading.objects(objects, each);
        end(reading.child, reading.feeder, "cat-file")?;
        read
    }

    pub fn start_reading(&self, objects: &[(&str, &str)]) -> Result<Reading, String> {
        let mut child = self.start(&["cat-file", "--batch", "--buffer"])?;
        let input = objects.iter().map(|(id, _)| format!("{id}\n")).collect();
        let feeder = feed(&mut child, input);
        Ok(Reading { child, feeder })
    }

    /// The type and content of an object, or None if git does not have it
    pub fn object(&self, id: &str) -> Result<Option<(String, Vec<u8>)>, String> {
        let output = self.run(&["cat-file", "--batch"], &format!("{id}\n"))?;
        if output == format!("{id} missing\n").as_bytes() {
            return Ok(None);
        }
        let line = output.split(|b| *b == b'\n').next().unwrap_or_default();
        let kind = str::from_utf8(line).ok().and_then(|l| l.split(' ').nth(1));
        let kind = kind.ok_or("git cat-file: odd answer")?.to_string();
        let mut content = Vec::new();
        read_objects(&mut &output[..], &[(id, &kind)], |_, c| content = c.to_vec())?;
        Ok(Some((kind, content)))
    }
}

pub struct Reading {
    pub child: Child,
    feeder: thread::JoinHandle<()>,
}

impl Reading {
    pub fn objects(
        &mut self,
        objects: &[(&str, &str)],
        each: impl FnMut(usize, &[u8]),
    ) -> Result<(), String> {
        let output = self.child.stdout.take().expect("piped");
        read_objects(&mut BufReader::with_capacity(1 << 16, output), objects, each)
    }
}

/// Writing from a thread of its own, because git may stop reading until its output is read
fn feed(child: &mut Child, input: String) -> thread::JoinHandle<()> {
    let mut pipe = child.stdin.take().expect("piped");
    // If git stops early, its answers or its end show it
    thread::spawn(move || _ = pipe.write_all(input.as_bytes()))
}

fn end(mut child: Child, feeder: thread::JoinHandle<()>, what: &str) -> Result<(), String> {
    // closes the pipe, so that git ends even if not everything was read
    drop(child.stdout.take());
    let status = child.wait().map_err(|e| format!("git {what} got lost: {e}"))?;
    feeder.join().map_err(|_| format!("git {what} could not be asked"))?;
    if status.success() { Ok(()) } else { Err(format!("git {what} failed ({status})")) }
}

fn id(bytes: &[u8]) -> Result<String, String> {
    let id = str::from_utf8(bytes).ok().filter(|id| is_id(id));
    id.map(str::to_string).ok_or("git gave something else than an id".into())
}

pub fn parse_changes(output: &[u8]) -> Result<Vec<(String, Vec<Change>)>, String> {
    let mut all: Vec<(String, Vec<Change>)> = Vec::new();
    // for each of them the folders in which something is listed, even if it was deleted
    let mut used: Vec<HashSet<&[u8]>> = Vec::new();
    let Some(output) = output.strip_suffix(b"\0") else {
        let done = output.is_empty();
        return if done { Ok(all) } else { Err("git diff-tree ended too early".into()) };
    };
    let mut parts = output.split(|b| *b == 0);
    while let Some(part) = parts.next() {
        let Some(entry) = part.strip_prefix(b":") else {
            all.push((id(part)?, Vec::new()));
            used.push(HashSet::new());
            continue;
        };
        // old mode, new mode, old id, new id, what happened
        let fields: Vec<&[u8]> = entry.split(|b| *b == b' ').collect();
        let (Some((_, changes)), Some(used), [_, mode, _, new, _], Some(path)) =
            (all.last_mut(), used.last_mut(), &fields[..], parts.next())
        else {
            return Err("git diff-tree gave an odd answer".into());
        };
        let slashes = path.iter().enumerate().filter(|(_, b)| **b == b'/');
        used.extend(slashes.map(|(i, _)| &path[..i]));
        let kind = match *mode {
            b"160000" => Kind::Submodule,
            b"040000" => Kind::Folder,
            _ => Kind::File,
        };
        let id = id(new)?;
        if id.bytes().any(|b| b != b'0') {
            changes.push(Change { id, kind, path: path.to_vec() });
        }
    }
    for ((_, changes), used) in all.iter_mut().zip(&used) {
        changes.retain(|c| c.kind != Kind::Folder || !used.contains(&c.path[..]));
    }
    Ok(all)
}

/// Reads the answers of `git cat-file --batch`: for each object a line `ID TYPE SIZE`, the
/// content and a line end, and nothing after the last one.
pub fn read_objects(
    output: &mut impl BufRead,
    objects: &[(&str, &str)],
    mut each: impl FnMut(usize, &[u8]),
) -> Result<(), String> {
    let mut line = Vec::new();
    let mut content = Vec::new();
    for (i, (id, kind)) in objects.iter().enumerate() {
        let short = &id[..7];
        let failed = |e| format!("{kind} {short} can't be read: {e}");
        line.clear();
        output.read_until(b'\n', &mut line).map_err(failed)?;
        let size = str::from_utf8(&line).ok().and_then(|l| {
            l.strip_suffix('\n')?.strip_prefix(&format!("{id} {kind} "))?.parse().ok()
        });
        let size: usize = size.ok_or(format!("{kind} {short} is missing or damaged"))?;
        if size > LARGEST {
            return Err(format!("{kind} {short} is too large to check"));
        }
        content.clear();
        let whole = output.take(size as u64 + 1).read_to_end(&mut content).map_err(failed)?;
        if whole != size + 1 || content.pop() != Some(b'\n') {
            return Err(format!("{kind} {short} ends too early"));
        }
        each(i, &content);
    }
    match output.fill_buf() {
        Ok([]) => Ok(()),
        _ => Err("git cat-file gave more than was asked".into()),
    }
}

/// How git shows a path: in quotes if it holds anything unusual
pub fn quoted(path: &[u8]) -> String {
    let mut text = String::new();
    for &b in path {
        match b {
            b'"' | b'\\' => text.extend(['\\', b as char]),
            b' '..=b'~' => text.push(b as char),
            7..=13 => text.extend(['\\', b"abtnvfr"[b as usize - 7] as char]),
            _ => text += &format!("\\{b:03o}"),
        }
    }
    if text.as_bytes() == path { text } else { format!("\"{text}\"") }
}
