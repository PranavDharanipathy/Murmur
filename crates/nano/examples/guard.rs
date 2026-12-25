//! What the guard against made-up words does to a set of sounds, and what it costs.
//! usage: guard MODEL AUDIO.bin INDEX.txt OUT.jsonl
//! AUDIO: samples as f32, 16 kHz. INDEX: a line `first-sample samples` for every phrase.
//! OUT gets words from the recordings, so keep it out of the repository.

use nano::engine::{Engine, Files};
use nano::tokenizer::Tokenizer;
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

type Any = Box<dyn std::error::Error>;

fn main() -> Result<(), Any> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [model, audio, index, out] = &args[..] else {
        return Err("usage: guard MODEL AUDIO.bin INDEX.txt OUT.jsonl".into());
    };
    let bytes = std::fs::read(audio)?;
    let audio: Vec<f32> = bytes.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let mut phrases = vec![];
    for line in std::fs::read_to_string(index)?.lines() {
        let (at, n) = line.trim().split_once(' ').ok_or("a line needs two numbers")?;
        let (at, n): (usize, usize) = (at.parse()?, n.parse()?);
        phrases.push(audio.get(at..at + n).ok_or("a phrase beyond the end")?);
    }
    let mut e = Engine::open(&Files::of(Path::new(model))).map_err(|e| e.0)?;
    let t = Tokenizer::load(&Path::new(model).join("tokenizer.json"))?;
    // every length is prepared when it is first met, so all phrases are met once before
    for sound in &phrases {
        e.spoken(sound).map_err(|e| e.0)?;
    }
    let mut out = std::io::BufWriter::new(std::fs::File::create(out)?);
    for (i, sound) in phrases.iter().enumerate() {
        let (mut plain, mut guarded) = (vec![], vec![]);
        let (mut text, mut kept) = (String::new(), String::new());
        // three times each, taking turns at going first
        for round in 0..6 {
            let start = Instant::now();
            if (round + round / 2 + i) % 2 == 0 {
                text = t.decode(&e.clip(sound).map_err(|e| e.0)?, true);
                plain.push(start.elapsed().as_secs_f64() * 1e3);
            } else {
                kept = t.decode(&e.spoken(sound).map_err(|e| e.0)?, true);
                guarded.push(start.elapsed().as_secs_f64() * 1e3);
            }
        }
        let line = json!({"i": i, "samples": sound.len(), "text": text, "kept": kept,
            "ms": plain, "guarded_ms": guarded});
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    println!("{} phrases", phrases.len());
    Ok(())
}
