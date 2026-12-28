//! The text of sound files.

use crate::cut::{Cutter, Piece, RATE, Rules, quietest};
use crate::end::{Code, Result, SCHEMA, Stop, of_file};
use crate::files::List;
use crate::folders::{Folders, shown_file};
use crate::sound::{self, Sound};
use crate::system::{Unfinished, unfinished, unfinished_has_text};
use crate::{open, say};
use live::hear::Detector;
use live::texts::{read_names, read_text, stuck};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;
use std::time::Instant;

pub struct Options {
    pub files: Vec<PathBuf>,
    pub json: bool,
    pub output: Option<PathBuf>,
    pub names: Option<PathBuf>,
}

/// A piece of the text and its time in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Writes the text of a piece of sound. False: the text has no end.
pub type Hears<'a> = dyn FnMut(&[f32]) -> std::result::Result<(String, bool), String> + 'a;

enum Message {
    Piece(Piece),
    /// Samples, and something to know about the file.
    End(usize, Option<String>),
    Failed(Stop),
}

pub struct Done {
    pub seconds: f64,
    pub note: Option<String>,
}

/// Reads a file on another thread, writes the text on this one, and gives it out bit by bit.
pub fn transcribe(
    path: &Path,
    rules: &Rules,
    hears: &mut Hears,
    each: &mut dyn FnMut(Segment) -> Result<()>,
) -> Result<Done> {
    let (send, pieces) = sync_channel(8);
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let read = || -> Result<Message> {
                let mut detector = Detector::open().map_err(Stop::odd)?;
                let mut cutter = Cutter::new(rules.clone(), |b: &[f32]| detector.speech(b));
                let mut sound = Sound::open(path)?;
                let (mut part, mut out, mut samples) = (vec![], vec![], 0);
                loop {
                    let more = sound.next(&mut part)?;
                    samples += part.len();
                    cutter.put(&part, &mut out);
                    part.clear();
                    if !more {
                        cutter.end(&mut out);
                    }
                    for piece in out.drain(..) {
                        if send.send(Message::Piece(piece)).is_err() {
                            return Ok(Message::End(samples, None)); // nobody listens any more
                        }
                    }
                    if !more {
                        return Ok(Message::End(samples, sound.note()));
                    }
                }
            };
            let _ = send.send(read().unwrap_or_else(Message::Failed));
        });
        // The receiver goes when this ends, also early; then the other thread ends too
        let pieces = pieces;
        loop {
            match pieces.recv() {
                Ok(Message::Piece(piece)) => {
                    for segment in write(piece, hears)? {
                        each(segment)?;
                    }
                }
                Ok(Message::End(0, _)) => {
                    let what = format!("{} has no sound in it", shown_file(path));
                    return Err(Stop::new(Code::Sound, what, "check the file in a media player"));
                }
                Ok(Message::End(samples, note)) => {
                    return Ok(Done { seconds: samples as f64 / RATE as f64, note });
                }
                Ok(Message::Failed(stop)) => return Err(stop),
                Err(_) => {
                    return Err(Stop::odd(format!(
                        "reading {} stopped unexpectedly",
                        shown_file(path)
                    )));
                }
            }
        }
    })
}

/// The text of a piece. If the model gets lost in it, it hears both halves on their own.
fn write(piece: Piece, hears: &mut Hears) -> Result<Vec<Segment>> {
    const SHORTEST: usize = 2 * RATE;
    let failed =
        |e| Stop::new(Code::Unexpected, format!("writing the text failed: {e}"), "murmur doctor");
    let (text, whole) = hears(&piece.sound).map_err(failed)?;
    if (whole && !stuck(&text)) || piece.sound.len() < SHORTEST {
        let (start, end) = (piece.from as f64 / RATE as f64, piece.to as f64 / RATE as f64);
        let text = text.trim().to_string();
        return Ok(if text.is_empty() { vec![] } else { vec![Segment { start, end, text }] });
    }
    let (count, long) = (piece.sound.len(), piece.to - piece.from);
    let at = quietest(&piece.sound, count / 3, count * 2 / 3);
    // the piece has a little more sound than its times say
    let middle = piece.from + (at * long / count).clamp(1, long.max(2) - 1);
    let (a, b) = piece.sound.split_at(at);
    let mut out = write(Piece { from: piece.from, to: middle, sound: a.to_vec() }, hears)?;
    out.extend(write(Piece { from: middle, to: piece.to, sound: b.to_vec() }, hears)?);
    Ok(out)
}

/// Where the text goes: the screen, or a file that gets its name when it is complete.
struct Output {
    to: Box<dyn Write>,
    /// Where the text is until then, and its name.
    file: Option<(PathBuf, PathBuf)>,
    /// Whether a text is in it, which must not be lost.
    worth: bool,
    /// Whether at least one sound file was read to its end.
    done: bool,
    /// Whether one broke off after a part of its text was written.
    partial: bool,
}

/// Whether this is no file on a disk but a device, such as NUL, which knows no other names.
fn is_device(path: &Path) -> bool {
    if cfg!(windows) {
        let whole = std::path::absolute(path).unwrap_or_default();
        // \\.\C:\a.txt is a file, only written in an unusual way
        let is_disk = |rest: &str| rest.chars().nth(1) == Some(':');
        whole.to_string_lossy().strip_prefix(r"\\.\").is_some_and(|rest| !is_disk(rest))
    } else {
        std::fs::metadata(path).is_ok_and(|m| !m.is_file() && !m.is_dir())
    }
}

/// Whether a file could be replaced now. Not after an hour of work.
fn replaceable(file: &Path) -> std::result::Result<(), &'static str> {
    let Ok(about) = std::fs::metadata(file) else { return Ok(()) };
    if about.permissions().readonly() {
        return Err("it is write-protected");
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x1_0000;
        const IN_USE: i32 = 32;
        let open = std::fs::OpenOptions::new().access_mode(DELETE).open(file);
        if let Err(e) = open {
            return Err(match e.raw_os_error() {
                Some(IN_USE) => "another program has it open",
                _ => "Windows does not allow it",
            });
        }
    }
    Ok(())
}

impl Output {
    /// `json`: whether troubles are also told as JSON.
    fn open(file: Option<&Path>, json: bool) -> Result<Output> {
        let new = |to, file| Output { to, file, worth: false, done: false, partial: false };
        let Some(file) = file else {
            return Ok(new(Box::new(live::system::Output), None));
        };
        let cannot = |path: &Path, why: &dyn std::fmt::Display| {
            let what = format!("cannot write {}: {why}", shown_file(path));
            Stop::new(Code::Arguments, what, "choose another file with --output")
        };
        if is_device(file) {
            let to = std::fs::OpenOptions::new().write(true).open(file);
            let to = Box::new(to.map_err(|e| cannot(file, &e))?);
            return Ok(new(to, None));
        }
        replaceable(file).map_err(|why| cannot(file, &why))?;
        let mut aside = file.as_os_str().to_os_string();
        aside.push(format!(".{}.part", std::process::id()));
        let aside = PathBuf::from(aside);
        let to = std::fs::File::create_new(&aside).map_err(|e| cannot(&aside, &e))?;
        unfinished(Some(Unfinished { path: aside.clone(), worth: false, json }));
        Ok(new(Box::new(to), Some((aside, file.into()))))
    }

    fn line(&mut self, line: &str) -> Result<()> {
        // a reader that closes early, such as `more`, is not a mistake of ours, but there is
        // nothing left to do
        let write =
            self.to.write_all(format!("{line}\n").as_bytes()).and_then(|()| self.to.flush());
        write.map_err(|e| match &self.file {
            Some((_, file)) => of_file("writing", file, &e),
            None => Stop::odd(format!("the program reading the output has closed: {e}")),
        })
    }

    /// A line with what somebody said.
    fn text(&mut self, line: &str) -> Result<()> {
        self.line(line)?;
        if !std::mem::replace(&mut self.worth, true) && self.file.is_some() {
            unfinished_has_text();
        }
        Ok(())
    }

    /// Gives the file its name.
    fn end(mut self) -> Result<()> {
        self.to = Box::new(std::io::sink()); // closes the file
        let Some((aside, file)) = self.file.take() else { return Ok(()) };
        unfinished(None); // from here on nothing deletes the text
        // a search or virus scanner may look into the file for a moment
        for wait in [50, 200, 750] {
            if std::fs::rename(&aside, &file).is_ok() {
                return Ok(());
            }
            if !aside.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(wait));
        }
        std::fs::rename(&aside, &file).map_err(|e| {
            if !aside.exists() {
                let what = format!("the text is lost: {} no longer exists", shown_file(&aside));
                return Stop::new(Code::Unexpected, what, "run the same command again");
            }
            let why = replaceable(&file).err().map_or(e.to_string(), String::from);
            let file = shown_file(&file);
            let what = format!("the text is complete, but {file} cannot be replaced: {why}");
            let stop = Stop::new(Code::Unexpected, what, "rename the kept file");
            Stop { kept: std::path::absolute(&aside).ok(), ..stop }
        })
    }

    /// Something broke off. The text that was written by then stays, but it does not get the name:
    /// a part of a text must not take the place of an older file unseen.
    fn broken(mut self, stop: Stop) -> Stop {
        if !self.worth {
            return stop;
        }
        self.to = Box::new(std::io::sink());
        let Some((aside, _)) = self.file.take() else { return stop };
        unfinished(None);
        if !aside.exists() {
            let what = format!(
                "{}. {} no longer exists, so the text is lost",
                stop.what,
                shown_file(&aside)
            );
            return Stop { what, ..stop };
        }
        let what = format!("{}. The text written so far was kept", stop.what);
        Stop { what, kept: std::path::absolute(&aside).ok(), ..stop }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some((aside, _)) = &self.file {
            self.to = Box::new(std::io::sink());
            let _ = std::fs::remove_file(aside);
            unfinished(None);
        }
    }
}

pub type Names = Vec<(String, Vec<String>)>;

/// The expected names, each with how it is said.
pub fn names(file: Option<&Path>) -> Result<Names> {
    let Some(file) = file else { return Ok(vec![]) };
    let text = read_text(file).map_err(|e| {
        let what = format!("cannot read the names in {}: {e}", shown_file(file));
        let next = if file.exists() {
            "save it as plain text in UTF-8, with a name on each line"
        } else {
            "use the full path, in quotation marks if it contains spaces"
        };
        Stop::new(Code::Arguments, what, next)
    })?;
    let (names, said) = read_names(&text);
    let ways = |n: &String| said.iter().find(|s| s.0 == *n).map(|s| s.1.clone());
    Ok(names.into_iter().map(|n| (ways(&n).unwrap_or_default(), n)).map(|(w, n)| (n, w)).collect())
}

/// Writes the text of every file. A file that cannot be read does not stop the others; then the
/// first trouble comes back at the end.
pub fn run(options: &Options) -> Result<()> {
    let names = names(options.names.as_deref())?;
    let files = &sound::all_named(&options.files);
    let same = |a: &Path, b: &Path| {
        std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
    };
    if let Some(output) = &options.output {
        if files.iter().chain(&options.names).any(|f| same(f, output)) {
            return Err(Stop::arguments(
                "--output would replace a file that Murmur has to read",
                "transcribe",
            ));
        }
        if output.is_dir() {
            return Err(Stop::arguments("--output is a folder, not a file", "transcribe"));
        }
    }
    let mut output = Output::open(options.output.as_deref(), options.json)?;
    match write_all(options, files, &names, &mut output) {
        Ok(None) => output.end(),
        // if nothing at all came out, an older file with this name stays
        Ok(Some(stop)) if !output.done && !output.partial => Err(stop),
        Ok(Some(stop)) if output.partial => Err(output.broken(stop)),
        Ok(Some(stop)) => output.end().and(Err(stop)),
        Err(stop) => Err(output.broken(stop)),
    }
}

/// Returns the first trouble with a file.
fn write_all(
    options: &Options,
    files: &[PathBuf],
    names: &Names,
    output: &mut Output,
) -> Result<Option<Stop>> {
    let several = files.len() > 1;
    let mut trouble: Option<Stop> = None;
    // wrong names are told at once, not after the model is loaded
    let mut readable = vec![];
    for path in files {
        match Sound::open(path) {
            Ok(_) => readable.push(path),
            Err(stop) => tell(options.json, several, output, path, stop, &mut trouble)?,
        }
    }
    if !readable.is_empty() {
        let mut murmur = open::murmur(&Folders::find()?, &List::own(), names, false)?;
        for (i, path) in readable.into_iter().enumerate() {
            if i > 0 && !options.json {
                output.line("")?;
            }
            let began = Instant::now();
            let (mut count, mut texts) = (0, vec![]);
            let file = path.display().to_string();
            let done = transcribe(path, &Rules::default(), &mut |s| murmur.phrase(s), &mut |s| {
                count += 1;
                if !options.json {
                    return output.text(&s.text);
                }
                let line = json!({
                    "schema": SCHEMA, "type": "segment", "file": file,
                    "start": round(s.start), "end": round(s.end), "text": s.text,
                });
                texts.push(s.text);
                output.text(&say::json(&line))
            });
            match done {
                Ok(done) => {
                    if let Some(note) = done.note {
                        say::err(format!("note:  {note}"));
                    }
                    if options.json {
                        let line = json!({
                            "schema": SCHEMA, "type": "file", "file": file,
                            "seconds": round(done.seconds), "segments": count,
                            "text": texts.join(" "),
                            "took_seconds": round(began.elapsed().as_secs_f64()),
                        });
                        output.line(&say::json(&line))?;
                    } else if count == 0 {
                        say::err(format!("note:  no speech found in {}", shown_file(path)));
                    }
                    output.done = true;
                }
                Err(stop) if stop.code == Code::Sound => {
                    output.partial |= count > 0;
                    tell(options.json, several, output, path, stop, &mut trouble)?;
                }
                Err(stop) => return Err(stop),
            }
        }
    }
    Ok(trouble)
}

/// A file that cannot be read. With several files the text of the others goes on.
fn tell(
    json: bool,
    several: bool,
    output: &mut Output,
    path: &Path,
    stop: Stop,
    trouble: &mut Option<Stop>,
) -> Result<()> {
    if several {
        say::err(&stop);
        if json {
            let mut line = stop.json();
            line["file"] = json!(path.display().to_string());
            output.line(&say::json(&line))?;
        }
        let what = format!("not all files could be read. The first problem: {}", stop.what);
        trouble.get_or_insert(Stop { what, ..stop });
    } else {
        *trouble = Some(stop);
    }
    Ok(())
}

fn round(seconds: f64) -> f64 {
    (seconds * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::tests::folder;

    /// Speech that the detector knows: the built-in recording.
    fn speech() -> Vec<u8> {
        crate::doctor::RECORDING.to_vec()
    }

    #[test]
    fn a_file_becomes_segments_with_times() {
        let folder = folder("transcribe");
        let path = folder.join("a.wav");
        std::fs::write(&path, speech()).unwrap();
        let (mut got, mut heard) = (vec![], 0);
        let mut hears = |s: &[f32]| {
            heard += s.len();
            Ok((format!(" {} ", s.len()), true))
        };
        let mut each = |s| {
            got.push(s);
            Ok(())
        };
        let done = transcribe(&path, &Rules::default(), &mut hears, &mut each).unwrap();
        assert_eq!(done.seconds, 11.0);
        assert!(!got.is_empty() && heard > 7 * RATE && heard <= 11 * RATE + 512);
        assert!(got.iter().all(|s| s.start < s.end && s.end <= 11.0 && s.text == s.text.trim()));
        assert!(got.windows(2).all(|w| w[0].end <= w[1].start));
        // the first word comes after a third of a second
        assert!((0.1..0.6).contains(&got[0].start), "{}", got[0].start);
        // an error on either side ends both
        let mut fails = |_: &[f32]| Err("broken".to_string());
        assert!(transcribe(&path, &Rules::default(), &mut fails, &mut |_| Ok(())).is_err());
        std::fs::write(&path, &speech()[..44]).unwrap();
        let none = transcribe(&path, &Rules::default(), &mut fails, &mut |_| Ok(()));
        assert_eq!(none.err().unwrap().code, Code::Sound);
    }

    #[test]
    fn a_text_without_end_is_written_in_halves() {
        let piece = Piece { from: 1000, to: 1000 + 8 * RATE, sound: vec![0.1; 8 * RATE] };
        let mut asked = vec![];
        let segments = write(piece, &mut |s| {
            asked.push(s.len());
            Ok(match s.len() {
                n if n > 6 * RATE => ("a".into(), false),
                _ => ("b".into(), true),
            })
        });
        let segments = segments.unwrap();
        assert_eq!((asked.len(), segments.len()), (3, 2));
        assert_eq!(asked[1] + asked[2], 8 * RATE);
        assert_eq!(segments[0].end, segments[1].start);
        // a loop that stays does not go on for ever
        let piece = Piece { from: 0, to: 8 * RATE, sound: vec![0.1; 8 * RATE] };
        let all = write(piece, &mut |_| Ok(("no no no no no".into(), true))).unwrap();
        assert!(all.len() <= 8 && all.windows(2).all(|w| w[0].start < w[0].end));
    }

    #[test]
    fn an_output_file_is_whole_or_not_there() {
        let folder = folder("output");
        let file = folder.join("text.txt");
        let mut output = Output::open(Some(&file), false).unwrap();
        output.line("one").unwrap();
        assert!(!file.exists());
        drop(output);
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 0);
        for text in ["one", "two"] {
            let mut output = Output::open(Some(&file), false).unwrap();
            output.line(text).unwrap();
            output.end().unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{text}\n"));
        }
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 1);
        assert_eq!(
            Output::open(Some(&folder.join("no/x")), false).err().unwrap().code,
            Code::Arguments
        );
        // work that was done before something broke is not thrown away
        for (worth, left) in [(false, 1), (true, 2)] {
            let mut output = Output::open(Some(&file), false).unwrap();
            output.line("three").unwrap();
            output.worth = worth;
            let stop = output.broken(Stop::odd("broken"));
            assert_eq!(stop.to_string().contains("\nkept:  "), worth, "{stop}");
            assert_eq!(stop.json()["kept"].is_string(), worth);
            assert!(stop.kept.is_none_or(|k| k.is_absolute() && k.exists()));
            assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), left);
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
    }

    #[cfg(windows)]
    #[test]
    fn a_text_that_cannot_get_its_name_is_not_lost() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = folder("no name");
        let file = folder.join("text.txt");
        std::fs::write(&file, "old").unwrap();
        let hold = || std::fs::OpenOptions::new().read(true).share_mode(3).open(&file).unwrap();
        let protect = |on| {
            let mut to = std::fs::metadata(&file).unwrap().permissions();
            to.set_readonly(on);
            std::fs::set_permissions(&file, to).unwrap();
        };
        // told before the work begins
        let held = hold();
        let stop = Output::open(Some(&file), false).err().unwrap();
        assert!(stop.code == Code::Arguments && stop.what.contains("has it open"), "{stop}");
        drop(held);
        protect(true);
        let stop = Output::open(Some(&file), false).err().unwrap();
        assert!(stop.what.contains("write-protected"), "{stop}");
        protect(false);
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 1);
        // or while it went on
        let mut output = Output::open(Some(&file), false).unwrap();
        output.line("new").unwrap();
        let aside = output.file.clone().unwrap().0;
        let held = hold();
        let stop = output.end().unwrap_err();
        assert!(stop.kept.as_ref() == Some(&aside) && stop.what.contains("has it open"), "{stop}");
        drop(held);
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "new\n");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old");
        std::fs::remove_file(&aside).unwrap();
        // the file itself is gone
        let mut output = Output::open(Some(&file), false).unwrap();
        output.text("new").unwrap();
        output.to = Box::new(std::io::sink());
        std::fs::remove_file(&output.file.as_ref().unwrap().0).unwrap();
        let stop = output.end().unwrap_err();
        assert!(stop.kept.is_none() && stop.what.contains("is lost"), "{stop}");
        // an unusual way to write the name of a file
        let odd = PathBuf::from(format!(r"\\.\{}", file.display()));
        let mut output = Output::open(Some(&odd), false).unwrap();
        output.text("x").unwrap();
        output.end().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x\n");
        // a device takes the text as it comes
        for name in ["NUL", "nul", r"\\.\NUL"] {
            let mut output = Output::open(Some(Path::new(name)), false).unwrap();
            assert!(output.file.is_none() && output.line("x").is_ok() && output.end().is_ok());
        }
    }

    #[test]
    fn names_with_and_without_their_sound() {
        let folder = folder("names");
        let file = folder.join("names.txt");
        std::fs::write(&file, "Kaliko\nCaoimhe = kweeva, keeva\n").unwrap();
        let got = names(Some(&file)).unwrap();
        assert_eq!(got[0], ("Kaliko".into(), vec![]));
        assert_eq!(got[1], ("Caoimhe".into(), vec!["kweeva".into(), "keeva".into()]));
        assert_eq!(names(Some(&folder.join("none"))).unwrap_err().code, Code::Arguments);
    }
}
