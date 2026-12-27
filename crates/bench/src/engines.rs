//! Engines as child processes, all spoken to in the same way.
//!
//! Every message is one line of JSON. The samples of a phrase follow their line as raw floats.
//!
//! ```text
//! {"cmd": "open", "engine", "model", "device", "precision", "beam"}  -> {"load_s"}
//! {"cmd": "names", "slot", "names": [..], "said": {name: [ways]}, "how"}  -> {} or {"tokens", "tokens_kept", "names_kept"}
//! {"cmd": "clip", "slot", "samples": count} and the samples  -> {"text", "ms", "retries"}
//! ```
//!
//! Any answer may be `{"error"}` instead. The engine takes the time itself, from the samples in
//! its memory to the finished text, so the way there costs nobody anything. A slot is a list of
//! names; one process can keep several.

use crate::sets::Given;
use crate::util::Fallible;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One engine and its settings, written as in all earlier logs:
/// `clips ENGINE MODEL DEVICE PRECISION BEAM OPTIONS`.
///
/// Engines: `fw` (faster-whisper), `murmur-rust`, `murmur-nano` (the Python Murmur), and `fake`
/// for tests. Options: `-`, or some of `names=1`, `said=1` (pronunciations, Murmur only),
/// `extra=N` (see `Lists::given`) and `how=correct|sound|step|fit` (Murmur's way to use the
/// names: `correct` is that of the finished program, `fit` that of the Python Murmur).
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub text: String,
    pub engine: String,
    pub model: String,
    pub device: String,
    pub precision: String,
    pub beam: u64,
    pub options: String,
    values: BTreeMap<String, String>,
}

/// The seven parts. The model's folder may have spaces in it, as `D:\My models\nano` has: it is
/// what the others leave in the middle.
fn parts(text: &str) -> Option<[&str; 7]> {
    let (mode, rest) = text.trim().split_once(char::is_whitespace)?;
    let (engine, rest) = rest.trim_start().split_once(char::is_whitespace)?;
    let (rest, options) = rest.rsplit_once(char::is_whitespace)?;
    let (rest, beam) = rest.trim_end().rsplit_once(char::is_whitespace)?;
    let (rest, precision) = rest.trim_end().rsplit_once(char::is_whitespace)?;
    let (model, device) = rest.trim_end().rsplit_once(char::is_whitespace)?;
    let model = model.trim();
    (!model.is_empty()).then_some([mode, engine, model, device, precision, beam, options])
}

impl Config {
    pub fn parse(text: &str) -> Fallible<Config> {
        let wrong = || {
            format!(
                "not a configuration: {text} (it has seven parts: clips ENGINE MODEL DEVICE \
                 PRECISION BEAM OPTIONS, where only MODEL may have spaces in it)"
            )
        };
        let [mode, engine, model, device, precision, beam, options] =
            parts(text).ok_or_else(wrong)?;
        if mode != "clips" {
            return Err("only clips can be timed, one phrase at a time".into());
        }
        if !["fw", "murmur-rust", "murmur-nano", "fake"].contains(&engine) {
            return Err(format!("unknown engine {engine}"));
        }
        let mut values = BTreeMap::new();
        for option in options.split(',').filter(|o| *o != "-") {
            let (key, value) = option.split_once('=').ok_or(format!("bad option {option}"))?;
            if !["names", "list", "said", "extra", "how"].contains(&key) {
                return Err(format!("unknown option {option}"));
            }
            values.insert(key.to_string(), value.to_string());
        }
        let config = Config {
            text: text.to_string(),
            engine: engine.into(),
            model: model.into(),
            device: device.into(),
            precision: precision.into(),
            beam: beam.parse().map_err(|_| format!("bad beam {beam}"))?,
            options: options.into(),
            values,
        };
        if engine == "fw" && (config.has("said") || config.values.contains_key("how")) {
            return Err("faster-whisper takes a list of names and nothing else".into());
        }
        // The Murmurs know nothing else, and a wrong label would stand in the results.
        let is_murmur = engine.starts_with("murmur");
        if is_murmur && (device, precision, config.beam) != ("cuda", "bfloat16", 1) {
            return Err(format!("{engine} only runs with 'cuda bfloat16 1'"));
        }
        Ok(config)
    }

    pub fn has(&self, option: &str) -> bool {
        self.values.get(option).is_some_and(|x| x != "0")
    }

    pub fn number(&self, option: &str) -> Fallible<Option<f64>> {
        let parse = |x: &String| x.parse().map_err(|_| format!("bad option {option}={x}"));
        self.values.get(option).map(parse).transpose()
    }

    pub fn how(&self) -> &str {
        let usual = if self.engine == "murmur-nano" { "fit" } else { "correct" };
        self.values.get("how").map_or(usual, |x| x)
    }

    /// Configurations that differ only in their names can share a process.
    pub fn process(&self) -> String {
        [&self.engine, &self.model, &self.device, &self.precision, &self.beam.to_string()]
            .map(|x| &x[..])
            .join(" ")
    }

    fn command(&self) -> Fallible<Command> {
        let python = |variable: &str, folder: &str| {
            let set = std::env::var_os(variable).map(Into::into);
            let path = set.unwrap_or_else(|| {
                let program = if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" };
                Path::new("..").join(folder).join(program)
            });
            let path = std::path::absolute(path).map_err(|e| e.to_string())?;
            let mut command = Command::new(path);
            command.arg("lab/baseline.py").env("PYTHONUTF8", "1");
            Ok(command)
        };
        match &self.engine[..] {
            "fw" => python("MURMUR_PYTHON_FW", "venv-fw"),
            "murmur-nano" => python("MURMUR_PYTHON_OA", "venv-oa"),
            _ => {
                let this = std::env::current_exe().map_err(|e| e.to_string())?;
                let mut command = Command::new(this);
                command.arg("worker");
                Ok(command)
            }
        }
    }
}

/// Ends a program and everything it started.
pub fn stop(child: &mut Child) {
    if cfg!(windows) {
        let mut kill = Command::new("taskkill");
        kill.args(["/F", "/T", "/PID", &child.id().to_string()]);
        let _ = kill.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// When the running question must be answered; None between questions.
type Deadline = Arc<Mutex<Option<Instant>>>;

pub struct Engine {
    child: Arc<Mutex<Child>>,
    pub pid: u32,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    errors: Arc<Mutex<VecDeque<String>>>,
    deadline: Deadline,
    late: Arc<Mutex<bool>>,
}

impl Engine {
    pub fn start(config: &Config, everyday: &Path, limit: Duration) -> Fallible<(Engine, Value)> {
        let open = json!({
            "cmd": "open",
            "engine": config.engine,
            "model": config.model,
            "device": config.device,
            "precision": config.precision,
            "beam": config.beam,
            "everyday": everyday,
        });
        let mut engine = Engine::spawn(config.command()?)?;
        let ready = engine.ask(&open, &[], limit)?;
        Ok((engine, ready))
    }

    fn spawn(mut command: Command) -> Fallible<Engine> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("the engine did not start: {e}"))?;
        let (pid, to) = (child.id(), child.stdin.take());
        let from = BufReader::new(child.stdout.take().unwrap());
        let errors = Arc::new(Mutex::new(VecDeque::new()));
        let (lines, keep) = (BufReader::new(child.stderr.take().unwrap()), errors.clone());
        std::thread::spawn(move || {
            for line in lines.split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim().to_string();
                let mut keep = keep.lock().unwrap();
                if !line.is_empty() {
                    keep.push_back(line);
                }
                if keep.len() > 20 {
                    keep.pop_front();
                }
            }
        });
        let child = Arc::new(Mutex::new(child));
        let (deadline, late) = (Deadline::default(), Arc::new(Mutex::new(false)));
        // A pipe cannot be read with a time limit, so a late program is ended from here.
        let (watched, until, is_late) = (child.clone(), deadline.clone(), late.clone());
        std::thread::spawn(move || {
            // two owners are left while the engine is in use: this thread and the engine
            while Arc::strong_count(&watched) > 1 {
                std::thread::sleep(Duration::from_millis(200));
                if until.lock().unwrap().is_some_and(|t| Instant::now() > t) {
                    *is_late.lock().unwrap() = true;
                    stop(&mut watched.lock().unwrap());
                    break;
                }
            }
        });
        Ok(Engine { child, pid, to, from, errors, deadline, late })
    }

    /// Sends a message and waits for the answer.
    pub fn ask(&mut self, message: &Value, sound: &[f32], limit: Duration) -> Fallible<Value> {
        *self.deadline.lock().unwrap() = Some(Instant::now() + limit);
        let answer = self.exchange(message, sound);
        *self.deadline.lock().unwrap() = None;
        let answer = answer.map_err(|e| {
            if *self.late.lock().unwrap() {
                return format!("stopped after {} s", limit.as_secs());
            }
            std::thread::sleep(Duration::from_millis(100)); // its last words may be on the way
            let errors = self.errors.lock().unwrap();
            format!("the engine ended: {}", errors.back().unwrap_or(&e))
        })?;
        match answer["error"].as_str() {
            Some(error) => Err(error.to_string()),
            None => Ok(answer),
        }
    }

    fn exchange(&mut self, message: &Value, sound: &[f32]) -> Fallible<Value> {
        let mut bytes = message.to_string().into_bytes();
        bytes.push(b'\n');
        bytes.extend(sound.iter().flat_map(|x| x.to_le_bytes()));
        let to = self.to.as_mut().ok_or("closed")?;
        to.write_all(&bytes).and_then(|()| to.flush()).map_err(|e| e.to_string())?;
        let mut line = String::new();
        self.from.read_line(&mut line).map_err(|e| e.to_string())?;
        serde_json::from_str(&line).map_err(|_| "no answer".into())
    }

    /// Whether the process still runs.
    pub fn alive(&self) -> bool {
        matches!(self.child.lock().unwrap().try_wait(), Ok(None))
    }

    pub fn names(&mut self, slot: &str, given: &Given, how: &str) -> Fallible<Value> {
        let said: BTreeMap<_, _> = given.said.iter().cloned().collect();
        let message =
            json!({"cmd": "names", "slot": slot, "names": given.names, "said": said, "how": how});
        self.ask(&message, &[], Duration::from_secs(120))
    }

    pub fn clip(&mut self, slot: &str, sound: &[f32], limit: Duration) -> Fallible<Value> {
        let message = json!({"cmd": "clip", "slot": slot, "samples": sound.len()});
        let answer = self.ask(&message, sound, limit)?;
        let is_time = answer["ms"].as_f64().is_some_and(|ms| ms > 0.0);
        if is_time && answer["text"].is_string() { Ok(answer) } else { Err("bad answer".into()) }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.to = None; // the end of its input asks it to end
        let mut child = self.child.lock().unwrap();
        for _ in 0..500 {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        stop(&mut child);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_configurations() {
        let c = Config::parse("clips murmur-rust ../models/nano cuda bfloat16 1 names=1,extra=20");
        let c = c.unwrap();
        assert!(c.has("names") && !c.has("said") && c.how() == "correct");
        assert_eq!(c.number("extra"), Ok(Some(20.0)));
        assert_eq!(c.process(), "murmur-rust ../models/nano cuda bfloat16 1");
        let c = Config::parse(" clips  murmur-rust D:/My  models/nano cuda bfloat16 1  - ");
        let c = c.unwrap();
        assert_eq!((&*c.model, &*c.options), ("D:/My  models/nano", "-"));
        for (wrong, why) in [
            ("clips fw m cuda float16 1", "not a configuration"),
            ("file fw m cuda float16 1 -", "only clips"),
            ("clips other m cuda float16 1 -", "unknown engine"),
            ("clips fw m cuda float16 1 margin=1", "unknown option"),
            ("clips fw m cuda float16 1 names=1,said=1", "nothing else"),
            ("clips fw m cuda float16 x -", "bad beam"),
            ("clips murmur-rust m cuda bfloat16 5 -", "only runs with"),
            ("clips murmur-nano m cpu bfloat16 1 -", "only runs with"),
        ] {
            assert!(Config::parse(wrong).unwrap_err().contains(why));
        }
    }
}
