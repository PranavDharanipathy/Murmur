//! When to listen, when to write, when to show. No threads, no clock and no engine here: sound,
//! answers and the time come in, jobs and events go out, so everything can be tested exactly.
//!
//! While someone talks, the phrase so far is written and shown after every block of sound
//! (32 ms), so the whole text stands there as soon as the last block is written, before anyone
//! can know that it was the last. To save power it can also be written about every 0.2 s only.
//! At the first quiet block the phrase is written again, and shown if it is different. If the
//! engine is late, the newest draft is shown by the deadline and put right later. The final text
//! hears 6 quiet blocks and is ready before the pause (0.3 s) is certain; it is dropped if the
//! person talks on. A phrase without a pause is cut at its quietest place before the engine's
//! limit of 16 s, and the finished part stays as it is.

use crate::awake::{Awake, AwakeRules};
use crate::texts::{after, split_by_share, stuck};
use std::collections::VecDeque;

pub const RATE: usize = 16000;
pub use nano::voice::BLOCK;
pub const BLOCK_S: f64 = BLOCK as f64 / RATE as f64;
/// Blocks kept from before the speech was noticed.
const LEAD: usize = 7;
/// How often a job may fail before the newest draft is used instead.
const TRIES: usize = 2;

/// A phrase begins with a value of at least this.
pub const SPEECH: f32 = 0.5;

/// Quiet blocks in a row. Values from 0.35 to 0.5 continue a pause but do not start one.
pub fn quiet_after(speech: f32, quiet: usize) -> usize {
    if speech < 0.35 || (quiet > 0 && speech < SPEECH) { quiet + 1 } else { 0 }
}

#[derive(Clone, Debug)]
pub struct Rules {
    /// Write while the person talks, and show a first text before the pause is certain.
    pub early: bool,
    /// Show every draft while the person talks, and write one after every block of sound.
    pub captions: bool,
    /// Seconds between two drafts, and before the first one, without captions.
    pub every: f64,
    pub start: f64,
    /// The largest share of the time that drafts may take.
    pub share: f64,
    /// A draft is also written when the detector's value falls below this.
    pub fade: f32,
    /// Quiet blocks before the first text is written. More are safer and slower.
    pub first: usize,
    /// The first text hears this many more blocks, made from the last quiet one. A model may lose
    /// the last word when the sound stops dead.
    pub pad: usize,
    /// Such a draft counts as the first text if at most this many blocks follow it. 0: never.
    pub accept: usize,
    /// The newest draft is shown at the first quiet block if at most this many blocks follow
    /// it, and is then checked and put right like a late text. 0: never.
    pub instant: usize,
    /// The newest draft is shown this many seconds after the last sound, finished or not.
    pub deadline: f64,
    /// Quiet blocks that end a phrase, after which its final text is written, and that it hears.
    pub pause: usize,
    pub settle: usize,
    pub keep: usize,
    /// Seconds after which a phrase without a pause is cut.
    pub longest: f64,
    pub awake: Option<AwakeRules>,
}

impl Rules {
    /// The Rust engine: 8 to 12 ms per call.
    pub fn murmur() -> Rules {
        Rules {
            early: true,
            captions: true,
            every: 0.2,
            start: 0.0,
            share: 0.25,
            fade: 0.7,
            first: 1,
            pad: 0,
            accept: 0,
            instant: 2,
            deadline: 0.07,
            pause: 10,
            settle: 6,
            keep: 6,
            longest: 15.0,
            awake: Some(AwakeRules::default()),
        }
    }

    /// The old Python Murmur, as in murmur_live.py.
    pub fn python() -> Rules {
        let start = 0.35 - LEAD as f64 * BLOCK_S;
        let murmur = Rules::murmur();
        Rules {
            start,
            captions: false,
            accept: 2,
            instant: 0,
            deadline: 0.095,
            settle: 10,
            awake: None,
            ..murmur
        }
    }

    /// An engine that needs the whole pause, such as faster-whisper. It hears all of it.
    pub fn pause() -> Rules {
        Rules {
            early: false,
            captions: false,
            settle: 10,
            keep: 10,
            awake: None,
            ..Rules::murmur()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Tiny work that keeps the graphics card from falling asleep.
    Awake,
    /// A draft while the person talks.
    Ahead,
    First,
    /// The final text of a phrase, or of its last part.
    Settle,
    /// The final text of a part that was cut off a long phrase.
    Cut,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub kind: Kind,
    pub phrase: u64,
    pub part: usize,
    /// Goes up when the person talks on, so that late answers can be told apart.
    pub turn: u64,
    pub sound: Vec<f32>,
    /// When a first text must be there.
    pub by: f64,
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub kind: Kind,
    pub phrase: u64,
    pub part: usize,
    pub turn: u64,
    /// Samples heard.
    pub heard: usize,
    pub text: Result<String, String>,
    /// False: the engine is still checking this text, and another answer follows.
    pub done: bool,
    pub began: f64,
    pub ended: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    /// The text so far, while the person talks.
    Caption,
    First,
    /// Shown by the deadline; the end of the phrase may be missing.
    Late,
    /// Puts a late or unchecked first text right.
    Fixed,
    /// The finished part of a phrase that goes on.
    Part,
    /// Replaces everything shown for the phrase. Empty if there was no speech after all.
    Final,
}

#[derive(Clone, Debug)]
pub struct Shown {
    pub kind: Show,
    pub phrase: u64,
    pub text: String,
    pub at: f64,
    /// When the last sound arrived.
    pub last: f64,
    /// The phrase's first sample and the end of its last sound, counted from the start.
    pub from: usize,
    pub to: usize,
    /// Seconds the engine had been idle before it wrote this.
    pub rested: f64,
}

#[derive(Clone, Debug)]
pub enum Event {
    Text(Shown),
    Trouble(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    No,
    Wanted,
    Asked,
    Done,
}

/// A part that was cut off and is not written yet.
struct Cut {
    sound: Vec<f32>,
    /// The draft from before the cut, and which share of it belongs to this part.
    draft: String,
    share: f64,
    step: Step,
    tries: usize,
}

struct Phrase {
    id: u64,
    parts: Vec<String>,
    cut: Option<Cut>,
    sound: Vec<f32>,
    from: usize,
    to: usize,
    last: f64,
    quiet: usize,
    turn: u64,
    high: bool,
    fading: bool,
    /// Samples that the draft of the fading voice hears.
    faded: Option<usize>,
    accept: bool,
    due: f64,
    /// Samples given to the newest draft, when the last of them arrived, and samples heard by the
    /// one that is written.
    asked: usize,
    asked_at: f64,
    heard: usize,
    draft: String,
    first: Step,
    settle: Step,
    settled: Option<String>,
    tries: usize,
    shown: Option<String>,
    /// Characters of the text on the screen, also of one from before the person talked on.
    seen: usize,
    /// Some text of this phrase was on the screen, so it needs a final one, even an empty one.
    drawn: bool,
    /// The shown text may still be put right before the final one.
    open: bool,
    over: bool,
}

impl Phrase {
    /// The finished parts, then this.
    fn with(&self, rest: &str) -> String {
        let cut = self.cut.as_ref().map(|c| c.draft.as_str());
        let all = self.parts.iter().map(String::as_str).chain(cut).chain([rest]);
        all.map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ")
    }

    fn turn_back(&mut self) {
        self.turn += 1;
        (self.first, self.settle, self.settled, self.tries) = (Step::No, Step::No, None, 0);
        (self.shown, self.open, self.accept) = (None, false, false);
    }

    /// The samples that the final text hears.
    fn kept(&self, keep: usize) -> usize {
        self.sound.len() - (self.quiet.saturating_sub(keep) * BLOCK).min(self.sound.len())
    }

    fn cut_at(&mut self, at: usize) {
        let rest = self.sound.split_off(at);
        let sound = std::mem::replace(&mut self.sound, rest);
        let share = at as f64 / self.heard.max(at) as f64;
        let draft = std::mem::take(&mut self.draft);
        self.cut = Some(Cut { sound, draft, share, step: Step::Wanted, tries: 0 });
        (self.asked, self.heard, self.faded, self.due) = (0, 0, None, 0.0);
    }

    fn show(
        &mut self,
        kind: Show,
        text: String,
        sure: bool,
        at: f64,
        rested: f64,
    ) -> Option<Event> {
        if text.is_empty() {
            return None;
        }
        let kind = match &self.shown {
            None => kind,
            Some(old) if self.open && kind != Show::Late => {
                self.open = !sure;
                if *old == text {
                    return None;
                }
                Show::Fixed
            }
            Some(_) => return None,
        };
        self.open = !sure;
        self.shown = Some(text.clone());
        Some(self.event(kind, text, at, rested))
    }

    fn event(&mut self, kind: Show, text: String, at: f64, rested: f64) -> Event {
        (self.seen, self.drawn) = (text.chars().count(), true);
        let (phrase, last, from, to) = (self.id, self.last, self.from, self.to);
        Event::Text(Shown { kind, phrase, text, at, last, from, to, rested })
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Counts {
    pub drafts: usize,
    pub pokes: usize,
    pub failures: usize,
    /// Texts shown although the person then talked on.
    pub resumed: usize,
    pub work_s: f64,
}

pub struct Path {
    rules: Rules,
    lead: VecDeque<Vec<f32>>,
    /// In the order they were said. Only the last one may still go on.
    phrases: VecDeque<Phrase>,
    awake: Option<Awake>,
    samples: usize,
    next_id: u64,
    worked: f64,
    /// How long the engine had rested before the job it does now.
    rested: f64,
    pub events: VecDeque<Event>,
    pub counts: Counts,
}

impl Path {
    pub fn new(rules: Rules, now: f64) -> Path {
        Path {
            awake: rules.awake.map(|r| Awake::new(r, now)),
            rules,
            lead: VecDeque::new(),
            phrases: VecDeque::new(),
            samples: 0,
            next_id: 0,
            worked: now,
            rested: 0.0,
            events: VecDeque::new(),
            counts: Counts::default(),
        }
    }

    fn current(&mut self) -> Option<&mut Phrase> {
        self.phrases.back_mut().filter(|p| !p.over)
    }

    /// One block of sound that has just arrived. `speech` is the detector's value; `stirs` says
    /// that something can be heard, speech or not.
    pub fn sound(&mut self, block: &[f32], speech: f32, stirs: bool, at: f64) {
        self.samples += block.len();
        let samples = self.samples;
        if stirs && let Some(awake) = &mut self.awake {
            awake.stirred(at);
        }
        let rules = self.rules.clone();
        let Some(p) = self.current() else {
            self.lead.push_back(block.to_vec());
            if self.lead.len() > LEAD {
                self.lead.pop_front();
            }
            if speech >= SPEECH {
                self.begin(at);
                if let Some(awake) = &mut self.awake {
                    awake.wake(at);
                }
            }
            return;
        };
        p.sound.extend_from_slice(block);
        let was = p.quiet;
        p.quiet = quiet_after(speech, was);
        p.fading |= p.high && speech < rules.fade;
        p.high = speech >= rules.fade;
        if p.quiet == 0 {
            (p.last, p.to) = (at, samples);
            let resumed = was > 0 && p.shown.is_some();
            if was > 0 {
                p.turn_back();
            }
            self.counts.resumed += resumed as usize;
            self.cut_if_longer(rules.longest);
            return;
        }
        let mut shown = None;
        if p.quiet == rules.first && rules.early {
            p.first = Step::Wanted;
            // a draft of the fading voice heard the end
            let near = |n: usize| p.sound.len() - n <= rules.accept * BLOCK;
            if rules.accept > 0 && p.faded.is_some_and(near) {
                (p.first, p.accept) = (Step::Asked, true);
                if p.faded == Some(p.heard) {
                    p.first = Step::Done;
                    let text = p.with(&p.draft);
                    let shown = p.show(Show::First, text, true, at, 0.0);
                    self.events.extend(shown);
                    return;
                }
            }
            shown = p.show_instantly(rules.instant, at);
        }
        if p.quiet >= rules.settle.min(rules.pause) && p.settle == Step::No {
            p.settle = Step::Wanted;
        }
        let over = p.quiet >= rules.pause;
        p.over = over;
        self.events.extend(shown);
        if over {
            self.lead.clear();
            self.finish(at);
        }
    }

    fn begin(&mut self, at: f64) {
        let sound: Vec<f32> = self.lead.drain(..).flatten().collect();
        self.next_id += 1;
        self.phrases.push_back(Phrase {
            id: self.next_id,
            parts: vec![],
            cut: None,
            from: self.samples - sound.len(),
            to: self.samples,
            sound,
            last: at,
            quiet: 0,
            turn: 0,
            high: true,
            fading: false,
            faded: None,
            accept: false,
            due: at + self.rules.start,
            asked: 0,
            asked_at: at,
            heard: 0,
            draft: String::new(),
            first: Step::No,
            settle: Step::No,
            settled: None,
            tries: 0,
            shown: None,
            seen: 0,
            drawn: false,
            open: false,
            over: false,
        });
    }

    /// Cuts the newest phrase at a quiet place if it is longer than this.
    fn cut_if_longer(&mut self, seconds: f64) {
        let longest = (self.rules.longest * RATE as f64) as usize;
        let limit = (seconds * RATE as f64) as usize;
        for p in &mut self.phrases {
            if p.cut.is_none() && p.sound.len() >= limit {
                let end = longest.min(p.sound.len());
                let from = end.saturating_sub(4 * RATE + RATE / 2);
                p.cut_at(quietest(&p.sound, from, end.saturating_sub(RATE / 2)));
            }
        }
    }

    /// The time has come to look again: shows what is due.
    pub fn time(&mut self, now: f64) {
        let (deadline, rested) = (self.rules.deadline, self.rested);
        if let Some(p) = self.current()
            && p.waits_for_text()
            && now >= p.last + deadline
        {
            let text = p.with(&p.draft);
            let shown = p.show(Show::Late, text, false, now, rested);
            self.events.extend(shown);
        }
    }

    /// When `time` or `job` has something to do even if nothing else happens.
    pub fn wake_at(&mut self, idle: bool) -> Option<f64> {
        let deadline = self.rules.deadline;
        let late = self.current().filter(|p| p.waits_for_text()).map(|p| p.last + deadline);
        let poke = self.awake.as_ref().filter(|_| idle).and_then(Awake::due);
        late.into_iter().chain(poke).min_by(f64::total_cmp)
    }

    /// The next thing for the engine to do. Only call this when it has nothing to do.
    pub fn job(&mut self, now: f64) -> Option<Job> {
        self.cut_if_longer(self.rules.longest + 0.5); // sound that piled up behind a slow engine
        let job = self.pick(now);
        if job.is_some() {
            self.rested = now - self.worked;
        }
        job
    }

    fn pick(&mut self, now: f64) -> Option<Job> {
        let (deadline, keep, pad) = (self.rules.deadline, self.rules.keep, self.rules.pad);
        let job = |p: &Phrase, kind, sound: &[f32]| Job {
            kind,
            phrase: p.id,
            part: p.parts.len(),
            turn: p.turn,
            sound: sound.to_vec(),
            by: p.last + deadline,
        };
        for p in &mut self.phrases {
            if let Some(cut) = p.cut.as_mut().filter(|c| c.step == Step::Wanted) {
                cut.step = Step::Asked;
                return p.cut.as_ref().map(|c| job(p, Kind::Cut, &c.sound));
            }
        }
        if let Some(p) = self.current()
            && p.first == Step::Wanted
        {
            p.first = Step::Asked;
            let mut first = job(p, Kind::First, &p.sound);
            for _ in 0..pad {
                // backwards and forwards, so that it goes on without a click
                let last = first.sound.len() - BLOCK;
                let block: Vec<f32> = first.sound[last..].iter().rev().copied().collect();
                first.sound.extend(block);
            }
            return Some(first);
        }
        if let Some(p) = self.phrases.iter_mut().find(|p| p.settle == Step::Wanted) {
            p.settle = Step::Asked;
            return Some(job(p, Kind::Settle, &p.sound[..p.kept(keep)]));
        }
        let early = self.rules.early;
        if let Some(p) = self.current()
            && early
            && p.quiet == 0
            && p.sound.len() > p.asked
            && (p.fading || now >= p.due)
        {
            (p.asked, p.asked_at) = (p.sound.len(), p.last);
            p.faded = if p.fading { Some(p.asked) } else { p.faded };
            p.fading = false;
            self.counts.drafts += 1;
            return self.phrases.back().map(|p| job(p, Kind::Ahead, &p.sound));
        }
        if self.awake.as_ref().and_then(Awake::due).is_some_and(|due| now >= due) {
            self.counts.pokes += 1;
            let (kind, sound) = (Kind::Awake, vec![]);
            return Some(Job { kind, phrase: 0, part: 0, turn: 0, sound, by: 0.0 });
        }
        None
    }

    /// What the engine wrote.
    pub fn answer(&mut self, a: Answer) {
        let spent = a.ended - a.began;
        self.worked = a.ended;
        if a.done {
            self.counts.work_s += spent;
            if let Some(awake) = &mut self.awake {
                awake.worked(a.kind == Kind::Awake && a.text.is_ok(), spent, a.ended);
            }
        }
        if let Err(e) = &a.text {
            self.counts.failures += 1;
            self.events.push_back(Event::Trouble(e.clone()));
        }
        let (rules, rested) = (self.rules.clone(), self.rested);
        let same = |p: &&mut Phrase| p.id == a.phrase && p.parts.len() == a.part;
        let Some(p) = self.phrases.iter_mut().find(same) else { return };
        let text = a.text.ok().map(|t| t.trim().to_string());
        let mut shown = None;
        match a.kind {
            Kind::Awake => {}
            Kind::Ahead => {
                let gap = (spent * (1.0 / rules.share - 1.0)).min(0.4);
                p.due = if rules.captions {
                    a.ended
                } else {
                    (a.began + rules.every).max(a.ended + gap)
                };
                let good = text.filter(|t| !stuck(t));
                if let (Some(cut), Some(text)) = (&mut p.cut, &good) {
                    // asked before the cut, so it heard the part that was cut off as well
                    let part = cut.sound.len();
                    (cut.draft, cut.share) = (text.clone(), part as f64 / a.heard.max(part) as f64);
                } else if let Some(text) = good {
                    (p.draft, p.heard) = (text, a.heard);
                } else if p.accept && p.faded == Some(a.heard) {
                    (p.first, p.accept) = (Step::Wanted, false);
                }
                if rules.captions && p.quiet == 0 && p.cut.is_none() && p.heard == a.heard {
                    shown = p.caption(a.ended, rested);
                }
                if p.first == Step::Wanted {
                    shown = p.show_instantly(rules.instant, a.ended); // it ended just before
                }
                if p.accept && p.faded == Some(a.heard) && p.first == Step::Asked {
                    p.first = Step::Done;
                    shown = p.show(Show::First, p.with(&p.draft), true, a.ended, rested);
                }
            }
            Kind::First if a.turn == p.turn && p.first == Step::Asked => match text {
                Some(text) => {
                    p.first = if a.done { Step::Done } else { Step::Asked };
                    if !stuck(&text) || p.draft.is_empty() {
                        (p.draft, p.heard) = (text, a.heard.min(p.sound.len()));
                    }
                    shown = p.show(Show::First, p.with(&p.draft), a.done, a.ended, rested);
                }
                None => {
                    p.tries += 1;
                    p.first = if p.tries < TRIES { Step::Wanted } else { Step::Done };
                    shown = p.show(Show::Late, p.with(&p.draft), false, a.ended, rested);
                }
            },
            Kind::Settle if a.turn == p.turn && p.settle == Step::Asked => {
                p.tries += text.is_none() as usize;
                if text.is_none() && p.tries < 2 * TRIES {
                    p.settle = Step::Wanted;
                } else {
                    let good = text.filter(|t| !stuck(t) || p.draft.is_empty());
                    let text = good.unwrap_or_else(|| p.draft.clone());
                    p.settle = Step::Done;
                    let all = p.with(&text);
                    p.settled = Some(all.clone());
                    if !p.over && rules.early {
                        shown = p.show(Show::First, all, true, a.ended, rested);
                    }
                }
            }
            Kind::Cut => {
                if let Some(mut cut) = p.cut.take() {
                    cut.tries += 1;
                    let good = text.filter(|t| !stuck(t) || cut.draft.is_empty());
                    if good.is_none() && cut.tries < TRIES {
                        cut.step = Step::Wanted;
                        p.cut = Some(cut);
                    } else {
                        let (head, rest) = match good {
                            Some(text) => {
                                let rest = after(&cut.draft, &text, cut.share);
                                (text, rest)
                            }
                            None => split_by_share(&cut.draft, cut.share),
                        };
                        p.parts.push(head);
                        p.draft = rest;
                        let text = p.with("");
                        // it lacks the words after the cut: nothing on the screen may go away
                        if p.shown.is_none() && text.chars().count() > p.seen {
                            shown = Some(p.event(Show::Part, text, a.ended, rested));
                        }
                    }
                }
            }
            _ => {} // the person talked on
        }
        self.events.extend(shown);
        self.finish(a.ended);
    }

    /// Final texts come out in the order the phrases were said.
    fn finish(&mut self, now: f64) {
        while let Some(p) = self.phrases.front_mut().filter(|p| p.over) {
            let Some(text) = p.settled.take() else { return };
            if !text.is_empty() || p.drawn || !p.parts.is_empty() {
                let event = p.event(Show::Final, text, now, self.rested);
                self.events.push_back(event);
            }
            self.phrases.pop_front();
        }
    }

    /// No more sound will come: the phrase that is going on is over.
    pub fn close(&mut self, now: f64) {
        if let Some(p) = self.current() {
            p.over = true;
            if p.settle == Step::No {
                p.settle = Step::Wanted;
            }
        }
        self.awake = None;
        self.finish(now);
    }

    pub fn is_idle(&self) -> bool {
        self.phrases.is_empty()
    }
}

impl Phrase {
    /// The newest draft, for the sound that it heard. An empty one takes back what was shown.
    fn caption(&mut self, at: f64, rested: f64) -> Option<Event> {
        let text = self.with(&self.draft);
        if text.is_empty() && self.seen == 0 {
            return None;
        }
        (self.seen, self.drawn) = (text.chars().count(), true);
        let to = self.to - (self.sound.len() - self.heard).min(self.to - self.from);
        let (kind, phrase, last, from) = (Show::Caption, self.id, self.asked_at, self.from);
        Some(Event::Text(Shown { kind, phrase, text, at, last, from, to, rested }))
    }

    /// Shows the newest draft if at most this many blocks of sound came after it.
    fn show_instantly(&mut self, most: usize, at: f64) -> Option<Event> {
        let near = self.heard > 0 && self.sound.len() - self.heard <= most * BLOCK;
        let ready = near && self.shown.is_none() && !self.draft.is_empty();
        if ready { self.show(Show::First, self.with(&self.draft), false, at, 0.0) } else { None }
    }

    /// Quiet, nothing shown yet, but there is something to show.
    fn waits_for_text(&self) -> bool {
        let waiting = matches!(self.first, Step::Wanted | Step::Asked);
        waiting && self.shown.is_none() && !self.with(&self.draft).is_empty()
    }
}

/// The middle of the quietest 0.1 s between two samples.
fn quietest(sound: &[f32], from: usize, to: usize) -> usize {
    let step = RATE / 100;
    let part = &sound[from..to];
    let power: Vec<f64> =
        part.chunks(step).map(|c| c.iter().map(|&x| f64::from(x) * f64::from(x)).sum()).collect();
    let sums = power.windows(10).map(|w| w.iter().sum::<f64>()).enumerate();
    let best = sums.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |(i, _)| i);
    from + best * step + 5 * step
}
