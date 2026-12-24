//! Compares the engine with numbers saved from the Python engine, and times it.
//!
//! usage: engine MODEL_FOLDER REFERENCE_FOLDER probe | text | live | profile | shapes | time [ROUNDS]
//! REFERENCE_FOLDER has audio.bin (float32 samples of all phrases), ref.json and tensors.bin.

use nano::engine::{Engine, Files, PROMPT};
use nano::model::{PEN_SHAPED, SHAPED};
use serde_json::Value;
use std::path::Path;
use std::time::Instant;

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

struct Phrase {
    audio: Vec<f32>,
    plain: Vec<u32>,
    python_ms: f64,
}

struct Reference {
    phrases: Vec<Phrase>,
    json: Value,
    tensors: Vec<u8>,
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

impl Reference {
    fn read(folder: &Path) -> Fallible<Reference> {
        let json: Value = serde_json::from_slice(&std::fs::read(folder.join("ref.json"))?)?;
        let audio = floats(&std::fs::read(folder.join("audio.bin"))?);
        let number = |x: &Value| x.as_u64().unwrap_or(0) as usize;
        let phrases = json["phrases"].as_array().ok_or("no phrases")?.iter().map(|p| {
            let at = number(&p["at"]);
            let plain = p["plain"].as_array().into_iter().flatten().map(|x| number(x) as u32);
            Phrase {
                audio: audio[at..at + number(&p["n"])].to_vec(),
                plain: plain.collect(),
                python_ms: p["ms"][1].as_f64().unwrap_or(0.0),
            }
        });
        let phrases = phrases.collect();
        Ok(Reference { phrases, tensors: std::fs::read(folder.join("tensors.bin"))?, json })
    }

    fn tensor(&self, name: &str) -> (Vec<f32>, usize) {
        let t = &self.json["tensors"][name];
        let shape: Vec<usize> = t["shape"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| x.as_u64().unwrap() as usize)
            .collect();
        let (at, count) = (t["at"].as_u64().unwrap() as usize, shape.iter().product::<usize>());
        (floats(&self.tensors[at..at + 4 * count]), *shape.last().unwrap())
    }
}

/// How far `ours` is from `theirs`, relative to the size of `theirs`.
fn compare(name: &str, ours: &[f32], theirs: &[f32]) {
    assert!(ours.len() >= theirs.len(), "{name}: {} numbers, not {}", ours.len(), theirs.len());
    let (mut off, mut all, mut worst) = (0f64, 0f64, 0f64);
    for (a, b) in ours.iter().zip(theirs) {
        let d = (*a as f64 - *b as f64).abs();
        off += d * d;
        all += (*b as f64).powi(2);
        worst = if d >= worst { d } else { worst };
    }
    let size = (all / theirs.len() as f64).sqrt();
    println!(
        "{name:>16}: off by {:.5} of its size {size:.4}, at most {worst:.4}",
        (off / all).sqrt()
    );
}

fn probe(e: &mut Engine, r: &Reference) -> Fallible<()> {
    for (i, p) in r.phrases.iter().enumerate() {
        if r.json["phrases"][i]["probe"] != true {
            continue;
        }
        println!("phrase {i}, {:.2} s", p.audio.len() as f64 / 16000.0);
        e.hear(&p.audio)?;
        let frames = p.audio.len() / 160;
        let (mut sound, mut stats) = (vec![0f32; frames * 128], vec![0f32; 256]);
        e.m.gpu.read(&e.m.sound, 0, &mut sound)?;
        e.m.gpu.read(&e.m.stats, 0, &mut stats)?;
        for (i, x) in sound.iter_mut().enumerate() {
            *x = (*x - stats[i % 128]) / stats[128 + i % 128];
        }
        compare("features", &sound, &r.tensor(&format!("{i}.features")).0);
        let mt = e.tiles().0;
        e.m.hear_start(mt)?;
        compare("sub", &e.numbers(|m| &m.x, 768)?, &r.tensor(&format!("{i}.sub")).0);
        for l in 0..24 {
            e.m.hear_layer(l, mt)?;
            if [0, 1, 8, 23].contains(&l) {
                let name = format!("{i}.layer{l}");
                compare(&name, &e.numbers(|m| &m.x, 768)?, &r.tensor(&name).0);
            }
        }
        let all: Vec<u32> = PROMPT.iter().chain(&p.plain).copied().collect();
        e.m.hear_end(mt)?;
        let picked = e.feed(0, &all)?;
        let logits = e.m.logits(all.len().div_ceil(16))?;
        let (theirs, _) = r.tensor(&format!("{i}.logits"));
        compare("logits", &logits, &theirs);
        let same = picked[5..].iter().zip(p.plain.iter().chain(&[3])).filter(|(a, b)| a == b);
        // The same sum of log probabilities from Python's scores
        let own = |(at, id): (usize, &u32)| {
            let row = &theirs[(PROMPT.len() - 1 + at) * 16384..][..16384];
            let top = row.iter().fold(f32::MIN, |a, &b| a.max(b)) as f64;
            let sum: f64 = row.iter().map(|&x| (x as f64 - top).exp()).sum();
            row[*id as usize] as f64 - top - sum.ln()
        };
        let python: f64 = p.plain.iter().chain(&[3]).enumerate().map(own).sum();
        let mut other = p.plain.clone();
        other[0] = 9;
        let fits = e.fit(&[&p.plain, &other])?;
        println!("fits: {fits:.3?}, from python's scores {python:.3}");
        println!("next pieces: {} of {} the same", same.count(), p.plain.len() + 1);
    }
    Ok(())
}

fn text(e: &mut Engine, r: &Reference) -> Fallible<()> {
    let mut same = 0;
    for (i, p) in r.phrases.iter().enumerate() {
        let ours = e.plain(&p.audio)?;
        if ours == p.plain {
            same += 1;
            continue;
        }
        let at = ours.iter().zip(&p.plain).take_while(|(a, b)| a == b).count();
        let (us, them) = (ours.get(at).unwrap_or(&3), p.plain.get(at).unwrap_or(&3));
        // How much more likely the engine finds its own piece than Python's
        let fed: Vec<u32> = PROMPT.iter().chain(&ours[..at]).copied().collect();
        e.feed(0, &fed)?;
        let logits = e.m.logits(fed.len().div_ceil(16))?;
        let row = &logits[(fed.len() - 1) * 16384..][..16384];
        println!(
            "phrase {i}: piece {at} of {} differs, score {:.3} against {:.3}",
            p.plain.len(),
            row[*us as usize],
            row[*them as usize]
        );
    }
    println!("{same} of {} phrases the same", r.phrases.len());
    Ok(())
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn report(name: &str, mut ms: Vec<f64>) {
    ms.sort_by(f64::total_cmp);
    let [half, slow, most] = [0.5, 0.95, 1.0].map(|p| percentile(&ms, p));
    println!("{name:>16}: {half:6.2} ms typical, {slow:6.2} slowest 5 %, {most:6.2} at most");
}

/// Finds the fastest shapes of the products (see `fastest` in model.rs) by timing whole runs.
fn shapes(e: &mut Engine) -> Fallible<()> {
    e.hear(&hum(16))?;
    let decoder = PEN_SHAPED.map(|s| s.0);
    for (name, _, shapes) in SHAPED.into_iter().chain(PEN_SHAPED) {
        let pen = decoder.contains(&name);
        for mt in if pen { 1..=6 } else { 1..=13 } {
            if pen {
                e.rows(mt * 16)?;
            }
            let mut all = vec![];
            for (&s, fused) in shapes.iter().flat_map(|s| [(s, true), (s, false)]) {
                if !fused && (pen || ["feed_down", "add"].contains(&name)) {
                    continue; // these have no norm, or always do it themselves
                }
                e.m.shapes.borrow_mut().insert(name, (s, fused));
                let run = e.m.gpu.record(|| if pen { e.m.next(mt, 0, 5) } else { e.m.hear(mt) })?;
                let ms = best_of(20, || {
                    e.m.gpu.replay(&run)?;
                    Ok(e.m.gpu.wait()?)
                })?;
                all.push((ms, format!("{s:?} {fused} {ms:.3}")));
            }
            e.m.shapes.borrow_mut().clear();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let text: Vec<String> = all.into_iter().map(|a| a.1).take(4).collect();
            println!("{name:>16} {mt:2} tiles: {}", text.join("   "));
        }
    }
    Ok(())
}

fn hum(seconds: usize) -> Vec<f32> {
    (0..seconds * 16000).map(|i| (i as f32 * 0.07).sin() * 0.1).collect()
}

/// As in live use: the engine hears the phrase so far every half second, and at the last sound
/// it checks that text.
fn live(e: &mut Engine, r: &Reference) -> Fallible<()> {
    let mut times: [Vec<f64>; 7] = Default::default();
    let (mut same_first, mut same) = (0, 0);
    for p in &r.phrases {
        let own = e.clip(&p.audio)?;
        let mut runs: Vec<[f64; 4]> = vec![];
        let mut texts = (vec![], vec![]);
        for _ in 0..3 {
            let (mut ahead, mut newest) = (0f64, 0f64);
            for end in (8000..p.audio.len()).step_by(8000) {
                let t = Instant::now();
                e.ahead(&p.audio[..end])?;
                newest = t.elapsed().as_secs_f64() * 1e3;
                ahead = ahead.max(newest);
            }
            let t = Instant::now();
            let mut w = e.first(&p.audio)?;
            texts.0 = w.text();
            let ms = t.elapsed().as_secs_f64() * 1e3;
            texts.1 = e.finish(&mut w)?;
            runs.push([ahead, ms, t.elapsed().as_secs_f64() * 1e3, newest + ms]);
        }
        for i in 0..4 {
            runs.sort_by(|a, b| a[i].total_cmp(&b[i]));
            times[i].push(runs[runs.len() / 2][i]);
            if i > 0 {
                times[3 + i].push(runs[0][i]);
            }
        }
        same_first += (texts.0 == own) as usize;
        same += (texts.1 == own) as usize;
    }
    let all = r.phrases.len();
    println!("first text = final text in {same_first} of {all}, final text = clip in {same}");
    // "had to wait": the last sound came just as a call to `ahead` began
    let names = ["while talking", "first text", "final text", "had to wait"];
    let best = ["best first", "best final", "best waited"];
    for (name, ms) in names.into_iter().chain(best).zip(times) {
        report(name, ms);
    }
    Ok(())
}

/// Best time of several runs, in milliseconds.
fn best_of(times: usize, mut work: impl FnMut() -> Fallible<()>) -> Fallible<f64> {
    let mut best = f64::MAX;
    for _ in 0..times {
        let t = Instant::now();
        work()?;
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
    }
    Ok(best)
}

fn profile(e: &mut Engine) -> Fallible<()> {
    let sound = hum(16);
    let t = Instant::now();
    while t.elapsed().as_secs() < 4 {
        e.hear(&sound)?; // the card needs a while to wake up
    }
    for seconds in [1, 2, 3, 5, 8, 12, 16] {
        let ms = best_of(30, || {
            e.hear(&sound[..seconds * 16000])?;
            Ok(e.m.gpu.wait()?)
        })?;
        println!("hearing {seconds:2} s: {ms:.2} ms");
    }
    for count in [1, 16, 32, 48, 64, 96] {
        let ms = best_of(60, || e.feed(6, &vec![9; count]).map(|_| ()).map_err(Into::into))?;
        println!("a step of {count:2} word pieces: {ms:.3} ms");
    }
    for (name, mt) in [("hearing 3.8 s", 3), ("hearing 16 s", 13)] {
        show(name, e.m.gpu.profile(|| e.m.hear(mt))?);
    }
    for mt in [1, 2, 6] {
        show(&format!("a step of {mt} tiles"), e.m.gpu.profile(|| e.m.next(mt, 0, 13))?);
    }
    Ok(())
}

fn show(name: &str, times: nano::gpu::Times) {
    println!("{name}: {:.3} ms in kernels", times.values().map(|t| t.0).sum::<f64>());
    for (kernel, (ms, count)) in times {
        println!("{kernel:>20} {count:3} x {:.4} = {ms:.3} ms", ms / count as f64);
    }
}

/// Whole phrases: plain and with drafts, the best and the middle one of some rounds each.
fn time(e: &mut Engine, r: &Reference, rounds: usize) -> Fallible<()> {
    let mut plain = vec![f64::MAX; r.phrases.len()];
    let mut ours = vec![(f64::MAX, 0, true); r.phrases.len()];
    let mut all = vec![vec![]; r.phrases.len()];
    for _ in 0..rounds {
        for (i, p) in r.phrases.iter().enumerate() {
            let t = Instant::now();
            let own = e.plain(&p.audio)?;
            plain[i] = plain[i].min(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            let text = e.clip(&p.audio)?;
            let ms = t.elapsed().as_secs_f64() * 1e3;
            all[i].push(ms);
            ours[i] = (ours[i].0.min(ms), e.steps, ours[i].2 && text == own);
        }
    }
    let same = ours.iter().filter(|o| o.2).count();
    println!("with drafts, {same} of {} texts are the same as without", ours.len());
    for (low, high) in [(0, 4), (4, 6), (6, 9), (9, 12), (12, 17)] {
        let of: Vec<usize> = (0..ours.len())
            .filter(|&i| (low..high).contains(&(r.phrases[i].audio.len() / 16000)))
            .collect();
        let mean = |f: &dyn Fn(usize) -> f64| {
            of.iter().map(|&i| f(i)).sum::<f64>() / of.len().max(1) as f64
        };
        println!(
            "{low:2} to {high:2} s: {:3} phrases, {:.1} pieces, {:.1} steps, {:.2} ms, plain {:.2} ms",
            of.len(),
            mean(&|i| r.phrases[i].plain.len() as f64),
            mean(&|i| ours[i].1 as f64),
            mean(&|i| ours[i].0),
            mean(&|i| plain[i])
        );
    }
    let mut worst: Vec<usize> = (0..ours.len()).collect();
    worst.sort_by(|&a, &b| ours[b].0.total_cmp(&ours[a].0));
    for &i in &worst[..8] {
        let p = &r.phrases[i];
        let (s, n) = (p.audio.len() as f64 / 16000.0, p.plain.len());
        println!(
            "slow: phrase {i}, {s:.1} s, {n} pieces, {} steps, {:.1} ms",
            ours[i].1, ours[i].0
        );
    }
    report("plain", plain);
    report("with drafts", ours.iter().map(|o| o.0).collect());
    let middle = |mut runs: Vec<f64>| {
        runs.sort_by(f64::total_cmp);
        runs[runs.len() / 2]
    };
    report("middle runs", all.into_iter().map(middle).collect());
    // The card slows down when it has nothing to do, and needs a while to wake up
    let mut rested = vec![];
    for i in (0..r.phrases.len()).step_by(r.phrases.len().div_ceil(10)) {
        std::thread::sleep(std::time::Duration::from_secs(3));
        let t = Instant::now();
        e.clip(&r.phrases[i].audio)?;
        rested.push(t.elapsed().as_secs_f64() * 1e3);
    }
    report("after a rest", rested);
    report("python, busy", r.phrases.iter().map(|p| p.python_ms).collect());
    Ok(())
}

fn main() -> Fallible<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, model, folder, what, more @ ..] = &args[..] else {
        return Err("usage: engine MODEL_FOLDER REFERENCE_FOLDER probe | text | live | profile | shapes | time [ROUNDS]".into());
    };
    let t = Instant::now();
    let mut e = Engine::open(&Files::of(Path::new(model)))?;
    println!("ready in {:.1} s", t.elapsed().as_secs_f64());
    let r = Reference::read(Path::new(folder))?;
    match &what[..] {
        "probe" => probe(&mut e, &r),
        "text" => text(&mut e, &r),
        "profile" => profile(&mut e),
        "shapes" => shapes(&mut e),
        "live" => live(&mut e, &r),
        "time" => {
            let rounds = more.first().map_or(Ok(3), |x| x.parse())?;
            time(&mut e, &r, rounds)
        }
        _ => Err(format!("unknown: {what}").into()),
    }
}
