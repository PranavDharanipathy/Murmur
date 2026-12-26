//! Plays recorded speech at normal speed through the live path and measures every phrase.
//!
//! A set is a folder with `audio.bin` (all recordings one after another, little-endian f32,
//! 16 kHz mono) and `set.json`, which says where each recording begins and what was said. A
//! second of silence follows every recording, as in the Python replays.
//!
//! The phrases in `set.json` are not used: they have 0.2 s of room around them, and counted from
//! there every text would seem that much sooner. The last sound is where the speech detector
//! last hears speech, as in all earlier measurements. It is found before anything is played, so
//! every engine and every run has the same phrases.

use crate::hear::Detector;
use crate::path::{BLOCK, BLOCK_S, RATE, SPEECH, Show, Shown, quiet_after};
use crate::run::{Clock, Message};
use crate::system::Card;
use serde_json::{Map, Value, json};
use std::ops::Range;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use words::errors::WordErrors;
use words::normalizer::normalize;

pub struct Recording {
    pub id: String,
    pub start: usize,
    pub samples: usize,
    pub text: String,
    /// First sample of each phrase and the end of its last sound, counted from the recording's
    /// start. Empty until `find_phrases`.
    pub phrases: Vec<[usize; 2]>,
}

pub struct Set {
    pub name: String,
    pub audio: Vec<f32>,
    pub recordings: Vec<Recording>,
}

impl Set {
    /// Reads a set, with at most `most` recordings.
    pub fn read(folder: &Path, most: usize) -> Result<Set, String> {
        let read = |name: &str| {
            let path = folder.join(name);
            std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        Set::parse(&read("set.json")?, &read("audio.bin")?, most)
    }

    pub fn parse(json: &[u8], audio: &[u8], most: usize) -> Result<Set, String> {
        let json: Value = serde_json::from_slice(json).map_err(|e| format!("set.json: {e}"))?;
        let audio: Vec<f32> = audio.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let number = |v: &Value| v.as_u64().map(|n| n as usize);
        let recording = |r: &Value| {
            let id = r["id"].as_str().map_or_else(|| r["id"].to_string(), String::from);
            let (start, samples) = (number(&r["start"])?, number(&r["samples"])?);
            let text = r["text"].as_str()?.to_string();
            let inside = start.checked_add(samples).is_some_and(|end| end <= audio.len());
            inside.then(|| Recording { id, start, samples, text, phrases: vec![] })
        };
        let all = json["recordings"].as_array().ok_or("set.json has no recordings")?;
        let read = |(i, r)| recording(r).ok_or(format!("recording {i} of set.json is broken"));
        let recordings = all.iter().take(most).enumerate().map(read).collect::<Result<_, _>>()?;
        let name = json["set"].as_str().ok_or("set.json has no name")?.to_string();
        Ok(Set { name, audio, recordings })
    }
}

/// Where the recordings are in the sound that is played.
pub struct Plan {
    /// The first block of each recording.
    pub starts: Vec<usize>,
    pub blocks: usize,
}

impl Plan {
    /// `rest` seconds of silence come before every recording.
    pub fn new(set: &Set, rest: f64) -> Plan {
        let rest = (rest / BLOCK_S).ceil() as usize;
        let second = RATE.div_ceil(BLOCK);
        let (mut starts, mut at) = (vec![], 0);
        for r in &set.recordings {
            at += rest;
            starts.push(at);
            at += r.samples.div_ceil(BLOCK) + second;
        }
        Plan { starts, blocks: at }
    }

    pub fn block(&self, set: &Set, i: usize) -> Vec<f32> {
        let mut out = vec![0.0; BLOCK];
        if let Some(k) = self.starts.partition_point(|&s| s <= i).checked_sub(1) {
            let r = &set.recordings[k];
            let from = ((i - self.starts[k]) * BLOCK).min(r.samples);
            let sound = &set.audio[r.start + from..r.start + (from + BLOCK).min(r.samples)];
            out[..sound.len()].copy_from_slice(sound);
        }
        out
    }
}

/// Fills in the phrases. A pause of this many quiet blocks parts them.
pub fn find_phrases(set: &mut Set, plan: &Plan, detector: &mut Detector, pause: usize) {
    detector.reset();
    let speech: Vec<f32> = (0..plan.blocks).map(|i| detector.speech(&plan.block(set, i))).collect();
    detector.reset();
    for (k, r) in set.recordings.iter_mut().enumerate() {
        let end = plan.starts.get(k + 1).map_or(plan.blocks, |&s| s);
        r.phrases = phrases(&speech[plan.starts[k]..end], pause);
    }
}

fn phrases(speech: &[f32], pause: usize) -> Vec<[usize; 2]> {
    let (mut out, mut quiet) = (vec![], pause);
    for (i, &value) in speech.iter().enumerate() {
        if quiet >= pause {
            if value >= SPEECH {
                out.push([i * BLOCK, (i + 1) * BLOCK]);
                quiet = 0;
            }
            continue;
        }
        quiet = quiet_after(value, quiet);
        if let Some(phrase) = out.last_mut().filter(|_| quiet == 0) {
            phrase[1] = (i + 1) * BLOCK;
        }
    }
    out
}

/// Sends every block when its last sample would have been heard, then `Stop`. Ends early when
/// told to.
pub fn play(
    set: &Set,
    plan: &Plan,
    clock: Clock,
    began: f64,
    sender: &Sender<Message>,
    stop: &AtomicBool,
) {
    for i in 0..plan.blocks {
        let block = plan.block(set, i);
        clock.sleep_until(began + (i + 1) as f64 * BLOCK_S);
        if stop.load(Relaxed) || sender.send(Message::Sound(block, clock.now())).is_err() {
            return;
        }
    }
    let _ = sender.send(Message::Stop);
}

/// What was measured for a phrase of the set.
#[derive(Debug, Clone)]
pub struct Row {
    pub recording: usize,
    pub phrase: usize,
    /// None: no text came.
    pub first: Option<Shown>,
    pub last: Option<Shown>,
    pub first_ms: Option<f64>,
    pub final_ms: Option<f64>,
    /// When the last sound was heard.
    pub ended: f64,
    /// Words wrong in the first and in the final texts of the whole recording, with its last
    /// phrase: a set says what was said in a recording, not in each phrase.
    pub wrong: Option<[usize; 2]>,
}

/// A text from before the final one. An empty one only takes back another.
fn is_early(s: &&Shown) -> bool {
    matches!(s.kind, Show::Caption | Show::First | Show::Late) && !s.text.is_empty()
}

/// Finds the texts for each phrase. The first text is the one shown after the phrase's last
/// sound: texts from pauses inside the phrase do not count, and an unfinished text shown by the
/// deadline does. A caption counts if it heard the last sound too. Without any, the final text is
/// the first one.
pub fn rows(set: &Set, plan: &Plan, shown: &[Shown], began: f64) -> Vec<Row> {
    let mut out = vec![];
    for (k, r) in set.recordings.iter().enumerate() {
        let base = plan.starts[k] * BLOCK;
        let end = plan.starts.get(k + 1).map_or(plan.blocks, |&s| s) * BLOCK;
        for (i, &[first, last]) in r.phrases.iter().enumerate() {
            let next = r.phrases.get(i + 1).map_or(end, |p| base + p[0]);
            let (first, last) = (base + first, base + last);
            let ended = began + last as f64 / RATE as f64;
            let heard = |s: &&Shown| s.from < last && s.to > first && s.to >= last;
            let texts = shown.iter().filter(heard).filter(|s| s.to <= next.max(last + BLOCK));
            let newest = texts.clone().filter(is_early).map(|s| s.to).max();
            let settled = shown.iter().filter(heard).find(|s| s.kind == Show::Final).cloned();
            let early = texts.clone().filter(is_early).find(|s| Some(s.to) == newest).cloned();
            let text = early.or_else(|| settled.clone());
            let ms = |s: &Option<Shown>| s.as_ref().map(|s| 1e3 * (s.at - ended));
            let (first_ms, final_ms) = (ms(&text), ms(&settled));
            let row = Row {
                recording: k,
                phrase: i,
                first: text,
                last: settled,
                first_ms,
                final_ms,
                ended,
                wrong: None,
            };
            out.push(row);
        }
        if let Some(row) = out.last_mut().filter(|row| row.recording == k) {
            let wrong = |e: WordErrors| e.substitutions + e.deletions + e.insertions;
            row.wrong = Some(errors(set, plan, shown, k..k + 1).map(wrong));
        }
    }
    out
}

/// Word errors of these recordings together: of the first text that heard all of each phrase, which
/// is the one that `rows` times, and of the final ones. Counted as in score_live.py.
pub fn errors(set: &Set, plan: &Plan, shown: &[Shown], which: Range<usize>) -> [WordErrors; 2] {
    let mut pairs = [vec![], vec![]];
    for k in which {
        let r = &set.recordings[k];
        let from = plan.starts[k] * BLOCK;
        let to = plan.starts.get(k + 1).map_or(plan.blocks, |&s| s) * BLOCK;
        let here = |s: &&Shown| (from..to).contains(&(s.to - 1));
        let (mut firsts, mut finals) = (vec![], vec![]);
        for end in shown.iter().filter(here).filter(|s| s.kind == Show::Final) {
            let here = |s: &&Shown| s.phrase == end.phrase && s.to >= end.to;
            let early = || shown.iter().filter(here).filter(is_early);
            let newest = early().map(|s| s.to).max();
            let first = early().find(|s| Some(s.to) == newest);
            firsts.push(first.unwrap_or(end).text.as_str());
            finals.push(end.text.as_str());
        }
        let said = normalize(&r.text);
        pairs[0].push((said.clone(), normalize(&firsts.join(" "))));
        pairs[1].push((said, normalize(&finals.join(" "))));
    }
    pairs.map(|p| WordErrors::of(p.iter().map(|(a, b)| (a.as_str(), b.as_str()))))
}

/// Per cent of the words that were said.
pub fn rate(e: &WordErrors) -> f64 {
    let wrong = e.substitutions + e.deletions;
    100.0 * (wrong + e.insertions) as f64 / (e.hits + wrong).max(1) as f64
}

pub struct Labels<'a> {
    pub engine: &'a str,
    pub run: usize,
    /// Write what was said and heard.
    pub texts: bool,
}

/// One line of the results file.
pub fn line(set: &Set, row: &Row, labels: &Labels, cards: &[(f64, Card)]) -> Value {
    let round = |x: f64| (x * 10.0).round() / 10.0;
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| out.insert(key.into(), value);
    put("set", json!(set.name));
    put("recording", json!(set.recordings[row.recording].id));
    put("phrase", json!(row.phrase));
    put("samples", json!(set.recordings[row.recording].phrases[row.phrase]));
    put("engine", json!(labels.engine));
    put("run", json!(labels.run));
    put("first_ms", json!(row.first_ms.map(round)));
    put("final_ms", json!(row.final_ms.map(round)));
    let kind = row.first.as_ref().map(|s| match s.kind {
        Show::Late => "late",
        Show::Caption => "caption",
        Show::Final => "final",
        _ => "first",
    });
    put("kind", json!(kind));
    let before = cards.partition_point(|c| c.0 <= row.ended).checked_sub(1);
    let card = before.map(|i| cards[i].1);
    let rested = row.first.as_ref().map(|s| round(1e3 * s.rested));
    put(
        "card",
        json!({
            "state": card.map(|c| format!("P{}", c.state)),
            "mhz": card.map(|c| c.mhz),
            "watts": card.map(|c| round(c.watts)),
            "rested_ms": rested,
        }),
    );
    if let Some([first, last]) = row.wrong {
        put("first_text_errors", json!(first));
        put("final_text_errors", json!(last));
    }
    if labels.texts {
        let text = |s: &Option<Shown>| json!(s.as_ref().map(|s| &s.text));
        put("first", text(&row.first));
        put("final", text(&row.last));
    }
    Value::Object(out)
}

/// The typical value, the slowest 5 % and the slowest one, as numpy's percentile has them.
pub fn spread(values: impl Iterator<Item = f64>) -> Option<[f64; 3]> {
    let mut v: Vec<f64> = values.collect();
    v.sort_by(f64::total_cmp);
    let last = v.len().checked_sub(1)?;
    Some([0.5, 0.95, 1.0].map(|p| {
        let at = p * last as f64;
        let (low, part) = (at.floor() as usize, at.fract());
        let x = v[low] + (v[(low + 1).min(last)] - v[low]) * part;
        (x * 10.0).round() / 10.0
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> Set {
        let json = json!({"set": "invented", "recordings": [
            {"id": "a", "start": 0, "samples": 40000, "text": "Apple pear. Plum, fig!", "speaker": "x"},
            {"id": "b", "start": 40000, "samples": 10000, "text": "kiwi"}]});
        let audio: Vec<u8> = (0..50000).flat_map(|i| (i as f32).to_le_bytes()).collect();
        let mut set = Set::parse(json.to_string().as_bytes(), &audio, 10).unwrap();
        set.recordings[0].phrases = vec![[1000, 16000], [24000, 38000]];
        set.recordings[1].phrases = vec![[2000, 9000]];
        set
    }

    fn text(kind: Show, phrase: u64, text: &str, from: usize, to: usize, at: f64) -> Shown {
        let last = to as f64 / RATE as f64;
        Shown { kind, phrase, text: text.into(), at, last, from, to, rested: 0.1 }
    }

    #[test]
    fn plays_every_sample_once_with_silence_after_it() {
        let set = set();
        let plan = Plan::new(&set, 0.1);
        assert_eq!(plan.starts, [4, 4 + 79 + 32 + 4]);
        let all: Vec<f32> = (0..plan.blocks).flat_map(|i| plan.block(&set, i)).collect();
        let sound: Vec<f32> = all.iter().copied().filter(|&x| x > 0.0).collect();
        assert!(sound.iter().enumerate().all(|(i, &x)| x == (i + 1) as f32));
        assert_eq!(sound.len(), 49999);
        assert_eq!(all[4 * BLOCK + 1], 1.0);
    }

    #[test]
    fn finds_the_texts_of_each_phrase() {
        let (set, began) = (set(), 100.0);
        let plan = Plan::new(&set, 0.0);
        let b = plan.starts[1] * BLOCK;
        let after = |to: usize, ms: f64| began + to as f64 / 16000.0 + ms / 1e3;
        let shown = [
            text(Show::First, 1, "apple", 500, 9000, after(9000, 40.0)), // a pause inside
            text(Show::First, 1, "apple pear", 500, 16000, after(16000, 45.0)),
            text(Show::Final, 1, "apple pear", 500, 16000, after(16000, 320.0)),
            text(Show::Late, 2, "plum", 23500, 38000, after(38000, 70.0)),
            text(Show::Fixed, 2, "plum fig", 23500, 38000, after(38000, 90.0)),
            text(Show::Final, 2, "plum fig", 23500, 38000, after(38000, 330.0)),
            text(Show::Final, 3, "kiwi", b + 1000, b + 9000, after(b + 9000, 540.0)),
        ];
        let rows = rows(&set, &plan, &shown, began);
        let near = |x: Option<f64>, y: f64| (x.unwrap() - y).abs() < 1e-6;
        assert_eq!(rows.len(), 3);
        assert!(near(rows[0].first_ms, 45.0) && near(rows[0].final_ms, 320.0));
        assert!(near(rows[1].first_ms, 70.0) && near(rows[1].final_ms, 330.0));
        assert!(near(rows[2].first_ms, 540.0) && near(rows[2].final_ms, 540.0));
        let [first, last] = errors(&set, &plan, &shown, 0..2);
        assert_eq!((first.deletions, first.hits), (1, 4));
        assert_eq!((last.deletions, last.hits), (0, 5));
        assert_eq!(rate(&first), 20.0);
        assert_eq!(
            rows.iter().map(|r| r.wrong).collect::<Vec<_>>(),
            [None, Some([1, 0]), Some([0; 2])]
        );

        let cards = [(99.0, 8, 210), (102.0, 3, 1500), (110.0, 5, 900)];
        let cards = cards.map(|(at, state, mhz)| (at, Card { state, mhz, watts: 12.34 }));
        let mut labels = Labels { engine: "fake", run: 2, texts: false };
        let row = line(&set, &rows[1], &labels, &cards);
        assert_eq!(
            row["card"],
            json!({"state": "P3", "mhz": 1500, "watts": 12.3, "rested_ms": 100.0})
        );
        assert_eq!((&row["kind"], &row["first_ms"]), (&json!("late"), &json!(70.0)));
        assert_eq!(
            (&row["recording"], &row["phrase"], &row["run"]),
            (&json!("a"), &json!(1), &json!(2))
        );
        assert_eq!((&row["first_text_errors"], &row["final_text_errors"]), (&json!(1), &json!(0)));
        assert!(row.get("first").is_none() && row.get("final").is_none());
        labels.texts = true;
        assert_eq!(line(&set, &rows[1], &labels, &[])["final"], "plum fig");
    }

    #[test]
    fn the_errors_are_those_of_the_text_that_was_timed() {
        let set = set();
        let plan = Plan::new(&set, 0.0);
        let shown = [
            text(Show::Caption, 1, "apple", 500, 9000, 0.6),
            text(Show::Caption, 1, "apple bear", 500, 16000, 1.01),
            text(Show::Caption, 1, "", 500, 16000, 1.02), // takes it back
            text(Show::First, 1, "apple pear", 500, 16000, 1.05),
            text(Show::Final, 1, "apple pear", 500, 16000, 1.32),
        ];
        let rows = rows(&set, &plan, &shown, 0.0);
        assert_eq!(rows[0].first.as_ref().unwrap().text, "apple bear");
        let [first, last] = errors(&set, &plan, &shown, 0..1);
        assert_eq!((first.substitutions, last.substitutions), (1, 0));
        // a text that did not hear the end is not timed, so its errors do not count either
        let shown = [shown[0].clone(), shown[4].clone()];
        assert_eq!(
            super::rows(&set, &plan, &shown, 0.0)[0].first.as_ref().unwrap().text,
            "apple pear"
        );
        let [first, last] = errors(&set, &plan, &shown, 0..1);
        assert_eq!(first.deletions, last.deletions);
    }

    #[test]
    fn a_phrase_without_text_still_has_a_row() {
        let set = set();
        let plan = Plan::new(&set, 0.0);
        let rows = rows(&set, &plan, &[], 0.0);
        assert_eq!(rows.len(), 3);
        let row = line(&set, &rows[0], &Labels { engine: "x", run: 1, texts: true }, &[]);
        assert!(
            row["first_ms"].is_null() && row["first"].is_null() && row["card"]["state"].is_null()
        );
    }

    #[test]
    fn two_phrases_the_detector_did_not_part() {
        // One live phrase over both: the pause between them gave the first its text
        let set = set();
        let plan = Plan::new(&set, 0.0);
        let shown = [
            text(Show::First, 1, "apple pear", 500, 16000, 1.05),
            text(Show::First, 1, "apple pear plum fig", 500, 38000, 2.43),
            text(Show::Final, 1, "apple pear plum fig", 500, 38000, 2.7),
        ];
        let rows = rows(&set, &plan, &shown, 0.0);
        assert_eq!(rows[0].first.as_ref().unwrap().text, "apple pear");
        assert_eq!(rows[1].first.as_ref().unwrap().text, "apple pear plum fig");
    }

    #[test]
    fn phrases_end_with_the_last_sound() {
        let b = |first: usize, last: usize| [first * BLOCK, last * BLOCK];
        assert_eq!(
            phrases(&[0.1, 0.4, 0.6, 0.4, 0.3, 0.4, 0.5, 0.1, 0.1, 0.1, 0.4, 0.9], 3),
            [b(2, 7), b(11, 12)]
        );
        assert!(phrases(&[0.4; 9], 3).is_empty() && phrases(&[], 3).is_empty());
    }

    #[test]
    fn broken_sets_are_refused() {
        let parse = |json: Value| Set::parse(json.to_string().as_bytes(), &[0; 400], 9);
        let with = |start: usize| json!({"set": "s", "recordings": [{"id": 1, "start": start, "samples": 50, "text": ""}]});
        assert!(parse(with(50)).is_ok());
        assert!(parse(with(51)).is_err());
        assert!(parse(json!({"set": "s", "recordings": [{"id": 1}]})).is_err());
        assert!(parse(json!({"set": "s"})).is_err());
        assert!(Set::parse(b"{", &[], 1).is_err());
    }

    #[test]
    fn spreads_like_numpy() {
        assert_eq!(spread([4.0, 1.0, 3.0, 2.0].into_iter()), Some([2.5, 3.9, 4.0]));
        assert_eq!(spread([].into_iter()), None);
    }
}
