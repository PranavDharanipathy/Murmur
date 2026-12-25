//! The live path in real time: one thread for the engine, and the caller's thread for sound,
//! deadlines and texts. Sound comes from a third one, a microphone or a replay.

use crate::hear::{Detector, Room};
use crate::path::{Answer, Counts, Event, Job, Path, Rules};
use crate::work::{Engine, Worker};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// Seconds since the program began to work.
#[derive(Clone, Copy)]
pub struct Clock(Instant);

impl Clock {
    pub fn start() -> Clock {
        Clock(Instant::now())
    }
    pub fn now(self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
    /// Sleeps until then, if that is not over.
    pub fn sleep_until(self, at: f64) {
        std::thread::sleep(Duration::from_secs_f64((at - self.now()).max(0.0)));
    }
}

pub enum Message {
    Ready,
    /// One block, and when its last sample arrived.
    Sound(Vec<f32>, f64),
    Answer(Answer),
    /// Something the person should know; the work goes on.
    Trouble(String),
    /// The engine can't be used any more.
    Broken(String),
    /// No more sound will come.
    Stop,
}

/// Opens the engine, on the thread that will use it.
pub type Open = Box<dyn FnMut() -> Result<Box<dyn Engine>, String> + Send>;

/// Calls that fail in a row before the engine is opened again.
const FAILURES: usize = 3;
/// Seconds after which an engine that says nothing is mentioned, and given up when all else is
/// done.
const SLOW: f64 = 5.0;
const HANGS: f64 = 60.0;

pub struct Runner {
    pub clock: Clock,
    jobs: Sender<Job>,
    pub sender: Sender<Message>,
    inbox: Receiver<Message>,
}

impl Runner {
    /// Waits until the engine can work.
    pub fn open(mut open: Open, clock: Clock) -> Result<Runner, String> {
        let (jobs, todo) = channel::<Job>();
        let (sender, inbox) = channel();
        let out = sender.clone();
        std::thread::spawn(move || {
            // if nobody listens any more, the jobs end too
            let tell = |m| out.send(m).unwrap_or(());
            loop {
                let engine = match open() {
                    Ok(engine) => engine,
                    Err(e) => return tell(Message::Broken(e)),
                };
                tell(Message::Ready);
                let mut worker = Worker::new(engine, || clock.now());
                while worker.failed < FAILURES {
                    let Ok(job) = todo.recv() else { return };
                    worker.run(&job, |a| tell(Message::Answer(a)));
                }
                // the engine ends here: its memory on the card must be free for the next one
            }
        });
        match inbox.recv() {
            Ok(Message::Ready) => Ok(Runner { clock, jobs, sender, inbox }),
            Ok(Message::Broken(e)) => Err(e),
            _ => Err("the engine did not start".into()),
        }
    }

    /// Works on the sound that comes in until `Stop`, and then until every text is written.
    pub fn listen(
        &self,
        rules: Rules,
        detector: &mut Detector,
        mut show: impl FnMut(Event),
    ) -> Result<Counts, String> {
        let mut path = Path::new(rules, self.clock.now());
        let mut room = Room::default();
        let (mut busy, mut told, mut closing) = (None::<f64>, false, None::<f64>);
        loop {
            let now = self.clock.now();
            if closing.is_some() && path.is_idle() && busy.is_none() {
                return Ok(path.counts);
            }
            let wait = path.wake_at(busy.is_none()).map_or(1.0, |at| (at - now).clamp(0.0, 1.0));
            let mut next = match self.inbox.recv_timeout(Duration::from_secs_f64(wait)) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Err("the engine is gone".into()),
            };
            // Everything that has arrived comes first, so that a job never misses sound
            while let Some(message) = next {
                match message {
                    Message::Sound(block, at) => {
                        let speech = detector.speech(&block);
                        let stirs = room.stirs(&block) || speech > 0.2;
                        path.sound(&block, speech, stirs, at);
                    }
                    Message::Answer(a) => {
                        busy = busy.filter(|_| !a.done);
                        path.answer(a);
                    }
                    Message::Trouble(e) => show(Event::Trouble(e)),
                    Message::Broken(e) => return Err(e),
                    Message::Stop => {
                        path.close(self.clock.now());
                        closing = Some(self.clock.now());
                    }
                    Message::Ready => {}
                }
                next = self.inbox.try_recv().ok();
            }
            let now = self.clock.now();
            path.time(now);
            if busy.is_none()
                && let Some(job) = path.job(now)
            {
                (busy, told) = (Some(now), false);
                self.jobs.send(job).map_err(|_| "the engine is gone")?;
            }
            if let Some(since) = busy.filter(|since| now - since > SLOW && !told) {
                told = true;
                let text = format!("the engine has not answered for {:.0} s", now - since);
                show(Event::Trouble(text));
            }
            if closing.is_some_and(|c| now - c.max(busy.unwrap_or(c)) > HANGS) {
                return Err("the engine does not answer".into());
            }
            for mut event in path.events.drain(..) {
                if let Event::Text(text) = &mut event {
                    text.at = self.clock.now(); // now it is shown; it was written before
                }
                show(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hear::tests::voice;
    use crate::path::{BLOCK, Show};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    /// Its final texts fail, and its first ones too if it is `broken`.
    struct Fails {
        broken: bool,
        never: bool,
        /// Told about every draft.
        drafts: Sender<()>,
    }

    impl Engine for Fails {
        fn ahead(&mut self, _: &[f32]) -> Result<String, String> {
            let _ = self.drafts.send(());
            if self.broken { Err("broken".into()) } else { Ok("hello".into()) }
        }
        fn first(&mut self, sound: &[f32], _: bool) -> Result<(String, bool), String> {
            self.ahead(sound).map(|text| (text, true))
        }
        fn finish(&mut self) -> Result<String, String> {
            unreachable!()
        }
        fn settle(&mut self, sound: &[f32]) -> Result<String, String> {
            if self.never { Err("broken".into()) } else { self.ahead(sound) }
        }
    }

    /// Hears a phrase that ends once it has a draft. `engine` says for each engine that is
    /// opened whether it is broken, and whether it never writes a final text. Returns the texts and how often the engine
    /// was opened. After each message about a failure some time passes.
    fn hear(engine: fn(usize) -> (bool, bool)) -> (Vec<crate::path::Shown>, Vec<f64>, usize) {
        let clock = Clock::start();
        let opened = Arc::new(AtomicUsize::new(0));
        let count = opened.clone();
        let (drafts, drafted) = channel();
        let open: Open = Box::new(move || {
            let (broken, never) = engine(count.fetch_add(1, Relaxed));
            Ok(Box::new(Fails { broken, never, drafts: drafts.clone() }))
        });
        let runner = Runner::open(open, clock).unwrap();
        let say = move |sender: &Sender<Message>, sound: Vec<f32>| {
            for block in sound.chunks(BLOCK) {
                sender.send(Message::Sound(block.to_vec(), clock.now())).unwrap();
            }
        };
        say(&runner.sender, voice(16));
        let sender = runner.sender.clone();
        std::thread::spawn(move || {
            drafted.recv().unwrap();
            say(&sender, vec![0.0; 12 * BLOCK]);
            sender.send(Message::Stop).unwrap();
        });
        let (mut texts, mut troubles) = (vec![], vec![]);
        let rules = Rules { awake: None, ..Rules::murmur() };
        let show = |event| match event {
            Event::Text(text) => texts.push(text),
            Event::Trouble(_) => {
                clock.sleep_until(clock.now() + 0.002);
                troubles.push(clock.now());
            }
        };
        runner.listen(rules, &mut Detector::open().unwrap(), show).unwrap();
        (texts, troubles, opened.load(Relaxed))
    }

    #[test]
    fn an_engine_that_keeps_failing_is_opened_again() {
        let (texts, troubles, opened) = hear(|n| (n == 0, false));
        assert_eq!((opened, troubles.len()), (2, FAILURES));
        let last = texts.last().unwrap();
        assert_eq!((last.kind, last.text.as_str()), (Show::Final, "hello"));
    }

    #[test]
    fn a_text_has_the_time_when_it_is_shown_not_when_it_was_written() {
        // the draft becomes the final text together with the message about the last failure
        let (texts, troubles, _) = hear(|_| (false, true));
        let last = texts.last().unwrap();
        assert_eq!((last.kind, last.text.as_str()), (Show::Final, "hello"));
        assert!(last.at >= *troubles.last().unwrap());
    }
}
