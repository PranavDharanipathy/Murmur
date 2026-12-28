//! Murmur as a child process of the benchmark, and an invented engine for tests.

use crate::util::Fallible;
use nano::engine::{Engine, Files, MOST, WIDEST};
use nano::model::{TEXTS, TILES};
use nano::tokenizer::Tokenizer;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};
use words::correct::{Names, Room, score_in_steps};

type Said = Vec<(String, Vec<String>)>;
type IsWord = Box<dyn Fn(&str) -> bool>;

/// An engine that was started again has lost its lists. Without this it would go on without them.
const NO_SLOT: &str = "this list of names was never given";

pub trait Hears {
    fn names(&mut self, slot: &str, names: &[String], said: &Said) -> Fallible<Value>;
    /// The finished text, and how often it was tried again.
    fn clip(&mut self, slot: &str, sound: &[f32]) -> Fallible<(String, u64)>;
}

/// Answers questions until the input ends. See `engines` for the messages.
pub fn serve(input: &mut impl BufRead, output: &mut impl Write) -> Fallible<()> {
    let mut engine: Option<Box<dyn Hears>> = None;
    let mut line = String::new();
    while input.read_line(&mut line).map_err(|e| e.to_string())? > 0 {
        let message: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        line.clear();
        let mut bytes = vec![0; 4 * message["samples"].as_u64().unwrap_or(0) as usize];
        input.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        let sound: Vec<f32> =
            bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let answer = answer(&mut engine, &message, &sound);
        let answer = answer.unwrap_or_else(|error| json!({"error": error}));
        writeln!(output, "{answer}").and_then(|()| output.flush()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn answer(engine: &mut Option<Box<dyn Hears>>, m: &Value, sound: &[f32]) -> Fallible<Value> {
    let text = |key: &str| m[key].as_str().unwrap_or_default();
    let began = Instant::now();
    if m["cmd"] == "open" {
        let opened: Box<dyn Hears> = match text("engine") {
            "murmur-rust" => Box::new(Murmur::open(text("model"))?),
            "fake" => Box::new(Fake::open(text("model"))?),
            other => return Err(format!("no engine {other} here")),
        };
        *engine = Some(opened);
        return Ok(json!({"load_s": began.elapsed().as_secs_f64()}));
    }
    let engine = engine.as_mut().ok_or("no engine is open")?;
    match text("cmd") {
        "names" => {
            let strings = |v: &Value| -> Vec<String> {
                v.as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str())
                    .map(Into::into)
                    .collect()
            };
            let said = m["said"].as_object().into_iter().flatten();
            let said: Said = said.map(|(name, ways)| (name.clone(), strings(ways))).collect();
            engine.names(text("slot"), &strings(&m["names"]), &said)
        }
        "clip" => {
            let began = Instant::now();
            let (written, retries) = engine.clip(text("slot"), sound)?;
            let ms = 1e3 * began.elapsed().as_secs_f64();
            Ok(json!({"text": written, "ms": ms, "retries": retries}))
        }
        other => Err(format!("unknown message {other}")),
    }
}

struct Murmur {
    engine: Engine,
    tokenizer: Rc<Tokenizer>,
    /// None: a slot without a list.
    names: HashMap<String, Option<Names<IsWord>>>,
}

/// What `Engine::fit` takes at once.
const ROOM: Room = Room { longest: MOST, texts: TEXTS, pieces: 16 * TILES, extra: 7 };

impl Murmur {
    fn open(model: &str) -> Fallible<Murmur> {
        let model = Path::new(model);
        let mut murmur = Murmur {
            tokenizer: Rc::new(Tokenizer::load(&model.join("tokenizer.json"))?),
            engine: Engine::open(&Files::of(model)).map_err(|e| e.to_string())?,
            names: HashMap::new(),
        };
        murmur.record().map_err(|e| e.to_string())?;
        Ok(murmur)
    }

    /// The engine records its work for every length when it first meets it. The live program
    /// does that when it starts, so it must not count as time for a phrase.
    fn record(&mut self) -> nano::gpu::Result<()> {
        let e = &mut self.engine;
        let hum: Vec<f32> = (0..16 * 16000).map(|i| (i as f32 * 0.07).sin() * 0.05).collect();
        let (end, split, guesses) = (e.end, e.split_s, e.guesses);
        for tiles in 1..=e.tiles().1 {
            let sound = &hum[..(tiles * 128 * 160).min(hum.len())];
            // texts without end, once written plainly and once in parts
            e.end = u32::MAX;
            e.guesses = false; // both ways to do without a guess
            for split in [f32::INFINITY, split] {
                e.split_s = split;
                e.clip(sound)?;
            }
            (e.end, e.split_s) = (end, split);
            e.guesses = guesses;
            e.clip(sound)?;
            e.hear(sound)?;
            for rows in (16..WIDEST + 16).step_by(16) {
                e.rows(rows)?;
            }
        }
        Ok(())
    }
}

impl Hears for Murmur {
    fn names(&mut self, slot: &str, names: &[String], said: &Said) -> Fallible<Value> {
        self.names.remove(slot);
        if names.is_empty() {
            self.names.insert(slot.to_string(), None);
            return Ok(json!({}));
        }
        let ways = |n: &String| said.iter().find(|s| s.0 == *n).map(|s| s.1.clone());
        let with_ways: Said =
            names.iter().map(|n| (n.clone(), ways(n).unwrap_or_default())).collect();
        let tokenizer = self.tokenizer.clone();
        let usual: IsWord = Box::new(move |w| tokenizer.encode(w).len() == 1);
        self.names.insert(slot.to_string(), Some(Names::new(&with_ways, usual)));
        Ok(json!({}))
    }

    fn clip(&mut self, slot: &str, sound: &[f32]) -> Fallible<(String, u64)> {
        let names = self.names.get(slot).ok_or(NO_SLOT)?;
        let pieces = self.engine.spoken(sound).map_err(|e| e.to_string())?;
        let text = self.tokenizer.decode(&pieces, true).trim().to_string();
        let text = match names {
            None => text,
            // as in the finished program: the model scores every suggestion against the sound
            Some(names) => {
                let (engine, tokenizer) = (&mut self.engine, &self.tokenizer);
                let fit = |texts: &[&[u32]]| engine.fit(texts).map_err(|e| e.to_string());
                let score =
                    |texts: &[String]| score_in_steps(texts, ROOM, |t| tokenizer.encode(t), fit);
                names.fix(&text, score)?.text
            }
        };
        Ok((text, 0))
    }
}

/// Says what a file tells it to. The first sample of a phrase is the number of its text. The
/// file: `{"texts": [..], "ms": 5, "slow": {"3": 50}, "error_at": 4, "end_at": 5}`; with
/// `"end_in": SLOT` it only ends there.
struct Fake(Value, HashSet<String>);

impl Fake {
    fn open(path: &str) -> Fallible<Fake> {
        let text = std::fs::read(path).map_err(|e| e.to_string())?;
        serde_json::from_slice(&text)
            .map(|about| Fake(about, HashSet::new()))
            .map_err(|e| e.to_string())
    }
}

impl Hears for Fake {
    fn names(&mut self, slot: &str, names: &[String], _: &Said) -> Fallible<Value> {
        self.1.insert(slot.to_string());
        let kept = names.len().min(3);
        Ok(json!({"tokens": 100 * names.len(), "tokens_kept": 100 * kept, "names_kept": kept}))
    }

    fn clip(&mut self, slot: &str, sound: &[f32]) -> Fallible<(String, u64)> {
        self.1.get(slot).ok_or(NO_SLOT)?;
        let at = sound.first().map_or(0, |x| *x as usize);
        let is = |key: &str| self.0[key].as_u64() == Some(at as u64);
        if is("error_at") {
            return Err("nothing understood".into());
        }
        if is("end_at") && self.0["end_in"].as_str().is_none_or(|only| only == slot) {
            eprintln!("RuntimeError: out of memory");
            std::process::exit(3);
        }
        let ms = self.0["slow"][at.to_string()].as_u64().or(self.0["ms"].as_u64()).unwrap_or(1);
        std::thread::sleep(Duration::from_millis(ms));
        let text = self.0["texts"][at].as_str().unwrap_or_default();
        Ok((text.to_string(), u64::from(is("retry_at"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_errors_and_goes_on() {
        let mut input = "{\"cmd\": \"clip\", \"samples\": 1}\n".as_bytes().to_vec();
        input.extend(1f32.to_le_bytes());
        input.extend(b"{\"cmd\": \"open\", \"engine\": \"other\"}\n");
        let mut output = vec![];
        serve(&mut &input[..], &mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        let answers: Vec<&str> = output.lines().collect();
        assert_eq!(answers.len(), 2);
        assert!(answers[0].contains("no engine is open") && answers[1].contains("no engine other"));
    }
}
