//! Compares names with and without `keep_known` on real sound, and tries values of `give_known`.
//!
//! known MODEL_FOLDER SET_FOLDER OUT.jsonl [+N] [once] [show]
//!     A set may have its own "list" of names with ways. Without one the list is that of the names
//!     test, with N more names that nobody says. OUT has words from the recordings: keep it out
//!     of the repository. `once` tries only the setting in use, for final sets, and `show`
//!     prints what replaced common names: only for sentences that are nobody's.
//!     Needs `--features engine`.

#[cfg(not(feature = "engine"))]
fn main() {
    eprintln!("build this with --features engine");
}

#[cfg(feature = "engine")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    run::run()
}

#[cfg(feature = "engine")]
mod run {
    use nano::engine::{Engine, Files, MOST, PROMPT};
    use nano::model::{TEXTS, TILES};
    use nano::tokenizer::Tokenizer;
    use serde_json::{Value, json};
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::convert::Infallible;
    use std::io::Write;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::Instant;
    use words::correct::{Names, Room, score_in_steps};
    use words::errors::WordErrors;
    use words::known::KnownNames;
    use words::names::NameLists;
    use words::normalizer::normalize;

    type Fallible<T> = Result<T, Box<dyn std::error::Error>>;
    const ROOM: Room =
        Room { longest: MOST, texts: TEXTS, pieces: 16 * TILES, extra: PROMPT.len() + 1 };
    const EXTRA: &str = include_str!("names.rs");

    struct Row {
        recording: usize,
        text: String,
        scores: HashMap<String, f32>,
    }

    fn count(text: &str, name: &str) -> usize {
        let (text, name) = (format!(" {text} ").replace(' ', "  "), name.replace(' ', "  "));
        text.matches(&format!(" {name} ")).count()
    }

    fn part(mut v: Vec<f64>, share: f64) -> f64 {
        v.sort_by(f64::total_cmp);
        v[((v.len() - 1) as f64 * share).round() as usize]
    }

    pub fn run() -> Fallible<()> {
        let mut args: Vec<String> = std::env::args().skip(1).collect();
        let more = args.iter().find_map(|a| a.strip_prefix('+')).map_or(Ok(0), str::parse)?;
        let (once, show) = (args.iter().any(|a| a == "once"), args.iter().any(|a| a == "show"));
        args.retain(|a| !a.starts_with('+') && a != "once" && a != "show");
        let [model, folder, out] = &args[..] else {
            return Err("usage: known MODEL_FOLDER SET_FOLDER OUT.jsonl [+N]".into());
        };
        let (model, folder) = (Path::new(model), Path::new(folder));
        let set: Value = serde_json::from_slice(&std::fs::read(folder.join("set.json"))?)?;
        let name = set["set"].as_str().ok_or("the set has no name")?;
        let audio = std::fs::read(folder.join("audio.bin"))?;
        let audio: Vec<f32> =
            audio.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let recordings = set["recordings"].as_array().ok_or("no recordings")?;
        let refs: Vec<String> =
            recordings.iter().map(|r| normalize(r["text"].as_str().unwrap_or(""))).collect();

        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let mut list: Vec<(String, Vec<String>)> = match set["list"].as_array() {
            Some(rows) => rows
                .iter()
                .map(|r| (text(&r[0]), r[1].as_array().into_iter().flatten().map(text).collect()))
                .collect(),
            None => {
                let lists = NameLists::open(
                    &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lab/murmur"),
                )?;
                let said = lists.pronunciations(name)?;
                let ways = |n: &String| said.iter().find(|s| s.0 == *n).map(|s| s.1.clone());
                let all = lists.expected(name)?;
                all.iter().map(|n| (n.clone(), ways(n).unwrap_or_default())).collect()
            }
        };
        let mut used: HashSet<String> = list.iter().map(|n| normalize(&n.0)).collect();
        used.extend(refs.iter().flat_map(|r| r.split(' ').map(String::from)));
        let at = EXTRA.find("Abernathy").ok_or("no extra names")?;
        let extra = EXTRA[at..].split('"').next().unwrap_or("").split([' ', '\\', '\n', '\r']);
        let extra = extra.filter(|n| !n.is_empty() && used.insert(normalize(n))).take(more);
        list.extend(extra.map(|n| (n.to_string(), vec![])));

        let tokenizer = Rc::new(Tokenizer::load(&model.join("tokenizer.json"))?);
        let make = |keep: bool| {
            let t = tokenizer.clone();
            // as in the live app
            let mut names = Names::new(&list, move |w: &str| t.encode(w).len() == 1);
            if keep {
                let common = KnownNames::common();
                names.keep_known(move |n| common.has(n));
            }
            names
        };
        let start = Instant::now();
        let common = KnownNames::common();
        let load_ms = 1e3 * start.elapsed().as_secs_f64();
        let engine = RefCell::new(Engine::open(&Files::of(model))?);
        let asked = RefCell::new(HashMap::new());
        let fit = |texts: &[String]| -> Result<Vec<f32>, String> {
            let run = |t: &[&[u32]]| engine.borrow_mut().fit(t).map_err(|e| e.to_string());
            let scores = score_in_steps(texts, ROOM, |t| tokenizer.encode(t), run)?;
            asked.borrow_mut().extend(texts.iter().cloned().zip(scores.iter().copied()));
            Ok(scores)
        };
        let ways = [make(false), make(true)];
        let (mut rows, mut spent) = (vec![], [vec![], vec![]]);
        let number = |v: &Value| v.as_u64().map(|n| n as usize).ok_or("a number is missing");
        let mut file = std::fs::File::create(out)?;
        for (recording, r) in recordings.iter().enumerate() {
            let start = number(&r["start"])?;
            for p in r["phrases"].as_array().ok_or("no phrases")? {
                let sound = &audio[start + number(&p[0])?..start + number(&p[1])?];
                let ids = engine.borrow_mut().spoken(sound)?;
                let text = tokenizer.decode(&ids, true).trim().to_string();
                asked.borrow_mut().clear();
                let mut best = [f64::MAX; 2];
                for round in 0..6 {
                    let k = (round + round / 2 + rows.len()) % 2;
                    let start = Instant::now();
                    ways[k].fix(&text, fit)?;
                    best[k] = best[k].min(1e3 * start.elapsed().as_secs_f64());
                }
                (0..2).for_each(|k| spent[k].push(best[k]));
                let scores = asked.take();
                writeln!(file, "{}", json!({"recording": recording, "text": text, "ms": best}))?;
                rows.push(Row { recording, text, scores });
            }
        }

        println!("{name}: {} phrases, {} names on the list", rows.len(), list.len());
        println!("reading the common names once: {load_ms:.2} ms");
        for (k, way) in ["without keep_known", "with keep_known"].iter().enumerate() {
            let v = &spent[k];
            println!(
                "{way}: adds {:.3} ms typical, {:.3} slowest 5%, {:.3} slowest",
                part(v.clone(), 0.5),
                part(v.clone(), 0.95),
                part(v.clone(), 1.0)
            );
        }
        let own = set["recordings"][0]["listed"].is_boolean();
        let missing = RefCell::new(0);
        let line = |label: &str, names: Option<&Names<_>>| {
            let mut hyps = vec![vec![]; refs.len()];
            let mut losses = vec![];
            for row in &rows {
                let fixed = match names {
                    None => row.text.clone(),
                    Some(names) => {
                        let score = |t: &String| {
                            row.scores.get(t).copied().unwrap_or_else(|| {
                                *missing.borrow_mut() += 1;
                                f32::NAN
                            })
                        };
                        let Ok(f) = names.fix(&row.text, |t| {
                            Ok::<Vec<f32>, Infallible>(t.iter().map(score).collect())
                        });
                        for c in &f.changes {
                            if common.has(&c.heard) {
                                let good = count(&refs[row.recording], &normalize(&c.name)) > 0;
                                losses.push((good, c.loss.unwrap_or(0.0)));
                                if show {
                                    println!("    {} -> {} {good}", c.heard, c.name);
                                }
                            }
                        }
                        f.text
                    }
                };
                hyps[row.recording].push(fixed);
            }
            let hyps: Vec<String> = hyps.iter().map(|h| normalize(&h.join(" "))).collect();
            let (mut right, mut said, mut wrong) = (0, 0, 0);
            for (r, h) in refs.iter().zip(&hyps) {
                for (n, _) in &list {
                    let n = normalize(n);
                    let (a, b) = (count(r, &n), count(h, &n));
                    (said, right, wrong) =
                        (said + a, right + a.min(b), wrong + b.saturating_sub(a));
                }
            }
            let errors =
                WordErrors::of(refs.iter().map(|r| &r[..]).zip(hyps.iter().map(|h| &h[..])));
            print!(
                "{label:<26} listed names right {right:>3}/{said}, false {wrong:>3}, wrong words {:>3}",
                errors.total()
            );
            if own {
                // pairs: [common name said, listed name said] x [different sound, same sound]
                let mut good = [[0; 2]; 2];
                let mut all = [[0; 2]; 2];
                for (i, r) in recordings.iter().enumerate() {
                    let (s, l) = (
                        (r["kind"] == "same") as usize,
                        r["listed"].as_bool().unwrap_or(false) as usize,
                    );
                    all[s][l] += 1;
                    good[s][l] += (count(&hyps[i], &normalize(r["name"].as_str().unwrap_or("")))
                        > 0) as usize;
                }
                print!(
                    " | common kept {}/{}, rare right {}/{} | same sound: rare right {}/{}",
                    good[0][0], all[0][0], good[0][1], all[0][1], good[1][1], all[1][1]
                );
            }
            losses.sort_by(|a, b| a.1.total_cmp(&b.1));
            if !losses.is_empty() && names.is_some() {
                let show = |g: bool| {
                    losses
                        .iter()
                        .filter(|l| l.0 == g)
                        .map(|l| format!("{:.1}", l.1))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                print!(
                    " | common words replaced, loss if right [{}] if false [{}]",
                    show(true),
                    show(false)
                );
            }
            println!();
        };
        line("no list", None);
        line("without keep_known", Some(&ways[0]));
        if !once {
            let mut told = make(false);
            for give in [6.0, 9.0, 12.0, 15.0, 18.0, 21.0, 25.0, 30.0, 40.0, f32::INFINITY] {
                told.settings.give_told = give;
                line(&format!("give_told {give}"), Some(&told));
            }
        }
        let mut kept = make(true);
        line("with keep_known", Some(&kept));
        if once || show {
            return Ok(());
        }
        for give in
            [f32::NEG_INFINITY, -4.0, -2.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0]
        {
            kept.settings.give_known = give;
            line(&format!("keep_known, give {give}"), Some(&kept));
        }
        println!("texts without a saved score: {}", missing.borrow());
        Ok(())
    }
}
