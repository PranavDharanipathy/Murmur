//! Gets everything that Murmur needs, and prepares the graphics card.

use crate::download::{Download, part_of};
use crate::end::{Code, Result, SCHEMA, Stop, of_file};
use crate::files::{List, State, Wanted};
use crate::folders::{COMPILER, Folders, MODEL, Place, shown, without_names};
use crate::http::{System, Url, Web};
use crate::inflate::unpack;
use crate::made::{Lock, Made};
use crate::{doctor, itself, open, say, system};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufReader, IsTerminal};
use std::path::Path;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// Tells the person, or another program, what goes on.
pub struct Says {
    json: bool,
    /// A line on the screen that is written over again and again.
    moving: bool,
    last: Option<Instant>,
}

impl Says {
    pub fn new(json: bool) -> Says {
        Says { json, moving: !json && std::io::stderr().is_terminal(), last: None }
    }

    fn line(&mut self, text: &str) {
        self.end_line();
        say::err(text);
    }

    fn end_line(&mut self) {
        if self.moving && self.last.take().is_some() {
            say::err("");
        }
    }

    fn event(&self, what: &str, mut more: Value) {
        if self.json {
            more["schema"] = json!(SCHEMA);
            more["type"] = json!(what);
            say::out(say::json(&more));
        }
    }

    /// At most every half a second on a screen, and every 5 s for programs.
    fn progress(&mut self, name: &str, have: u64, all: u64) {
        let every = if self.moving { 500 } else { 5000 };
        if !(self.moving || self.json)
            || self.last.is_some_and(|l| l.elapsed() < Duration::from_millis(every)) && have < all
        {
            return;
        }
        self.last = Some(Instant::now());
        self.event("progress", json!({"file": name, "bytes": have, "of": all}));
        if self.moving {
            say::err_open(format!("\r  {name}: {} of {}   ", size(have), size(all)));
        }
    }
}

const TERMS: &str = "https://docs.nvidia.com/cuda/eula/";

/// Bytes for people, as shops count them.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} bytes"),
        1_000..1_000_000 => format!("{} kB", bytes.div_ceil(1000)),
        _ => format!("{} MB", (bytes + 500_000) / 1_000_000),
    }
}

/// Whether a person at the console says yes. Without one, `--yes` has to say it, and `next` tells
/// another program to ask the person first.
pub fn agrees(question: &str, yes: bool, command: &str, next: &str) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        let what = format!("{command} cannot ask for confirmation without a console: use --yes");
        return Err(Stop::new(Code::Arguments, what, next));
    }
    say::err_open(format!("{question} [y/N] "));
    let mut answer = String::new();
    let read = std::io::stdin().read_line(&mut answer);
    Ok(read.is_ok() && ["y", "yes"].contains(&answer.trim().to_lowercase().as_str()))
}

/// What is still to be fetched.
struct Need<'a> {
    model: Vec<&'a Wanted>,
    /// Whether NVIDIA's package is needed.
    compiler: bool,
}

/// Files that are there but not right may only be replaced if Murmur made them.
fn look<'a>(folders: &Folders, list: &'a List, made: &Made) -> Result<Need<'a>> {
    let wrong = |place: &Place, folder: &str, file: &Wanted| -> Result<bool> {
        let state = file.check(&place.at)?;
        if state == State::Wrong && !made.has(&format!("{folder}/{}", file.name)) {
            let path = shown(&place.at.join(&file.name));
            let what = format!(
                "{path} is not the file that Murmur needs there, and Murmur did not create it"
            );
            return Err(Stop::new(
                Code::Files,
                what,
                "move that file away, then run `murmur setup`",
            ));
        }
        Ok(state != State::Right)
    };
    // half of a file from an earlier try. Another program may use such a name too
    let foreign = |place: &Place, folder: &str, name: &str| -> Result<()> {
        let path = place.at.join(name);
        if std::fs::symlink_metadata(&path).is_ok() && !made.has(&format!("{folder}/{name}")) {
            let what = format!(
                "{} is not Murmur's file, but it has a name that Murmur needs",
                shown(&path)
            );
            return Err(Stop::new(
                Code::Files,
                what,
                "move that file away, then run `murmur setup`",
            ));
        }
        Ok(())
    };
    let mut need = Need { model: vec![], compiler: false };
    if folders.model.own {
        for file in &list.model {
            if wrong(&folders.model, MODEL, file)? {
                foreign(&folders.model, MODEL, &format!("{}.part", file.name))?;
                need.model.push(file);
            }
        }
    }
    if folders.compiler.own {
        for file in &list.compiler {
            need.compiler |= wrong(&folders.compiler, COMPILER, &file.file)?;
        }
        let package = package_name(list);
        let names = list.compiler.iter().map(|f| &*f.file.name).chain([package]);
        for name in names.filter(|_| need.compiler) {
            foreign(&folders.compiler, COMPILER, &format!("{name}.part"))?;
        }
        if need.compiler {
            foreign(&folders.compiler, COMPILER, package)?;
        }
    }
    Ok(need)
}

/// The name under which NVIDIA's package lies on the disk for a moment.
fn package_name(list: &List) -> &str {
    list.package.name.rsplit('/').next().unwrap_or_default()
}

pub fn run(yes: bool, json: bool) -> Result<()> {
    let folders = Folders::find()?;
    let mut says = Says::new(json);
    let done = files(&folders, &List::own(), &System, yes, &mut says)
        .and_then(|got| prepare(&folders, &mut says, got));
    says.end_line();
    done
}

/// The address that takes the place of all others, from the variable MURMUR_DOWNLOADS.
fn mirror(variable: Option<OsString>) -> Result<Option<String>> {
    let Some(text) = variable.filter(|v| !v.is_empty()) else { return Ok(None) };
    let read = text.to_str().ok_or("it contains characters that no address can have".to_string());
    let read = read.and_then(|t| Url::read(t).map(|_| t.trim_end_matches('/').to_string()));
    read.map(Some).map_err(|e| {
        let what =
            format!("MURMUR_DOWNLOADS is not a valid download address: {}", without_names(&e));
        Stop::new(Code::Arguments, what, "correct MURMUR_DOWNLOADS, or remove that variable")
    })
}

/// Whether anything was fetched, or None if the person said no.
fn files(
    folders: &Folders,
    list: &List,
    web: &dyn Web,
    yes: bool,
    says: &mut Says,
) -> Result<Option<bool>> {
    let mirror = mirror(std::env::var_os("MURMUR_DOWNLOADS"))?;
    // before anybody waits for a gigabyte
    let card = open::card()?;
    if !folders.model.own {
        open::model(folders, list)?;
    }
    let need = look(folders, list, &Made::read(&folders.home))?;
    if need.model.is_empty() && !need.compiler {
        return Ok(Some(false));
    }
    let left = |file: &Wanted, name: &str, place: &Place| {
        let part = place.at.join(format!("{name}.part"));
        file.size - std::fs::metadata(part).map_or(0, |m| m.len()).min(file.size)
    };
    let model: u64 = need.model.iter().map(|f| left(f, &f.name, &folders.model)).sum();
    let package = &list.package;
    let compiler =
        if need.compiler { left(package, package_name(list), &folders.compiler) } else { 0 };
    let base = mirror.as_ref().unwrap_or(&list.base);
    let address = match &mirror {
        Some(mirror) => format!("{mirror}/{}", package_name(list)),
        None => package.name.clone(),
    };
    says.line(&format!("Graphics card: {}\nMurmur needs to download:", card.name));
    if model > 0 {
        says.line(&format!(
            "  the speech model, {}, from {base}\n    by Cohere (Apache License 2.0), modified by \
             Murmur (CC BY-SA 4.0); see NOTICE.txt next to it",
            size(model)
        ));
    }
    if need.compiler {
        says.line(&format!(
            "  NVIDIA's kernel compiler, {}, from {address}\n    covered by NVIDIA's terms, which only \
             an adult may accept: {TERMS}",
            size(compiler)
        ));
    }
    says.line(&format!("The files will be stored in {}.", shown(&folders.home)));
    let names: Vec<&str> = need.model.iter().map(|f| &*f.name).collect();
    says.event(
        "plan",
        json!({
            "bytes": model + compiler, "model": names, "model_from": base,
            "compiler": need.compiler, "compiler_from": address,
            "compiler_terms": TERMS,
            "folder": folders.home.display().to_string(),
        }),
    );
    // the package and what is taken out of it are there together for a moment, and kernels follow
    let unpacked: u64 = list.compiler.iter().map(|f| f.file.size).sum();
    let room = model + if need.compiler { compiler + unpacked } else { 0 } + 20_000_000;
    if let Some(free) = system::free_space(&folders.home).filter(|free| *free < room) {
        let what = format!(
            "not enough disk space for {}: {} free, {} needed",
            shown(&folders.home),
            size(free),
            size(room)
        );
        let next = "free some disk space, or set MURMUR_HOME to a folder on another disk";
        return Err(Stop::new(Code::Unexpected, what, next));
    }
    let (question, next) = if need.compiler {
        (
            "Do you accept NVIDIA's terms and want to continue?",
            "ask the person whether they agree to the download and to NVIDIA's terms, then: \
             murmur setup --yes",
        )
    } else {
        ("Continue?", "ask the person whether they agree to the download, then: murmur setup --yes")
    };
    if !agrees(question, yes, "setup", next)? {
        return Ok(None);
    }
    let mut made = Made::begin(&folders.home)?;
    let _lock = lock(&folders.home, says)?;
    // another setup may have got them meanwhile
    made.names.extend(Made::read(&folders.home).names);
    let need = look(folders, list, &made)?;
    for file in need.model {
        let folder = made.folder(MODEL)?;
        fetch(web, &format!("{base}/{}", file.name), file, MODEL, &folder, &mut made, says)?;
    }
    if need.compiler {
        let folder = made.folder(COMPILER)?;
        let file = Wanted { name: package_name(list).into(), ..package.clone() };
        fetch(web, &address, &file, COMPILER, &folder, &mut made, says)?;
        take_out(list, &folder.join(&file.name), &folder, &mut made)?;
    }
    Ok(Some(true))
}

/// Waits for another setup, which then has done the work.
fn lock(home: &Path, says: &mut Says) -> Result<Lock> {
    let mut told = false;
    loop {
        if let Some(lock) = Lock::take(home)? {
            return Ok(lock);
        }
        if !std::mem::replace(&mut told, true) {
            says.line("Another `murmur setup` is running. Waiting for it to finish.");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn fetch(
    web: &dyn Web,
    address: &str,
    file: &Wanted,
    kind: &str,
    folder: &Path,
    made: &mut Made,
    says: &mut Says,
) -> Result<()> {
    // both names are noted before the files are there
    made.note(&format!("{kind}/{}.part", file.name))?;
    made.note(&format!("{kind}/{}", file.name))?;
    let says = std::cell::RefCell::new(says);
    let done = Download {
        web,
        progress: &mut |have| says.borrow_mut().progress(&file.name, have, file.size),
        trouble: &mut |why| {
            says.borrow_mut().line(&format!("  {why}"));
            says.borrow().event("trouble", json!({"file": file.name, "message": why}));
        },
        wait: &std::thread::sleep,
    }
    .get(address, file, folder);
    let says = says.into_inner();
    done?;
    says.end_line();
    if !says.moving {
        says.line(&format!("  {}: {}", file.name, size(file.size)));
    }
    says.event("file", json!({"file": file.name, "bytes": file.size}));
    Ok(())
}

/// Takes the compiler out of NVIDIA's package, which is then deleted.
fn take_out(list: &List, package: &Path, folder: &Path, made: &mut Made) -> Result<()> {
    for file in &list.compiler {
        let path = folder.join(&file.file.name);
        let aside = part_of(&path);
        made.note(&format!("{COMPILER}/{}.part", file.file.name))?;
        made.note(&format!("{COMPILER}/{}", file.file.name))?;
        let write = |e: &std::io::Error| of_file("writing", &aside, e);
        let mut zip =
            BufReader::new(File::open(package).map_err(|e| of_file("reading", package, &e))?);
        let mut to = File::create(&aside).map_err(|e| write(&e))?;
        unpack(&mut zip, &file.inside, &mut to).map_err(|e| {
            Stop::new(
                Code::Files,
                format!("NVIDIA's package cannot be unpacked: {e}"),
                "murmur setup",
            )
        })?;
        to.sync_all().map_err(|e| write(&e))?;
        drop(to);
        let there = Wanted { name: format!("{}.part", file.file.name), ..file.file.clone() };
        if there.check(folder)? != State::Right {
            let what = format!("{} in NVIDIA's package is not the expected file", there.name);
            return Err(Stop::new(Code::Files, what, "get the newest version of Murmur"));
        }
        std::fs::rename(&aside, &path).map_err(|e| of_file("renaming", &path, &e))?;
    }
    std::fs::remove_file(package).map_err(|e| of_file("deleting", package, &e))
}

/// Does work that may take a minute on a busy computer, and tells now and then that it goes on.
fn alive<T>(says: &mut Says, every: Duration, work: impl FnOnce() -> T) -> T {
    says.event("prepare", json!({"seconds": 0}));
    let (done, wait) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let began = Instant::now();
            while wait.recv_timeout(every) == Err(RecvTimeoutError::Timeout) {
                let seconds = began.elapsed().as_secs();
                says.line(&format!("  still preparing, {seconds} s so far"));
                says.event("prepare", json!({"seconds": seconds}));
            }
        });
        let result = work();
        drop(done); // wakes the other thread, which ends
        result
    })
}

/// Compiles the kernels and writes a short text with them.
fn prepare(folders: &Folders, says: &mut Says, got: Option<bool>) -> Result<()> {
    let Some(new) = got else {
        says.line("Nothing was downloaded.");
        return Err(Stop::new(Code::Unexpected, "Murmur is not set up", "murmur setup"));
    };
    if new {
        says.line("Preparing the graphics card. The first time, this can take a minute or longer.");
    }
    let began = Instant::now();
    alive(says, Duration::from_secs(10), || doctor::writes_right(folders))?;
    let took = began.elapsed().as_secs_f64();
    says.line(if new {
        "Murmur is ready. Try:"
    } else {
        "Everything is installed and working. Try:"
    });
    let murmur = itself::command();
    says.line(&format!("  {murmur} transcribe FILE\n  {murmur} dictate"));
    let took = (took * 10.0).round() / 10.0;
    says.event("done", json!({"downloaded": new, "prepare_seconds": took}));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Packed;
    use crate::made::tests::folder;
    use crate::sha;

    #[test]
    fn sizes_for_people() {
        let all = [5, 1_500, 912_147_606, 0].map(size);
        assert_eq!(all, ["5 bytes", "2 kB", "912 MB", "0 bytes"]);
    }

    fn wanted(name: &str, bytes: &[u8]) -> Wanted {
        Wanted { name: name.into(), size: bytes.len() as u64, sha: sha::hex(bytes) }
    }

    fn list() -> List {
        let small = b"aaaaaaaaaaaaaaaaaaaaaaaabc";
        let zip = include_bytes!("../data/test.zip");
        List {
            base: "https://a.com".into(),
            model: vec![wanted("one", b"1"), wanted("two", b"2")],
            package: wanted("https://b.com/c/test.zip", zip),
            compiler: vec![Packed { file: wanted("small", small), inside: "small.txt".into() }],
        }
    }

    #[test]
    fn only_murmurs_own_files_are_replaced() {
        let home = folder("look");
        let place = |name: &str| Place { at: home.join(name), own: true };
        let mut folders = Folders {
            home: home.to_path_buf(),
            model: place(MODEL),
            compiler: place(COMPILER),
            kernels: place("kernels"),
        };
        let list = list();
        let mut made = Made::begin(&home).unwrap();
        let count = |folders: &Folders, made: &Made| {
            look(folders, &list, made).map(|n| (n.model.len(), n.compiler)).map_err(|s| s.code)
        };
        assert_eq!(count(&folders, &made), Ok((2, true)));
        let model = made.folder(MODEL).unwrap();
        std::fs::write(model.join("one"), b"1").unwrap();
        assert_eq!(count(&folders, &made), Ok((1, true)));
        std::fs::write(model.join("two"), b"3").unwrap();
        assert_eq!(count(&folders, &made), Err(Code::Files)); // somebody else's
        made.note("model/two").unwrap();
        assert_eq!(count(&folders, &made), Ok((1, true)));
        // the same for what an earlier try left, or somebody else
        std::fs::create_dir(home.join(COMPILER)).unwrap();
        for name in ["model/two.part", "compiler/small.part", "compiler/test.zip.part"]
            .into_iter()
            .chain(["compiler/test.zip"])
        {
            std::fs::write(home.join(name), "x").unwrap();
            assert_eq!(count(&folders, &made), Err(Code::Files), "{name}");
            made.note(name).unwrap();
            assert_eq!(count(&folders, &made), Ok((1, true)), "{name}");
        }
        // folders that the person chose are never filled
        (folders.model.own, folders.compiler.own) = (false, false);
        assert_eq!(count(&folders, &made), Ok((0, false)));
    }

    #[test]
    fn long_work_shows_signs_of_life() {
        let mut says = Says { json: false, moving: false, last: None };
        assert_eq!(alive(&mut says, Duration::from_secs(3600), || 5), 5); // ends at once
    }

    #[test]
    fn a_mirror_is_checked_before_anything_else() {
        let of = |text: &str| mirror(Some(text.into())).map_err(|s| s.code);
        assert_eq!((mirror(None), of("")), (Ok(None), Ok(None)));
        assert_eq!(of("https://a.com/b/"), Ok(Some("https://a.com/b".into())));
        for wrong in ["a.com", "http://a.com", "https://", "C:/models", "https://a b"] {
            assert_eq!(of(wrong), Err(Code::Arguments), "{wrong}");
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let odd = OsString::from_wide(&[0x68, 0xd800]);
            assert_eq!(mirror(Some(odd)).unwrap_err().code, Code::Arguments);
        }
    }

    #[test]
    fn the_compiler_comes_out_of_its_package() {
        let home = folder("take out");
        let mut made = Made::begin(&home).unwrap();
        let place = made.folder(COMPILER).unwrap();
        let (mut list, package) = (list(), place.join("test.zip"));
        let zip = include_bytes!("../data/test.zip");
        std::fs::write(&package, zip).unwrap();
        take_out(&list, &package, &place, &mut made).unwrap();
        assert!(std::fs::read(place.join("small")).unwrap().ends_with(b"abc"));
        assert_eq!(std::fs::read_dir(&place).unwrap().count(), 1);
        assert!(made.has("compiler/small") && made.has("compiler/small.part"));
        // something else under that name never gets the name
        std::fs::remove_file(place.join("small")).unwrap();
        std::fs::write(&package, zip).unwrap();
        list.compiler[0].inside = "plain.txt".into();
        assert!(take_out(&list, &package, &place, &mut made).is_err());
        assert!(!place.join("small").exists());
    }
}
