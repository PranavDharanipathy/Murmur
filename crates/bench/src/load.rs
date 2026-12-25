//! Speed on a busy computer: the same phrases with the processor, the card or both busy.
//!
//! The load is made only by programs started here. Each ends by itself after a while, even if
//! this one is killed, and nothing starts while other work already uses the computer heavily.

use crate::engines::stop;
use crate::util::Fallible;
use crate::watch::others;
use nano::engine::{Engine, Files};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// No load lasts longer than this.
pub const LIMIT: Duration = Duration::from_secs(300);
pub const KINDS: [&str; 4] = ["idle", "processor", "graphics card", "both"];

/// Keeps one core busy.
pub fn burn_processor(time: Duration) {
    let end = Instant::now() + time;
    let mut x = 1u64;
    while Instant::now() < end {
        for _ in 0..100_000 {
            x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
        }
    }
}

/// Keeps the card busy by hearing a humming sound again and again. Says "ready" when it starts.
pub fn burn_card(model: &Path, time: Duration) -> Fallible<()> {
    let end = Instant::now() + time;
    let mut engine = Engine::open(&Files::of(model)).map_err(|e| e.to_string())?;
    let sound: Vec<f32> = (0..16 * 16000).map(|i| (i as f32 * 0.07).sin() * 0.1).collect();
    println!("ready");
    while Instant::now() < end {
        engine.hear(&sound).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Programs that make the load. They end when this is dropped.
pub struct Load(Vec<Child>);

impl Load {
    pub fn start(kind: &str, model: &str, time: Duration) -> Fallible<Load> {
        let this = std::env::current_exe().map_err(|e| e.to_string())?;
        let seconds = time.as_secs_f64().to_string();
        let start = |args: &[&str], out: Stdio| {
            let mut command = Command::new(&this);
            command.args(args).stdin(Stdio::null()).stdout(out);
            command.spawn().map_err(|e| format!("the load did not start: {e}"))
        };
        let mut load = Load(vec![]);
        if ["graphics card", "both"].contains(&kind) {
            let mut child = start(&["burn-card", model, &seconds], Stdio::piped())?;
            let out = child.stdout.take().unwrap();
            load.0.push(child);
            let mut line = String::new();
            BufReader::new(out).read_line(&mut line).map_err(|e| e.to_string())?;
            if line.trim() != "ready" {
                return Err("the load on the card did not start".into());
            }
        }
        if ["processor", "both"].contains(&kind) {
            for _ in 0..std::thread::available_parallelism().map_or(1, |n| n.get()) {
                load.0.push(start(&["burn", &seconds], Stdio::null())?);
            }
        }
        Ok(load)
    }

    /// Whether every one of the programs still runs, so that the load was there all the time.
    pub fn lasts(&mut self) -> bool {
        self.0.iter_mut().all(|p| matches!(p.try_wait(), Ok(None)))
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.0.iter_mut().for_each(stop);
    }
}

/// Waits up to ten minutes for other work to end.
pub fn wait_for_quiet(avoid: &[String]) -> Fallible<()> {
    for _ in 0..10 {
        let Some(reason) = others(avoid) else { return Ok(()) };
        println!("waiting: {reason}");
        std::thread::sleep(Duration::from_secs(60));
    }
    Err("other work kept running, so the test stopped".into())
}
