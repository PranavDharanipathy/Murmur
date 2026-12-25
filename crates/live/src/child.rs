//! An engine in another program, so that faster-whisper and the Python Murmur can be measured by
//! the same replay as the Rust engine. `children/child.py` is the other side for both.
//!
//! The child writes `ready` once it can work. Then it reads requests on its standard input: one
//! byte for what to do, the number of samples (4 bytes, little-endian), and the samples (f32).
//!
//! - `b`: the next sound belongs to another phrase or part. No answer.
//! - `a`: a draft while the person talks.
//! - `f`: the first text after the last sound.
//! - `s`: the final text.
//! - `w`: tiny work to keep the graphics card awake.
//!
//! An answer is one byte (0: fine, 1: failed), the length of the text (4 bytes), and the text or
//! the error in UTF-8. The child ends when its input does. If `MURMUR_RAISE` is 1 it gives itself
//! the priority that this program has.

use crate::work::Engine;
use std::io::{BufReader, BufWriter, Read, Write};
use std::process::{Child as Process, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Child {
    process: Process,
    /// None once the child is told to end.
    to: Option<BufWriter<ChildStdin>>,
    from: BufReader<ChildStdout>,
}

fn say(e: std::io::Error) -> String {
    format!("the other engine does not answer: {e}")
}

/// Longer than any text of a phrase.
const MOST: u32 = 1 << 20;

/// Set for a child that should raise itself above other programs, as this one does: Windows does
/// not pass that on, and the comparison would not be fair on a busy computer.
const RAISE: &str = "MURMUR_RAISE";

impl Child {
    pub fn open(command: &[String], raise: bool) -> Result<Child, String> {
        let (program, args) = command.split_first().ok_or("no command for the other engine")?;
        let mut process = Command::new(program)
            .args(args)
            .env(RAISE, if raise { "1" } else { "0" })
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{program}: {e}"))?;
        let to = process.stdin.take().map(BufWriter::new);
        let from = BufReader::new(process.stdout.take().ok_or("no output to read")?);
        let mut child = Child { process, to, from };
        let mut ready = [0; 5];
        child.from.read_exact(&mut ready).map_err(say)?;
        if &ready == b"ready" { Ok(child) } else { Err("the other engine did not start".into()) }
    }

    fn send(&mut self, what: u8, sound: &[f32]) -> Result<(), String> {
        let to = self.to.as_mut().ok_or("the other engine is closed")?;
        let bytes: Vec<u8> = sound.iter().flat_map(|x| x.to_le_bytes()).collect();
        let head = [&[what][..], &(sound.len() as u32).to_le_bytes()].concat();
        to.write_all(&head)
            .and_then(|()| to.write_all(&bytes))
            .and_then(|()| to.flush())
            .map_err(say)
    }

    fn ask(&mut self, what: u8, sound: &[f32]) -> Result<String, String> {
        self.send(what, sound)?;
        let mut head = [0; 5];
        self.from.read_exact(&mut head).map_err(say)?;
        let [failed, size @ ..] = head;
        let size = u32::from_le_bytes(size);
        if failed > 1 || size > MOST {
            return Err("the other engine writes something else to its output".into());
        }
        let mut text = vec![0; size as usize];
        self.from.read_exact(&mut text).map_err(say)?;
        let text = String::from_utf8_lossy(&text).into_owned();
        if failed == 0 { Ok(text) } else { Err(text) }
    }
}

impl Engine for Child {
    fn begin(&mut self) {
        // If this fails, the next question fails too and says so
        let _ = self.send(b'b', &[]);
    }
    fn ahead(&mut self, sound: &[f32]) -> Result<String, String> {
        self.ask(b'a', sound)
    }
    fn first(&mut self, sound: &[f32], _hurry: bool) -> Result<(String, bool), String> {
        self.ask(b'f', sound).map(|text| (text, true))
    }
    fn finish(&mut self) -> Result<String, String> {
        Err("nothing to finish".into()) // its first texts are always complete
    }
    fn settle(&mut self, sound: &[f32]) -> Result<String, String> {
        self.ask(b's', sound)
    }
    fn awake(&mut self) -> Result<(), String> {
        self.ask(b'w', &[]).map(|_| ())
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.to = None;
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(10) {
            if !matches!(self.process.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// The other side, with an engine of this program: for tests, and as an example.
pub fn serve(
    engine: &mut impl Engine,
    mut input: impl Read,
    mut output: impl Write,
) -> std::io::Result<()> {
    output.write_all(b"ready")?;
    output.flush()?;
    let mut head = [0; 5];
    while input.read_exact(&mut head).is_ok() {
        let [what, count @ ..] = head;
        let mut bytes = vec![0; 4 * u32::from_le_bytes(count) as usize];
        input.read_exact(&mut bytes)?;
        let sound: Vec<f32> = bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let text = match what {
            b'b' => {
                engine.begin();
                continue;
            }
            b'a' => engine.ahead(&sound),
            b'f' => engine.first(&sound, false).map(|t| t.0),
            b's' => engine.settle(&sound),
            b'w' => engine.awake().map(|()| String::new()),
            _ => Err("unknown request".into()),
        };
        let (failed, text) = text.map_or_else(|e| (1, e), |t| (0, t));
        output.write_all(&[failed])?;
        output.write_all(&(text.len() as u32).to_le_bytes())?;
        output.write_all(text.as_bytes())?;
        output.flush()?;
    }
    Ok(())
}

/// An engine for tests: says how much it hears.
pub struct Echo;

impl Engine for Echo {
    fn ahead(&mut self, sound: &[f32]) -> Result<String, String> {
        Ok(format!("heard {}", sound.len()))
    }
    fn first(&mut self, sound: &[f32], _hurry: bool) -> Result<(String, bool), String> {
        self.ahead(sound).map(|text| (text, true))
    }
    fn finish(&mut self) -> Result<String, String> {
        Err("nothing to finish".into())
    }
    fn settle(&mut self, sound: &[f32]) -> Result<String, String> {
        if sound.is_empty() { Err("nothing to hear".into()) } else { self.ahead(sound) }
    }
}
