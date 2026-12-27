//! The text of sound files.

use crate::cut::{Cutter, Piece, RATE, Rules, quietest};
use crate::end::{Code, Result, SCHEMA, Stop, of_file};
use crate::files::List;
use crate::folders::{Folders, shown};
use crate::open;
use crate::sound::Sound;
use crate::system::unfinished;
use live::hear::Detector;
use live::texts::{read_names, stuck};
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
                    let what = format!("{} has no sound in it", shown(path));
                    return Err(Stop::new(Code::Sound, what, "check the file in a media player"));
                }
                Ok(Message::End(samples, note)) => {
                    return Ok(Done { seconds: samples as f64 / RATE as f64, note });
                }
                Ok(Message::Failed(stop)) => return Err(stop),
                Err(_) => return Err(Stop::odd(format!("reading {} ended", shown(path)))),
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
    file: Option<(PathBuf, PathBuf)>,
}

impl Output {
    fn open(file: Option<&Path>) -> Result<Output> {
        let Some(file) = file else {
            return Ok(Output { to: Box::new(std::io::stdout()), file: None });
        };
        let mut aside = file.as_os_str().to_os_string();
        aside.push(format!(".{}.part", std::process::id()));
        let aside = PathBuf::from(aside);
        let to = std::fs::File::create_new(&aside).map_err(|e| {
            let what = format!("cannot write {}: {e}", shown(&aside));
            Stop::new(Code::Arguments, what, "choose another file with --output")
        })?;
        unfinished(Some(aside.clone()));
        Ok(Output { to: Box::new(to), file: Some((aside, file.into())) })
    }

    fn line(&mut self, line: &str) -> Result<()> {
        // a reader that closes early, such as `more`, is not a mistake of ours, but there is
        // nothing left to do
        let write =
            self.to.write_all(format!("{line}\n").as_bytes()).and_then(|()| self.to.flush());
        write.map_err(|e| match &self.file {
            Some((_, file)) => of_file("writing", file, &e),
            None => Stop::odd(format!("nobody takes the text any more: {e}")),
        })
    }

    fn end(mut self) -> Result<()> {
        self.to = Box::new(std::io::sink()); // closes the file
        let Some((aside, file)) = self.file.take() else { return Ok(()) };
        std::fs::rename(&aside, &file).map_err(|e| of_file("naming", &file, &e))?;
        unfinished(None);
        Ok(())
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

type Names = Vec<(String, Vec<String>)>;

fn names(file: &Path) -> Result<Names> {
    let text = std::fs::read_to_string(file).map_err(|e| {
        let what = format!("cannot read the names in {}: {e}", shown(file));
        Stop::new(
            Code::Arguments,
            what,
            "a names file is plain text (UTF-8) with a name on each line",
        )
    })?;
    let (names, said) = read_names(&text);
    let ways = |n: &String| said.iter().find(|s| s.0 == *n).map(|s| s.1.clone());
    Ok(names.into_iter().map(|n| (ways(&n).unwrap_or_default(), n)).map(|(w, n)| (n, w)).collect())
}

/// Writes the text of every file. A file that cannot be read does not stop the others; then the
/// first trouble comes back at the end.
pub fn run(options: &Options) -> Result<()> {
    let names = options.names.as_deref().map_or(Ok(vec![]), names)?;
    let same = |a: &Path, b: &Path| {
        std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
    };
    if let Some(output) = &options.output {
        if options.files.iter().chain(&options.names).any(|f| same(f, output)) {
            return Err(Stop::arguments(
                "--output would replace a file that is read",
                "transcribe",
            ));
        }
        if output.is_dir() {
            return Err(Stop::arguments("--output is a folder, not a file", "transcribe"));
        }
    }
    let mut output = Output::open(options.output.as_deref())?;
    let mut trouble: Option<Stop> = None;
    // wrong names are told at once, not after the model is loaded
    let mut readable = vec![];
    for path in &options.files {
        match Sound::open(path) {
            Ok(_) => readable.push(path),
            Err(stop) => tell(options, &mut output, path, stop, &mut trouble)?,
        }
    }
    if !readable.is_empty() {
        let mut murmur = open::murmur(&Folders::find()?, &List::own(), &names, false)?;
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
                    return output.line(&s.text);
                }
                let line = json!({
                    "schema": SCHEMA, "type": "segment", "file": file,
                    "start": round(s.start), "end": round(s.end), "text": s.text,
                });
                texts.push(s.text);
                output.line(&line.to_string())
            });
            match done {
                Ok(done) => {
                    if let Some(note) = done.note {
                        eprintln!("note:  {note}");
                    }
                    if options.json {
                        let line = json!({
                            "schema": SCHEMA, "type": "file", "file": file,
                            "seconds": round(done.seconds), "segments": count,
                            "text": texts.join(" "),
                            "took_seconds": round(began.elapsed().as_secs_f64()),
                        });
                        output.line(&line.to_string())?;
                    } else if count == 0 {
                        eprintln!("note:  nobody speaks in {}", shown(path));
                    }
                }
                Err(stop) if stop.code == Code::Sound => {
                    tell(options, &mut output, path, stop, &mut trouble)?;
                }
                Err(stop) => return Err(stop),
            }
        }
    }
    match trouble {
        // nothing at all came out: leave no empty file behind
        Some(stop) if options.files.len() == 1 => Err(stop),
        Some(stop) => output.end().and(Err(stop)),
        None => output.end(),
    }
}

/// A file that cannot be read. With several files the text of the others goes on.
fn tell(
    options: &Options,
    output: &mut Output,
    path: &Path,
    stop: Stop,
    trouble: &mut Option<Stop>,
) -> Result<()> {
    if options.files.len() > 1 {
        eprintln!("{stop}");
        if options.json {
            let mut line = stop.json();
            line["file"] = json!(path.display().to_string());
            output.line(&line.to_string())?;
        }
        let what = format!("not all files could be read, the first one was: {}", stop.what);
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
        let mut output = Output::open(Some(&file)).unwrap();
        output.line("one").unwrap();
        assert!(!file.exists());
        drop(output);
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 0);
        for text in ["one", "two"] {
            let mut output = Output::open(Some(&file)).unwrap();
            output.line(text).unwrap();
            output.end().unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{text}\n"));
        }
        assert_eq!(std::fs::read_dir(&*folder).unwrap().count(), 1);
        assert_eq!(Output::open(Some(&folder.join("no/x"))).err().unwrap().code, Code::Arguments);
    }

    #[test]
    fn names_with_and_without_their_sound() {
        let folder = folder("names");
        let file = folder.join("names.txt");
        std::fs::write(&file, "Kaliko\nCaoimhe = kweeva, keeva\n").unwrap();
        let got = names(&file).unwrap();
        assert_eq!(got[0], ("Kaliko".into(), vec![]));
        assert_eq!(got[1], ("Caoimhe".into(), vec!["kweeva".into(), "keeva".into()]));
        assert_eq!(names(&folder.join("none")).unwrap_err().code, Code::Arguments);
    }
}
