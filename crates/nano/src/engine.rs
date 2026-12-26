//! One phrase of sound in, word pieces out.

use crate::draft::{Lesson, Pieces, quiet_cuts};
use crate::gpu::{Buffer, Error, Gpu, Pinned, Recording, Result, fail};
use crate::model::{
    Counts, GUESS_FILE, HOP, LONGEST, Model, NOTHING, ROOM, Row, Rows, SOUND_TILES, STEPS, TEXTS,
    TILES, VOCABULARY, WINDOW,
};
use crate::raised::Raised;
use crate::voice::Detector;
use crate::weights::Weights;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const EMPHASIS: f32 = 0.97;
const DITHER: f32 = 1e-5;
/// Starts every English text: start, context, transcript, punctuation, word for word, English.
pub const PROMPT: [u32; 6] = [13764, 7, 4, 5, 221, 62];
pub const END: u32 = 3;
/// Word pieces in the longest text.
pub const MOST: usize = ROOM - PROMPT.len();

/// Below these the guard drops a text: the detector's highest value, and how much better the text
/// fits the sound than no text does. The second pair is for texts without a short answer in them.
const SURE: [(f32, f32); 2] = [(0.1, 2.0), (0.25, 3.0)];
/// Longer sounds with a voice in them are not scored if they also have as many word pieces a second
/// as slow speech; most speech has about 4. Made-up texts are short nearly always, and the score
/// takes time where there is least to spare.
const SCORED_S: f32 = 8.0;
const DENSE: f32 = 1.5;

/// Parts written side by side. Their texts are followed by those for other ways to go on.
/// The short ones make the draft. The more there are, the sooner it is complete: each has only a
/// word or two to write before the next one goes on.
const PARTS: usize = SHORT + LONG;
const SHORT: usize = 36;
/// Parts that hear more, and so other mistakes. They only offer ways to go on.
const LONG: usize = 12;
/// Encoder frames that they hear, and that are at least between their starts.
const LONG_HEARS: usize = 40;
const LONG_APART: usize = 9;
/// Most ways to go on in one step, from the joined draft and from the parts themselves.
const WAYS: usize = 4;
const OTHERS: usize = 5;
/// Most word pieces checked in one step on the likeliest way: once the draft is complete, and
/// while it is still written. A step over 16, 32, 48, 64, 80 and 96 pieces takes 0.66, 0.70, 0.75,
/// 0.87, 1.09 and 1.22 ms, so few are better than many.
const CHECK: usize = 32;
/// Most when places are free that cost nothing.
const CHECK_MOST: usize = 48;
const CHECK_EARLY: usize = 10;
/// While it is still written, but all of the last check was right.
const CHECK_ON: usize = 16;
/// The same on other ways from the draft and from the parts.
const BRANCH: usize = 3;
const OTHER: usize = 4;
/// So few pieces over the last full 16 are left out, if a step has at least so many without them.
const SPILL: usize = 6;
const NARROW: usize = 64;
/// Most word pieces in one step: what text 0 lacks from the step before, all ways, all parts.
pub const WIDEST: usize = 2 * CHECK_MOST + (WAYS - 1) * BRANCH + OTHERS * OTHER + PARTS;
/// Word pieces a second that a guessed draft must have. With fewer, though the model has begun to
/// write, the guess has missed the talk, and the draft is written in parts.
const SPARSE: f32 = 0.8;
/// With a guessed draft: parts that begin where it goes wrong, once so many checks in a row found
/// fewer than FEW right pieces.
const HELPERS: usize = 6;
const WEAK: usize = 2;
const FEW: usize = 3;
/// Most word pieces of a part. Parts of 3 s have about 15.
const PART: usize = 60;
/// Most word pieces of a short part: the next ones go on from there.
const SHORT_PART: usize = 9;
/// Short parts so far behind the check are not written any more.
const BEHIND: usize = 1;

/// Fits the pieces of all ways, beside `fixed` other rows, to the 16 that the card takes at once.
/// A few too many are left out, from the last way on, which is the least likely one. Free places go
/// to the first way, which may have up to `longest` pieces.
fn fit_tiles(lens: &mut [usize], fixed: usize, longest: usize) {
    let all = fixed + lens.iter().sum::<usize>();
    let mut over = all % 16;
    if (1..=SPILL).contains(&over) && all - over >= NARROW {
        for len in lens.iter_mut().skip(1).rev() {
            let less = over.min(*len);
            *len -= less;
            over -= less;
        }
        if let Some(first) = lens.first_mut().filter(|first| **first >= 16) {
            *first -= over;
        }
    }
    if longest > 0 {
        let all = fixed + lens.iter().sum::<usize>();
        let free = all.next_multiple_of(16) - all;
        lens[0] += free.min(longest.saturating_sub(lens[0]));
    }
}

/// The same faint noise for every phrase: PyTorch's normal numbers for seed 0, so that both
/// engines hear the same.
fn noise(count: usize) -> Vec<f32> {
    let mut state = [0u32; 624];
    for i in 1..624u32 {
        let before = state[i as usize - 1];
        state[i as usize] = (before ^ before >> 30).wrapping_mul(1_812_433_253).wrapping_add(i);
    }
    let mut at = 624;
    let mut next = || {
        if at == 624 {
            for i in 0..624 {
                let y = state[i] & 0x8000_0000 | state[(i + 1) % 624] & 0x7fff_ffff;
                let twist = if y & 1 == 1 { 0x9908_b0df } else { 0 };
                state[i] = state[(i + 397) % 624] ^ y >> 1 ^ twist;
            }
            at = 0;
        }
        let mut y = state[at];
        at += 1;
        y ^= y >> 11;
        y ^= y << 7 & 0x9d2c_5680;
        y ^= y << 15 & 0xefc6_0000;
        y ^= y >> 18;
        (y & 0xff_ffff) as f32 / 16_777_216.0
    };
    let mut out: Vec<f32> = (0..count.next_multiple_of(16)).map(|_| next()).collect();
    for x in out.as_chunks_mut::<16>().0 {
        for i in 0..8 {
            let far = (-2.0 * (1.0 - x[i]).ln()).sqrt();
            let turn = std::f32::consts::TAU * x[i + 8];
            (x[i], x[i + 8]) = (DITHER * far * turn.cos(), DITHER * far * turn.sin());
        }
    }
    out
}

/// Where the engine finds its files.
pub struct Files {
    /// The folder with model.safetensors and tokenizer.json.
    pub model: PathBuf,
    /// Compiled kernels are kept here.
    pub cache: PathBuf,
    /// The folder with NVIDIA's kernel compiler, only needed when the cache has no kernels.
    pub compiler: Option<PathBuf>,
}

impl Files {
    /// `MURMUR_CACHE` and `MURMUR_NVRTC` name the other folders.
    pub fn of(model: &Path) -> Files {
        let folder = |name| std::env::var_os(name).map(PathBuf::from);
        let cache = folder("MURMUR_CACHE").unwrap_or_else(|| "target/kernels".into());
        Files { model: model.into(), cache, compiler: folder("MURMUR_NVRTC") }
    }
}

pub struct Engine {
    pub m: Model,
    pieces: Pieces,
    voice: Detector,
    noise: Vec<f32>,
    samples: Pinned<f32>,
    counts: Pinned<Counts>,
    recorded: RefCell<HashMap<Job, Rc<Recording>>>,
    /// Encoder frames of the phrase just heard, and its tiles.
    heard: usize,
    tiles: usize,
    /// The text of the phrase so far, if `ahead` was called.
    ahead: Vec<u32>,
    /// The piece that ends a text. Tests change it to get texts without end.
    pub end: u32,
    /// Phrases of this length are written in parts, of about `part_s` each.
    pub split_s: f32,
    pub part_s: f32,
    /// Encoder frames that a part hears on both sides of its cuts.
    pub before: usize,
    pub after: usize,
    /// Tests set it, to spoil the second half of every guess.
    pub misled: bool,
    /// Draft with the guess layer, if there is one, and not in parts.
    pub guesses: bool,
    /// Decoder steps of the last phrase.
    pub steps: usize,
}

/// A text being written, and the row of its newest piece.
struct Text {
    row: Row,
    out: Vec<u32>,
    /// Most word pieces.
    most: usize,
    done: bool,
}

/// The text of a phrase while it is being checked.
#[derive(Default)]
pub struct Writing {
    /// The model's own pieces so far.
    out: Vec<u32>,
    /// Pieces that text 0 has in its memory, with the start.
    kept: usize,
    /// What to check next, and where in it the text goes on.
    draft: Vec<u32>,
    near: usize,
    /// If the draft is still being written.
    parts: Vec<Text>,
    /// The part that each piece of the draft came from, and whether all of these are done.
    from: Vec<usize>,
    drafted: bool,
    /// So many of the parts make the draft.
    joined: usize,
    /// Corrections from the checks so far, for the next draft.
    lessons: Vec<Lesson>,
    /// The encoder frame of every piece of a guessed draft, as it was at first.
    frames: Vec<usize>,
    /// Checks in a row that found few right pieces.
    weak: usize,
    /// Everything checked last was right.
    flows: bool,
    done: bool,
}

impl Writing {
    /// The best text so far: what is sure, and the rest of the draft.
    pub fn text(&self) -> Vec<u32> {
        let rest = if self.done { &[] } else { &self.draft[self.near.min(self.draft.len())..] };
        [&self.out, rest].concat()
    }

    /// Whether `text` is final.
    pub fn done(&self) -> bool {
        self.done
    }
}

impl Text {
    /// Adds a piece to a part, which is done where the model ends it or it repeats itself.
    fn write(&mut self, new: u32, pieces: &Pieces, end: u32) {
        if new == end {
            self.done = true;
            return;
        }
        self.out.push(new);
        let end = pieces.repeats_at(&self.out);
        self.done = end < self.out.len() || end >= self.most;
        self.out.truncate(end);
    }
}

/// What can be recorded; the last number is always the count of sound tiles.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Job {
    Hear(usize),
    /// Tiles of word pieces, steps in a row.
    Next(usize, usize, usize),
}

impl Engine {
    pub fn open(files: &Files) -> Result<Engine> {
        let gpu = Gpu::open()?;
        let source = include_str!("kernels.cu");
        let module = gpu.compile(source, &files.cache, files.compiler.as_deref())?;
        let weights = Weights::open(&files.model.join("model.safetensors"))?;
        let pieces = Pieces::load(&files.model.join("tokenizer.json"), VOCABULARY)?;
        let file = files.model.join(GUESS_FILE);
        let guess = file.exists().then(|| Weights::open(&file)).transpose()?;
        let m = Model::load(gpu, module, weights, guess)?;
        let g = &m.gpu;
        let size = LONGEST * HOP + WINDOW;
        Ok(Engine {
            pieces,
            voice: Detector::open().map_err(Error)?,
            noise: noise(size),
            samples: g.pinned(size)?,
            counts: g.pinned(1)?,
            ahead: vec![],
            end: END,
            split_s: 1.5,
            part_s: 0.2,
            before: 2,
            after: 10,
            recorded: RefCell::default(),
            heard: 0,
            tiles: 0,
            steps: 0,
            misled: false,
            guesses: m.guesses(),
            m,
        })
    }

    fn run(&self, job: Job) -> Result<()> {
        let known = self.recorded.borrow().get(&job).cloned();
        let recording = match known {
            Some(r) => r,
            None => {
                let work = || match job {
                    Job::Hear(mt) => self.m.hear(mt),
                    Job::Next(mt, steps, heard) => {
                        (0..steps).try_for_each(|i| self.m.next(mt, i, heard))
                    }
                };
                let r = Rc::new(self.m.gpu.record(work)?);
                self.recorded.borrow_mut().insert(job, r.clone());
                r
            }
        };
        self.m.gpu.replay(&recording)
    }

    /// Prepares samples as the model's own processor does. Returns the sound frames.
    fn prepare(&mut self, audio: &[f32]) -> Result<usize> {
        let frames = audio.len() / HOP;
        if frames > LONGEST {
            return fail(format!("phrases may be at most {} s long", LONGEST / 100));
        }
        if frames < 2 {
            return Ok(0); // nothing to hear, and the spread needs two frames
        }
        let (size, begin) = (frames * HOP + WINDOW, WINDOW / 2);
        let out = &mut self.samples[..size];
        out.fill(0.0);
        let mut before = 0.0;
        for ((out, &x), &noise) in out[begin..].iter_mut().zip(audio).zip(&self.noise) {
            let x = if x.is_finite() { x + noise } else { noise };
            *out = x - EMPHASIS * before;
            before = x;
        }
        self.m.gpu.write(&self.m.wave, 0, &self.samples[..size])?;
        Ok(frames)
    }

    /// Hears a phrase. False: too short for any text.
    pub fn hear(&mut self, audio: &[f32]) -> Result<bool> {
        self.m.gpu.wait()?; // the last phrase may still be using the shared memory
        self.heard = 0;
        let frames = self.prepare(audio)?;
        if frames == 0 {
            return Ok(false);
        }
        let counts = Counts::of(frames);
        self.heard = counts.heard as usize;
        self.tiles = self.heard.div_ceil(16);
        self.counts[0] = counts;
        self.m.gpu.write(&self.m.counts, 0, &self.counts)?;
        self.run(Job::Hear(self.tiles))?;
        Ok(true)
    }

    /// Puts rows where the decoder's first kernel finds them. Returns the tiles they fill.
    fn ask(&mut self, rows: &[Row]) -> usize {
        for (to, rows) in self.m.asked.iter_mut().zip(rows.chunks(16)) {
            *to = Rows::of(rows);
        }
        rows.len().div_ceil(16)
    }

    /// Runs the decoder over these pieces, and over `steps - 1` more after each of them. Returns
    /// the piece after each row, step by step, with 16 places for every started 16 rows.
    fn step(&mut self, rows: &[Row], steps: usize) -> Result<&[u32]> {
        assert!(rows.iter().all(|r| r.at as usize + steps <= ROOM), "a text without end");
        assert!(rows.len() <= TILES * 16 && steps <= STEPS, "too much for one step");
        let tiles = self.ask(rows);
        self.run(Job::Next(tiles, steps, self.tiles))?;
        self.m.gpu.wait()?;
        self.steps += steps;
        Ok(&self.m.picked[..tiles * 16 * steps])
    }

    /// A piece of text 0, which hears everything.
    fn main_row(&self, at: usize, id: u32) -> Row {
        Row { id, text: 0, at: at as i32, from: 0, to: self.heard as i32, trunk: 0 }
    }

    /// Runs the decoder over `pieces` of text 0 from place `at`. Returns what it would write
    /// after each of them.
    pub fn feed(&mut self, at: usize, pieces: &[u32]) -> Result<Vec<u32>> {
        let row = |(i, &id): (usize, &u32)| self.main_row(at + i, id);
        let rows: Vec<Row> = pieces.iter().enumerate().map(row).collect();
        Ok(self.step(&rows, 1)?[..pieces.len()].to_vec())
    }

    /// The model's own text, one piece after the other: the measure for everything faster.
    pub fn plain(&mut self, audio: &[f32]) -> Result<Vec<u32>> {
        self.steps = 0;
        if !self.hear(audio)? {
            return Ok(vec![]);
        }
        let (mut out, mut at) = (vec![], PROMPT.len());
        let mut next = self.feed(0, &PROMPT)?[at - 1];
        while next != self.end && out.len() < MOST {
            out.push(next);
            if at == ROOM {
                break;
            }
            next = self.feed(at, &[next])?[0];
            at += 1;
        }
        Ok(out)
    }

    /// The first piece of text 0 and of every part, side by side. The parts share the start of
    /// text 0 but for its last piece. The first `short` of them are short.
    fn open_texts(&mut self, parts: &[(usize, usize)], short: usize) -> Result<Vec<Text>> {
        const LAST: usize = PROMPT.len() - 1;
        let mut rows: Vec<Row> = (0..LAST).map(|at| self.main_row(at, PROMPT[at])).collect();
        let whole = self.main_row(LAST, PROMPT[LAST]);
        rows.push(whole);
        rows.extend(parts.iter().enumerate().map(|(i, &(from, to))| Row {
            text: i as i32 + 1,
            from: from as i32,
            to: to as i32,
            trunk: LAST as i32,
            ..whole
        }));
        let first = self.step(&rows, 1)?[LAST..rows.len()].to_vec();
        let text = |(i, (&row, first)): (usize, (&Row, u32))| Text {
            row,
            done: first == self.end,
            out: if first == self.end { vec![] } else { vec![first] },
            most: if (1..=short).contains(&i) { SHORT_PART } else { PART },
        };
        Ok(rows[LAST..].iter().zip(first).enumerate().map(text).collect())
    }

    /// Finishes text 0 without any draft, with so many steps in one go.
    fn go_on(&mut self, mut out: Vec<u32>, most: usize) -> Result<Vec<u32>> {
        while out.len() < MOST {
            let at = PROMPT.len() + out.len() - 1;
            let steps = most.min(MOST - out.len());
            let row = self.main_row(at, out[out.len() - 1]);
            let new: Vec<u32> = self.step(&[row], steps)?.iter().step_by(16).copied().collect();
            let end = new.iter().position(|&x| x == self.end);
            out.extend(&new[..end.unwrap_or(steps)]);
            if end.is_some() {
                break;
            }
        }
        Ok(out)
    }

    /// The text that the guess layer reads from the phrase just heard, and the frame of each
    /// piece. Its work must be over.
    fn guess(&self) -> (Vec<u32>, Vec<usize>) {
        let frames = &self.m.guessed[..self.heard];
        let new = |i: usize| i == 0 || frames[i - 1] != frames[i];
        let all = (0..frames.len()).filter(|&i| frames[i] != NOTHING && new(i));
        all.map(|i| (frames[i], i)).unzip()
    }

    /// The encoder frames that each part hears, from and to. No parts: a short phrase.
    fn parts(&self, audio: &[f32]) -> Vec<(usize, usize)> {
        let seconds = audio.len() as f32 / 16000.0;
        let count = ((seconds / self.part_s).round() as usize).min(SHORT);
        if seconds < self.split_s || count < 2 {
            return vec![];
        }
        let frame = |x: usize| ((x + 4 * HOP) / (8 * HOP)).min(self.heard);
        let mut cuts = vec![0];
        cuts.extend(quiet_cuts(audio, count).into_iter().map(frame));
        cuts.push(self.heard);
        cuts.windows(2)
            .filter(|w| w[0] < w[1])
            .map(|w| (w[0].saturating_sub(self.before), (w[1] + self.after).min(self.heard)))
            .collect()
    }

    /// Longer and fewer parts over the whole phrase.
    fn long_parts(&self) -> impl Iterator<Item = (usize, usize)> {
        let heard = self.heard;
        let apart = heard.div_ceil(LONG).max(LONG_APART);
        (0..heard).step_by(apart).map(move |at| {
            let from = at.min(heard.saturating_sub(LONG_HEARS));
            (from, (from + LONG_HEARS).min(heard))
        })
    }

    /// The model's own text of a phrase. A short phrase is written plainly, a long one in parts
    /// that are then checked.
    pub fn clip(&mut self, audio: &[f32]) -> Result<Vec<u32>> {
        self.clip_while(audio, |_| ())
    }

    /// `other` runs while the card hears the phrase, when this thread has nothing else to do. No
    /// other thread: on a busy computer that one may have to wait long for a core.
    fn clip_while(&mut self, audio: &[f32], other: impl FnOnce(&mut Self)) -> Result<Vec<u32>> {
        self.steps = 0;
        self.ahead.clear();
        if !self.hear(audio)? {
            return Ok(vec![]);
        }
        other(self);
        if !self.guesses {
            return self.in_parts(audio);
        }
        let Text { out, done, .. } = self.open_texts(&[], 0)?.remove(0);
        if done {
            return Ok(out);
        }
        let (mut draft, frames) = self.guess();
        if self.misled {
            let half = draft.len() / 2;
            draft[half..].iter_mut().for_each(|id| *id ^= 1);
        }
        if (draft.len() as f32) < SPARSE * audio.len() as f32 / 16000.0 {
            return self.in_parts(audio);
        }
        let near = self.pieces.again(&draft, 0, &out);
        let near = if near == 0 { usize::from(draft.first() == out.first()) } else { near };
        let mut w = Writing { out, draft, near, frames, kept: PROMPT.len(), ..Writing::default() };
        self.finish(&mut w)
    }

    /// The text of the phrase just heard, from a draft that is written in parts.
    fn in_parts(&mut self, audio: &[f32]) -> Result<Vec<u32>> {
        let mut parts = self.parts(audio);
        let joined = parts.len();
        if joined > 0 {
            parts.extend(self.long_parts());
        }
        let mut texts = self.open_texts(&parts, joined)?;
        let Text { out, done, .. } = texts.remove(0);
        if done || texts.is_empty() {
            return if done { Ok(out) } else { self.go_on(out, STEPS) };
        }
        let near = out.len();
        let mut w =
            Writing { joined, out, near, kept: PROMPT.len(), parts: texts, ..Writing::default() };
        self.finish(&mut w)
    }

    /// `clip`, but no text for a sound in which nobody seems to talk.
    pub fn spoken(&mut self, audio: &[f32]) -> Result<Vec<u32>> {
        let _raised = Raised::new();
        let mut value = 0.0;
        let text = self.clip_while(audio, |e| value = e.voice.highest(audio, SURE[1].0))?;
        Ok(if self.doubtful(audio, value, &text)? { vec![] } else { text })
    }

    /// Whether the model wrote words for a sound without any. Only for the final text of the
    /// phrase heard last.
    pub fn made_up(&mut self, audio: &[f32], text: &[u32]) -> Result<bool> {
        let value = self.voice.highest(audio, SURE[1].0);
        self.doubtful(audio, value, text)
    }

    /// The detector hears no voice, or the text fits hardly better than none.
    fn doubtful(&mut self, audio: &[f32], value: f32, text: &[u32]) -> Result<bool> {
        if text.is_empty() {
            return Ok(false);
        }
        let (voice, fits) = SURE[!self.pieces.replies(text) as usize];
        if value < voice {
            return Ok(true);
        }
        let seconds = audio.len() as f32 / 16000.0;
        if seconds > SCORED_S && text.len() as f32 >= DENSE * seconds {
            return Ok(false);
        }
        let fit = self.fit(&[text, &PROMPT[..1]])?;
        Ok(fit[0] - fit[1] < fits)
    }

    /// While the person still talks: the text so far. It is the draft for the next call, so that
    /// a call mostly costs hearing and a step or two. Give all sound from the phrase's start.
    pub fn ahead(&mut self, audio: &[f32]) -> Result<Vec<u32>> {
        let mut w = self.first(audio)?;
        self.finish(&mut w)?;
        // A draft that loops would show made-up words in the next first text
        if !self.pieces.runs_away(&w.out, audio.len() as f32 / 16000.0) {
            self.ahead.clone_from(&w.out);
        }
        Ok(w.out)
    }

    /// After the last sound: hears the whole phrase and checks the text of `ahead` in one step.
    /// `Writing::text` may already be shown; `finish` then makes sure of it.
    pub fn first(&mut self, audio: &[f32]) -> Result<Writing> {
        let _raised = Raised::new();
        let draft = std::mem::take(&mut self.ahead);
        if draft.is_empty() {
            let out = self.clip(audio)?;
            return Ok(Writing { out, done: true, ..Writing::default() });
        }
        self.steps = 0;
        let mut w = Writing { draft, ..Writing::default() };
        w.done = !self.hear(audio)?;
        if !w.done {
            self.check(&mut w)?;
        }
        Ok(w)
    }

    /// The model's own text, once every piece is checked. Only for the phrase heard last.
    pub fn finish(&mut self, w: &mut Writing) -> Result<Vec<u32>> {
        let _raised = Raised::new();
        while !w.done {
            self.check(w)?;
        }
        Ok(w.out.clone())
    }

    /// A guessed draft that goes wrong gets a few parts that hear what comes next. They only offer
    /// other ways to go on, and are written beside the checks.
    fn help(&self, w: &mut Writing) {
        let first = (w.near * w.frames.len() / w.draft.len().max(1)).min(w.frames.len() - 1);
        let begin = w.frames[first].saturating_sub(2 * self.before);
        let last = PROMPT.len() - 1;
        let part = |i: usize| {
            let from = begin + i * LONG_APART;
            let to = (from + LONG_HEARS).min(self.heard);
            let row = Row {
                text: i as i32 + 1,
                from: from as i32,
                to: to as i32,
                trunk: last as i32,
                ..self.main_row(last, PROMPT[last])
            };
            (from + 2 < to).then_some(Text { row, out: vec![], most: PART, done: false })
        };
        w.parts = (0..HELPERS).filter_map(part).collect();
        w.weak = 0;
    }

    /// One step: checks the draft from where it is known to be right, and writes the parts on.
    fn check(&mut self, w: &mut Writing) -> Result<()> {
        let writing = w.parts.iter().any(|p| !p.done);
        let drafting = w.parts[..w.joined].iter().any(|p| !p.done);
        if !w.drafted && w.joined > 0 {
            let texts: Vec<&[u32]> = w.parts[..w.joined].iter().map(|p| &p.out[..]).collect();
            (w.draft, w.from) = self.pieces.join_from(&texts);
            self.pieces.remember(&mut w.draft, &w.lessons);
            w.drafted = !drafting; // from now on corrections stay
        }
        let wrote: Vec<&[u32]> = w.parts.iter().map(|p| &p.out[..]).collect();
        let next = PROMPT.len() + w.out.len(); // the place of the next piece
        let places = self.pieces.meet(&w.draft, w.near, &w.out);
        let begun: Vec<&[u32]> = places.iter().map(|&p| &w.draft[p..]).collect();
        let others: Vec<Vec<u32>> = self
            .pieces
            .parts_after(&wrote, &w.out, &begun, OTHERS)
            .into_iter()
            .map(|way| way[..way.len().min(OTHER)].to_vec())
            .collect();
        if places.is_empty() && others.is_empty() && !writing && w.kept + 1 == next {
            // the end is often next, and steps past it would be for nothing
            w.out = self.go_on(std::mem::take(&mut w.out), 1)?;
            w.done = true;
            return Ok(());
        }
        // Text 0: what its memory lacks, then the likeliest way to go on. Branches: other ways
        let known = |at: usize| {
            let id = PROMPT.get(at).copied().unwrap_or_else(|| w.out[at - PROMPT.len()]);
            self.main_row(at, id)
        };
        let mut rows: Vec<Row> = (w.kept..next).map(known).collect();
        let last = rows.len() - 1;
        let most = |i| match i {
            0 if drafting && w.flows => CHECK_ON,
            0 if drafting => CHECK_EARLY,
            0 => CHECK,
            _ => BRANCH,
        };
        let room = |from: usize| (w.draft.len() - from).min(ROOM - next);
        let mut lens: Vec<usize> =
            places.iter().enumerate().map(|(i, &from)| room(from).min(most(i))).collect();
        lens.extend(others.iter().map(|way| way.len().min(ROOM - next)));
        let fixed = rows.len() + w.parts.iter().filter(|p| !p.done).count();
        let longest = places.first().map_or(0, |&from| room(from).min(CHECK_MOST));
        fit_tiles(&mut lens, fixed, longest);
        let mut ways = vec![];
        for (i, (&from, &len)) in places.iter().zip(&lens).enumerate() {
            ways.push((from, len, rows.len()));
            let (text, trunk) = if i == 0 { (0, 0) } else { ((PARTS + i) as i32, next as i32) };
            rows.extend(w.draft[from..][..len].iter().enumerate().map(|(k, &id)| Row {
                text,
                trunk,
                ..self.main_row(next + k, id)
            }));
        }
        let mut tried = vec![];
        for (i, (way, &len)) in others.iter().zip(&lens[places.len()..]).enumerate() {
            tried.push((&way[..len], rows.len()));
            let (text, trunk) = ((PARTS + WAYS + i) as i32, next as i32);
            rows.extend(way[..len].iter().enumerate().map(|(k, &id)| Row {
                text,
                trunk,
                ..self.main_row(next + k, id)
            }));
        }
        let first_part = rows.len();
        for p in w.parts.iter_mut().filter(|p| !p.done) {
            p.row.at = (PROMPT.len() + p.out.len() - 1) as i32;
            p.row.id = *p.out.last().unwrap_or(&PROMPT[PROMPT.len() - 1]);
            rows.push(p.row);
        }
        let answers = self.step(&rows, 1)?.to_vec();
        for (p, &new) in w.parts.iter_mut().filter(|p| !p.done).zip(&answers[first_part..]) {
            p.write(new, &self.pieces, self.end);
        }
        // Pieces taken from a branch have now been read by text 0 as well. A branch adds the same
        // numbers in another order, so where two pieces are as good as equal it may choose the other
        let place = |i: usize| (w.kept + i + 1).checked_sub(PROMPT.len()); // none: in the prompt
        let other = |&i: &usize| place(i).is_some_and(|at| answers[i] != w.out[at]);
        if let Some(i) = (0..last).find(other) {
            w.out.truncate(place(i).unwrap_or(0));
            w.done = answers[i] == self.end;
            if !w.done {
                w.out.push(answers[i]);
            }
            w.kept += i + 1;
            w.near = self.pieces.again(&w.draft, w.near, &w.out);
            w.flows = false;
            return Ok(());
        }
        // The way on with the most right pieces, and what the model writes after them
        let (mut good, mut way) = (0, None);
        let mut best = vec![answers[last]];
        for (i, &(from, len, row)) in ways.iter().enumerate() {
            let mut own = vec![answers[last]];
            own.extend(&answers[row..row + len]);
            let run = own.iter().zip(&w.draft[from..][..len]).take_while(|(a, b)| a == b).count();
            if way.is_none() || run > good {
                (good, way, best) = (run, Some((i, from)), own);
            }
        }
        let mut by_part = false;
        for (pieces, row) in tried {
            let mut own = vec![answers[last]];
            own.extend(&answers[row..row + pieces.len()]);
            let run = own.iter().zip(pieces).take_while(|(a, b)| a == b).count();
            if run > good {
                (good, best, by_part) = (run, own, true);
            }
        }
        if let Some(end) = best[..=good].iter().position(|&x| x == self.end) {
            w.out.extend(&best[..end]);
            w.done = end == 0 || !by_part && matches!(way, Some((0, _)));
            if !w.done {
                // text 0 has the last word: it reads these pieces in the next step
                w.kept = next;
                w.near = self.pieces.again(&w.draft, w.near, &w.out);
                w.flows = false;
            }
            return Ok(());
        }
        w.out.extend(&best[..=good]);
        w.kept = next;
        w.flows = false;
        if by_part {
            w.near = self.pieces.again(&w.draft, w.near, &w.out);
        } else if let Some((i, from)) = way {
            if i == 0 {
                w.kept += good;
            }
            w.near = from + good;
            w.flows = i == 0 && good == ways[0].1;
            let lessons = self.pieces.repair(&mut w.draft, from, &best, good, self.end);
            if drafting {
                w.lessons.extend(lessons);
            }
        }
        if !w.frames.is_empty() {
            w.weak = if good < FEW { w.weak + 1 } else { 0 };
            if w.weak >= WEAK && w.parts.iter().all(|p| p.done) {
                self.help(w);
            }
        }
        // What the check has passed needs no draft any more
        let passed = w.from.get(w.near).map_or(0, |i| i.saturating_sub(BEHIND));
        if passed > 0 {
            let (start, short) = (w.parts[passed].row.from, w.joined);
            let over = |(i, p): &(usize, &mut Text)| {
                if *i < short { *i < passed } else { p.row.to <= start }
            };
            w.parts.iter_mut().enumerate().filter(over).for_each(|(_, p)| p.done = true);
        }
        w.done = w.out.len() >= MOST;
        w.out.truncate(MOST);
        Ok(())
    }

    /// Log probability of each text for the phrase heard last. At most 640 pieces in all, with
    /// 7 more for each text. The phrase's own text must be finished before.
    pub fn fit(&mut self, texts: &[&[u32]]) -> Result<Vec<f32>> {
        let (mut rows, mut wanted) = (vec![], vec![]);
        for (text, pieces) in texts.iter().enumerate() {
            let all: Vec<u32> = PROMPT.iter().chain(*pieces).copied().chain([END]).collect();
            if text >= TEXTS || all.len() > ROOM + 1 {
                return fail("too many texts to compare, or one too long");
            }
            if pieces.iter().any(|&id| id as usize >= VOCABULARY) {
                return fail("a text to compare has an unknown word piece");
            }
            for (at, pair) in all.windows(2).enumerate() {
                rows.push(Row { text: text as i32, ..self.main_row(at, pair[0]) });
                wanted.push(pair[1]);
            }
        }
        if rows.is_empty() || rows.len() > TILES * 16 || self.heard == 0 {
            return fail("nothing to compare, or too much at once");
        }
        let tiles = self.ask(&rows);
        self.m.gpu.write(&self.m.wanted_ids, 0, &wanted)?;
        self.m.gpu.wait()?; // `wanted` must outlive the copy, whatever fails after this
        self.m.score(tiles, self.tiles)?;
        let mut chances = vec![0f32; rows.len()];
        self.m.gpu.read(&self.m.chances, 0, &mut chances)?;
        let mut sums = vec![0.0; texts.len()];
        for (row, chance) in rows.iter().zip(chances) {
            if row.at as usize + 1 >= PROMPT.len() {
                sums[row.text as usize] += chance;
            }
        }
        Ok(sums)
    }

    /// For tests: rows of numbers from a buffer of the model.
    pub fn numbers(&self, which: impl Fn(&Model) -> &Buffer, cols: usize) -> Result<Vec<f32>> {
        self.m.matrix(which(&self.m), self.heard, cols)
    }

    /// Runs a step over this many pieces, so that its work is recorded before it is needed.
    pub fn rows(&mut self, count: usize) -> Result<()> {
        const LINE: usize = 128;
        let row = |i: usize| Row { text: (i / LINE) as i32, ..self.main_row(6 + i % LINE, 9) };
        let rows: Vec<Row> = (0..count).map(row).collect();
        self.step(&rows, 1).map(|_| ())
    }

    pub fn tiles(&self) -> (usize, usize) {
        (self.tiles, SOUND_TILES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fit_the_tiles() {
        let fit = |mut lens: Vec<usize>, fixed, longest| {
            fit_tiles(&mut lens, fixed, longest);
            lens
        };
        // 4 over 80: the least likely ways lose their last pieces
        assert_eq!(fit(vec![26, 3, 3, 2], 50, 48), [26, 3, 1, 0]);
        // too many over, or a narrow step: nothing is left out, free places are used
        assert_eq!(fit(vec![26, 3, 3], 58, 48), [32, 3, 3]);
        assert_eq!(fit(vec![10, 3], 6, 40), [23, 3]);
        assert_eq!(fit(vec![10, 3], 6, 12), [12, 3]);
        // the first way gives only when it is long
        assert_eq!(fit(vec![20], 64, 20), [16]);
        assert_eq!(fit(vec![2], 64, 2), [2]);
        assert_eq!(fit(vec![], 66, 0), Vec::<usize>::new());
    }
}
