//! Times single kernels on this card, with an invented sound.
//!
//! usage: engine MODEL_FOLDER shapes | profile
//! `shapes` tries all shapes of the matrix products, to choose those in `fastest` (model.rs) anew
//! for another card. `profile` shows what each kernel takes.

use nano::engine::{Engine, Files};
use nano::model::{PEN_SHAPED, SHAPED};
use std::path::Path;
use std::time::Instant;

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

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
            for &s in shapes {
                e.m.shapes.borrow_mut().insert(name, s);
                let run = e.m.gpu.record(|| if pen { e.m.next(mt, 0, 5) } else { e.m.hear(mt) })?;
                let ms = best_of(20, || {
                    e.m.gpu.replay(&run)?;
                    Ok(e.m.gpu.wait()?)
                })?;
                all.push((ms, format!("{s:?} {ms:.3}")));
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
        show(name, e.m.gpu.profile(|| e.m.hear(mt).and_then(|()| e.m.hear_keys(mt)))?);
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

fn main() -> Fallible<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, model, what] = &args[..] else {
        return Err("usage: engine MODEL_FOLDER shapes | profile".into());
    };
    let mut e = Engine::open(&Files::of(Path::new(model)))?;
    match &what[..] {
        "shapes" => shapes(&mut e),
        "profile" => profile(&mut e),
        _ => Err(format!("unknown: {what}").into()),
    }
}
