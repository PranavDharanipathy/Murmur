//! The engine's side: does one job after the other, on the thread that opened the engine.

use crate::path::{Answer, Job, Kind};

/// What the live path needs from an engine. `sound` is always the whole phrase so far, or the
/// whole part of a long one.
pub trait Engine {
    /// The next sound belongs to another phrase or part.
    fn begin(&mut self) {}

    /// The text so far, while the person talks.
    fn ahead(&mut self, sound: &[f32]) -> Result<String, String>;

    /// The text after the last sound. In a hurry it may be a text that is not checked to the
    /// end; then the second value is false, and `finish` gives the checked one.
    fn first(&mut self, sound: &[f32], hurry: bool) -> Result<(String, bool), String>;

    fn finish(&mut self) -> Result<String, String>;

    /// The final text.
    fn settle(&mut self, sound: &[f32]) -> Result<String, String>;

    /// Tiny work, finished when this returns.
    fn awake(&mut self) -> Result<(), String> {
        Ok(())
    }
}

impl<E: Engine + ?Sized> Engine for Box<E> {
    fn begin(&mut self) {
        (**self).begin();
    }
    fn ahead(&mut self, sound: &[f32]) -> Result<String, String> {
        (**self).ahead(sound)
    }
    fn first(&mut self, sound: &[f32], hurry: bool) -> Result<(String, bool), String> {
        (**self).first(sound, hurry)
    }
    fn finish(&mut self) -> Result<String, String> {
        (**self).finish()
    }
    fn settle(&mut self, sound: &[f32]) -> Result<String, String> {
        (**self).settle(sound)
    }
    fn awake(&mut self) -> Result<(), String> {
        (**self).awake()
    }
}

pub struct Worker<E, C> {
    pub engine: E,
    clock: C,
    of: (u64, usize),
    /// Seconds that writing a phrase takes at the moment; slow ones count for a while.
    usual: f64,
    /// Calls that failed in a row.
    pub failed: usize,
}

impl<E: Engine, C: Fn() -> f64> Worker<E, C> {
    pub fn new(engine: E, clock: C) -> Worker<E, C> {
        Worker { engine, clock, of: (0, 0), usual: 0.0, failed: 0 }
    }

    /// Does a job and sends one answer, or two if the first text was not checked to the end.
    pub fn run(&mut self, job: &Job, mut send: impl FnMut(Answer)) {
        let began = (self.clock)();
        if job.kind != Kind::Awake && self.of != (job.phrase, job.part) {
            self.of = (job.phrase, job.part);
            self.engine.begin();
        }
        let mut done = true;
        let mut text = match job.kind {
            Kind::Awake => self.engine.awake().map(|()| String::new()),
            Kind::Ahead => self.engine.ahead(&job.sound),
            Kind::Settle | Kind::Cut => self.engine.settle(&job.sound),
            Kind::First => {
                let hurry = began + self.usual > job.by;
                self.engine.first(&job.sound, hurry).map(|(text, checked)| {
                    done = checked;
                    text
                })
            }
        };
        if !done {
            send(self.answer(job, text, false, began));
            text = self.engine.finish();
        }
        self.failed = if text.is_err() { self.failed + 1 } else { 0 };
        let answer = self.answer(job, text, true, began);
        if matches!(job.kind, Kind::Ahead | Kind::First) {
            self.usual = (answer.ended - began).max(0.7 * self.usual);
        }
        send(answer);
    }

    fn answer(&self, job: &Job, text: Result<String, String>, done: bool, began: f64) -> Answer {
        Answer {
            kind: job.kind,
            phrase: job.phrase,
            part: job.part,
            turn: job.turn,
            heard: job.sound.len(),
            text,
            done,
            began,
            ended: (self.clock)(),
        }
    }
}
