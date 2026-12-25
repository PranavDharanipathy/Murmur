//! Times several engines on the same phrases, in one session and in changing order.
//!
//! Everything is written down as it happens, one JSON object per line: a `session`, its
//! `phrase`s, `error`s, and an `end`. The lines hold what was said in the recordings, so they stay
//! outside the repository.

use crate::engines::{Config, Engine};
use crate::sets::{Given, Lists, RATE, Set};
use crate::util::{Fallible, clean, now};
use crate::watch::{Watch, peak_memory};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Contestant {
    pub name: String,
    pub config: Config,
}

impl Contestant {
    /// From `NAME=CONFIG`.
    pub fn parse(text: &str) -> Fallible<Contestant> {
        let (name, config) = text.split_once('=').ok_or("write NAME=CONFIG")?;
        Ok(Contestant { name: name.into(), config: Config::parse(config)? })
    }
}

/// How long to wait before a phrase, so that the card can fall asleep as it does in real use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pause {
    None,
    Seconds(f64),
    /// As long as the speaker took from the end of the last phrase to the end of this one.
    Real,
}

impl Pause {
    pub fn parse(text: &str) -> Fallible<Pause> {
        match (text, text.parse::<f64>()) {
            ("real", _) => Ok(Pause::Real),
            (_, Ok(0.0)) => Ok(Pause::None),
            (_, Ok(s)) if s > 0.0 && s <= 60.0 => Ok(Pause::Seconds(s)),
            _ => Err(format!("a pause is a number of seconds or 'real', not {text}")),
        }
    }

    fn before(self, set: &Set, (recording, phrase): (usize, usize)) -> Duration {
        const LONGEST: f64 = 10.0; // by then the card sleeps
        let r = &set.recordings[recording];
        let last = if phrase > 0 { r.phrases[phrase - 1].end } else { r.phrases[phrase].start };
        let real = r.phrases[phrase].end.saturating_sub(last) as f64 / RATE;
        Duration::from_secs_f64(match self {
            Pause::None => 0.0,
            Pause::Seconds(s) => s,
            Pause::Real => real.min(LONGEST),
        })
    }

    pub fn describe(self) -> String {
        match self {
            Pause::None => "none".into(),
            Pause::Seconds(s) => format!("{s} s"),
            Pause::Real => "as in the recordings".into(),
        }
    }
}

/// The running engines, one process for all configurations that differ only in their names.
pub struct Pool {
    /// Whisper's tokenizer.json, for Murmur's test for everyday words.
    pub everyday: PathBuf,
    pub start_limit: Duration,
    pub clip_limit: Duration,
    engines: HashMap<String, (Engine, Started)>,
}

#[derive(Clone, Default)]
struct Started {
    load_s: f64,
    card_mb: Option<f64>,
    card_before_mb: Option<f64>,
}

impl Pool {
    pub fn new(everyday: &Path) -> Pool {
        Pool {
            everyday: everyday.into(),
            start_limit: Duration::from_secs(300),
            clip_limit: Duration::from_secs(60),
            engines: HashMap::new(),
        }
    }

    fn start(&mut self, config: &Config, watch: &Watch) -> Fallible<()> {
        let key = config.process();
        if self.engines.get(&key).is_some_and(|e| e.0.alive()) {
            return Ok(());
        }
        self.engines.remove(&key);
        let card_before_mb = watch.card_memory();
        let began = Instant::now();
        let (engine, _) = Engine::start(config, &self.everyday, self.start_limit)?;
        let load_s = began.elapsed().as_secs_f64();
        self.engines.insert(key, (engine, Started { load_s, card_mb: None, card_before_mb }));
        Ok(())
    }

    fn of(&mut self, config: &Config) -> Fallible<&mut (Engine, Started)> {
        self.engines.get_mut(&config.process()).ok_or_else(|| "the engine is gone".into())
    }

    /// Ends all engines.
    pub fn clear(&mut self) {
        self.engines.clear();
    }
}

pub struct Plan<'a> {
    pub set: &'a Set,
    pub lists: &'a Lists,
    pub contestants: &'a [Contestant],
    pub repeats: usize,
    /// Calls right after loading, on phrases of all lengths. They are made again when all engines
    /// are ready, because the first ones have waited for the others by then.
    pub warm: usize,
    pub pause: Pause,
    /// Only the first recordings; 0 for all.
    pub recordings: usize,
    pub until: Option<Instant>,
    /// What else keeps the computer busy, on purpose.
    pub load: &'a str,
}

impl Plan<'_> {
    /// How long a call may take: never past the end of the session.
    fn limit(&self, most: Duration) -> Duration {
        let left = self.until.map(|t| t.saturating_duration_since(Instant::now()));
        left.map_or(most, |left| left.max(Duration::from_secs(1)).min(most))
    }
}

/// Where the lines go. Files inside a repository are refused.
pub struct Results {
    file: std::fs::File,
    pub lines: Vec<Value>,
}

impl Results {
    pub fn create(path: &Path) -> Fallible<Results> {
        let error = |e: std::io::Error| format!("{}: {e}", path.display());
        let path = std::path::absolute(path).map_err(error)?;
        let folder = path.parent().ok_or("not a file name")?;
        // `x/../y` is inside y, whatever x is
        let folder = folder.canonicalize().map_err(error)?;
        if folder.ancestors().any(|f| f.join(".git").exists()) {
            return Err("results hold transcripts, so they must be outside the repository".into());
        }
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&path);
        Ok(Results { file: file.map_err(error)?, lines: vec![] })
    }

    pub fn write(&mut self, line: Value) -> Fallible<()> {
        writeln!(self.file, "{line}").map_err(|e| format!("the results: {e}"))?;
        self.lines.push(line);
        Ok(())
    }
}

/// Phrases of all lengths, spread evenly.
fn warm_ups(set: &Set, phrases: &[(usize, usize)], count: usize) -> Vec<(usize, usize)> {
    let mut sorted = phrases.to_vec();
    sorted.sort_by_key(|&(r, p)| set.recordings[r].phrases[p].len());
    let count = count.min(sorted.len());
    let last = sorted.len().saturating_sub(1);
    (0..count).map(|i| sorted[last * i / (count - 1).max(1)]).collect()
}

/// Whose turn it is: everybody starts equally often, and in every other turn the order is
/// reversed, so that nobody always works right after the same other engine.
fn turn(count: usize, turn: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).map(|i| (i + turn / 2) % count).collect();
    if turn % 2 == 1 {
        order.reverse();
    }
    order
}

pub fn run(pool: &mut Pool, watch: &Watch, plan: &Plan, out: &mut Results) -> Fallible<()> {
    let set = plan.set;
    let mut phrases = set.phrases();
    if plan.recordings > 0 {
        phrases.retain(|p| p.0 < plan.recordings);
    }
    let started = now(false);
    let mut alive: Vec<bool> = vec![];
    let mut errors = vec![];
    let mut contestants = vec![];
    let mut given: Vec<Given> = vec![];
    let warm = warm_ups(set, &phrases, plan.warm);
    for c in plan.contestants {
        let mut ready = || -> Fallible<Value> {
            let names = plan.lists.given(set, &c.config)?;
            pool.start(&c.config, watch)?;
            let most = pool.clip_limit;
            let (engine, state) = pool.of(&c.config)?;
            let list = engine.names(&c.name, &names, c.config.how())?;
            for &(r, p) in &warm {
                engine.clip(&c.name, set.sound(&set.recordings[r].phrases[p]), plan.limit(most))?;
            }
            if state.card_mb.is_none() {
                state.card_mb = watch.card_memory();
            }
            let about = json!({
                "name": c.name,
                "config": c.config.text,
                "names": names.names.len(),
                "said": names.said.len(),
                "list": list,
                "load_s": state.load_s,
                "card_mb": state.card_mb.zip(state.card_before_mb).map(|(a, b)| a - b),
                "card_before_mb": state.card_before_mb,
            });
            given.push(names);
            Ok(about)
        };
        match ready() {
            Ok(about) => {
                contestants.push(about);
                alive.push(true);
            }
            Err(error) => {
                errors.push(json!({"event": "error", "name": c.name, "error": clean(&error)}));
                contestants.push(json!({"name": c.name, "config": c.config.text}));
                given.push(Given::default());
                alive.push(false);
            }
        }
    }
    for (k, &(r, p)) in warm.iter().enumerate() {
        for i in turn(plan.contestants.len(), k) {
            if !alive[i] {
                continue;
            }
            let c = &plan.contestants[i];
            let sound = set.sound(&set.recordings[r].phrases[p]);
            let limit = plan.limit(pool.clip_limit);
            if let Err(error) = pool.of(&c.config).and_then(|e| e.0.clip(&c.name, sound, limit)) {
                alive[i] = false;
                errors.push(json!({"event": "error", "name": c.name, "error": clean(&error)}));
            }
        }
    }
    let used: Vec<&str> = set.recordings[..]
        .iter()
        .enumerate()
        .filter(|(i, _)| plan.recordings == 0 || *i < plan.recordings)
        .map(|(_, r)| &r.id[..])
        .collect();
    out.write(json!({
        "event": "session",
        "started": started,
        "set": set.name,
        "recordings": used,
        "repeats": plan.repeats,
        "warm": 2 * warm.len(),
        "pause": plan.pause.describe(),
        "load": plan.load,
        "contestants": contestants,
    }))?;
    for error in errors {
        out.write(error)?;
    }

    let mut complete = true;
    'runs: for run in 0..plan.repeats {
        // Fresh name lists: in real use a phrase is new, so no engine may remember its answers.
        // The warm-up phrases come again in the first run, so that one needs them too.
        for (i, c) in plan.contestants.iter().enumerate() {
            if alive[i] {
                let done =
                    pool.of(&c.config).and_then(|e| e.0.names(&c.name, &given[i], c.config.how()));
                if let Err(error) = done {
                    alive[i] = false;
                    let error = clean(&error);
                    out.write(json!({"event": "error", "name": c.name, "error": error}))?;
                }
            }
        }
        for (k, &(r, p)) in phrases.iter().enumerate() {
            if plan.until.is_some_and(|until| Instant::now() > until) {
                complete = false;
                break 'runs;
            }
            let recording = &set.recordings[r];
            let sound = set.sound(&recording.phrases[p]);
            for i in turn(plan.contestants.len(), k + run) {
                if !alive[i] {
                    continue;
                }
                let c = &plan.contestants[i];
                std::thread::sleep(plan.pause.before(set, (r, p)));
                let (busy, card) = watch.now();
                let at = now(true);
                let began = Instant::now();
                let limit = plan.limit(pool.clip_limit);
                let engine = &mut pool.of(&c.config)?.0;
                let answer = engine.clip(&c.name, sound, limit);
                let trip = 1e3 * began.elapsed().as_secs_f64();
                let mut line = json!({
                    "event": "phrase",
                    "name": c.name,
                    "recording": recording.id,
                    "phrase": p,
                    "run": run,
                    "at": at,
                    "trip_ms": crate::util::round(trip, 3),
                    "cpu": busy.all.round(),
                    "cpu_others": busy.others.round(),
                });
                if let Some(card) = card {
                    line["card"] = card.used.into();
                    line["card_mhz"] = card.mhz.into();
                    line["card_state"] = card.state.into();
                    line["card_watts"] = card.watts.into();
                }
                match answer {
                    Ok(answer) => {
                        line["ms"] = crate::util::round(answer["ms"].as_f64().unwrap(), 3).into();
                        line["text"] = answer["text"].clone();
                        line["retries"] = answer["retries"].clone();
                    }
                    Err(error) => {
                        line["error"] = clean(&error).into();
                        alive[i] = engine.alive();
                    }
                }
                out.write(line)?;
            }
        }
    }
    let mut memory = json!({});
    for c in plan.contestants {
        if let Ok((engine, _)) = pool.of(&c.config) {
            memory[&c.name] = json!(peak_memory(engine.pid));
        }
    }
    let (programs, on_card) = watch.programs();
    out.write(json!({
        "event": "end",
        "ended": now(false),
        "complete": complete,
        "memory_mb": memory,
        "other_programs": programs,
        "other_programs_on_card": on_card,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_starts_equally_often() {
        for count in 1..5 {
            let mut first = vec![0; count];
            let mut before = std::collections::HashSet::new();
            for t in 0..2 * count {
                let order = turn(count, t);
                first[order[0]] += 1;
                before.extend(order.windows(2).map(|w| (w[0], w[1])));
                let mut all = order.clone();
                all.sort();
                assert!(all.into_iter().eq(0..count));
            }
            assert_eq!(first, vec![2; count]);
            // each neighbour comes first as well as last
            assert!(before.iter().all(|&(a, b)| before.contains(&(b, a))));
        }
    }

    #[test]
    fn warm_ups_have_all_lengths() {
        let phrases = [0..3000, 3000..4000, 4000..9000, 9000..11000];
        let recording = json!({"id": "a", "start": 0, "samples": 11000, "text": "",
            "phrases": phrases.map(|p| [p.start, p.end])});
        let folder = std::env::temp_dir().join(format!("bench-warm-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let json = json!({"set": "x", "recordings": [recording]}).to_string();
        std::fs::write(folder.join("set.json"), json).unwrap();
        let set = Set::without_audio(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        let set = set.unwrap();
        let places = |count| -> Vec<usize> {
            warm_ups(&set, &set.phrases(), count).into_iter().map(|p| p.1).collect()
        };
        assert_eq!(places(8), [1, 3, 0, 2]); // more than there are phrases
        assert_eq!((places(2), places(1), places(0)), (vec![1, 2], vec![1], vec![]));
    }

    #[test]
    fn pauses() {
        assert_eq!(Pause::parse("0"), Ok(Pause::None));
        assert_eq!(Pause::parse("2.5"), Ok(Pause::Seconds(2.5)));
        assert_eq!(Pause::parse("real"), Ok(Pause::Real));
        assert!(Pause::parse("-1").is_err() && Pause::parse("x").is_err());
    }

    #[test]
    fn transcripts_stay_out_of_the_repository() {
        let inside = Path::new(env!("CARGO_MANIFEST_DIR")).join("x.jsonl");
        assert!(Results::create(&inside).err().unwrap().contains("outside"));
        assert!(!inside.exists());
    }
}
