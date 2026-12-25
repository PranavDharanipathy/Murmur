//! One phrase of sound in, word pieces out.

use crate::draft::{Pieces, quiet_cuts};
use crate::gpu::{Buffer, Error, Gpu, Pinned, Recording, Result, fail};
use crate::model::{
    Counts, HOP, LONGEST, Model, ROOM, Row, Rows, SOUND_TILES, STEPS, TEXTS, TILES, VOCABULARY,
    WINDOW,
};
use crate::voice::Detector;
use crate::weights::Weights;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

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

/// Parts written side by side. Their texts are followed by those for other ways to go on.
const PARTS: usize = 22;
/// Most ways to go on in one step, from the joined draft and from the parts themselves.
const WAYS: usize = 4;
const OTHERS: usize = 5;
/// Most word pieces checked in one step, on the likeliest way and on the others.
const CHECK: usize = 48;
const BRANCH: usize = 12;
/// Most word pieces in one step: what text 0 lacks from the step before, all ways, all parts.
pub const WIDEST: usize = 2 * CHECK + (WAYS - 1 + OTHERS) * BRANCH + PARTS;
/// Most word pieces of a part. Parts of 3 s have about 15.
const PART: usize = 60;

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
    voice: Arc<Mutex<Detector>>,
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
    /// Decoder steps of the last phrase.
    pub steps: usize,
}

/// A text being written, and the row of its newest piece.
struct Text {
    row: Row,
    out: Vec<u32>,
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
    /// What the parts have written, also once they are done.
    wrote: Vec<Vec<u32>>,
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
        self.done = end < self.out.len() || end >= PART;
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
        let m = Model::load(gpu, module, weights)?;
        let g = &m.gpu;
        let size = LONGEST * HOP + WINDOW;
        Ok(Engine {
            pieces,
            voice: Arc::new(Mutex::new(Detector::open().map_err(Error)?)),
            noise: noise(size),
            samples: g.pinned(size)?,
            counts: g.pinned(1)?,
            ahead: vec![],
            end: END,
            split_s: 1.5,
            part_s: 0.4,
            before: 2,
            after: 14,
            recorded: RefCell::default(),
            heard: 0,
            tiles: 0,
            steps: 0,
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

    /// The first piece of text 0 and of every part, side by side.
    fn open_texts(&mut self, parts: &[(usize, usize)]) -> Result<Vec<Text>> {
        let whole = [(0, self.heard)];
        let mut rows = vec![];
        for (text, &(from, to)) in whole.iter().chain(parts).enumerate() {
            let (text, from, to) = (text as i32, from as i32, to as i32);
            let row = |(at, &id)| Row { id, text, at: at as i32, from, to, trunk: 0 };
            rows.extend(PROMPT.iter().enumerate().map(row));
        }
        let first: Vec<u32> =
            self.step(&rows, 1)?.chunks(PROMPT.len()).filter_map(|c| c.get(5)).copied().collect();
        let text = |(row, &first): (&[Row], &u32)| Text {
            row: row[5],
            done: first == self.end,
            out: if first == self.end { vec![] } else { vec![first] },
        };
        Ok(rows.chunks(PROMPT.len()).zip(&first).map(text).collect())
    }

    /// Finishes text 0 without any draft.
    fn go_on(&mut self, mut out: Vec<u32>) -> Result<Vec<u32>> {
        while out.len() < MOST {
            let at = PROMPT.len() + out.len() - 1;
            let steps = STEPS.min(MOST - out.len());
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

    /// The encoder frames that each part hears, from and to. No parts: a short phrase.
    fn parts(&self, audio: &[f32]) -> Vec<(usize, usize)> {
        let seconds = audio.len() as f32 / 16000.0;
        let count = ((seconds / self.part_s).round() as usize).min(PARTS);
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

    /// The model's own text of a phrase. A short phrase is written plainly, a long one in parts
    /// that are then checked.
    pub fn clip(&mut self, audio: &[f32]) -> Result<Vec<u32>> {
        self.steps = 0;
        self.ahead.clear();
        if !self.hear(audio)? {
            return Ok(vec![]);
        }
        let parts = self.parts(audio);
        let mut texts = self.open_texts(&parts)?;
        let Text { out, done, .. } = texts.remove(0);
        if done || texts.is_empty() {
            return if done { Ok(out) } else { self.go_on(out) };
        }
        let near = out.len();
        let mut w = Writing { out, near, kept: PROMPT.len(), parts: texts, ..Writing::default() };
        self.finish(&mut w)
    }

    /// `clip`, but no text for a sound in which nobody seems to talk. The voice is looked for
    /// while the card writes, so that it takes no time of its own.
    pub fn spoken(&mut self, audio: &[f32]) -> Result<Vec<u32>> {
        let voice = self.voice.clone();
        let (text, value) = std::thread::scope(|s| {
            let value = s.spawn(move || voice.lock().unwrap().highest(audio, SURE[1].0));
            (self.clip(audio), value.join())
        });
        let (text, Ok(value)) = (text?, value) else { return fail("the voice check failed") };
        Ok(if self.doubtful(value, &text)? { vec![] } else { text })
    }

    /// Whether the model wrote words for a sound without any. Only for the final text of the
    /// phrase heard last.
    pub fn made_up(&mut self, audio: &[f32], text: &[u32]) -> Result<bool> {
        let value = self.voice.lock().unwrap().highest(audio, SURE[1].0);
        self.doubtful(value, text)
    }

    /// The detector hears no voice, or the text fits hardly better than none.
    fn doubtful(&mut self, value: f32, text: &[u32]) -> Result<bool> {
        if text.is_empty() {
            return Ok(false);
        }
        let (voice, fits) = SURE[!self.pieces.replies(text) as usize];
        if value < voice {
            return Ok(true);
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
        while !w.done {
            self.check(w)?;
        }
        Ok(w.out.clone())
    }

    /// One step: checks the draft from where it is known to be right, and writes the parts on.
    fn check(&mut self, w: &mut Writing) -> Result<()> {
        let writing = w.parts.iter().any(|p| !p.done);
        if !w.parts.is_empty() {
            let texts: Vec<&[u32]> = w.parts.iter().map(|p| &p.out[..]).collect();
            w.draft = self.pieces.join(&texts);
            w.wrote = texts.iter().map(|t| t.to_vec()).collect();
            if !writing {
                w.parts.clear();
            }
        }
        let next = PROMPT.len() + w.out.len(); // the place of the next piece
        let places = self.pieces.meet(&w.draft, w.near, &w.out);
        let begun: Vec<&[u32]> = places.iter().map(|&p| &w.draft[p..]).collect();
        let others = self.pieces.parts_after(&w.wrote, &w.out, &begun, OTHERS);
        if places.is_empty() && others.is_empty() && !writing && w.kept + 1 == next {
            w.out = self.go_on(std::mem::take(&mut w.out))?;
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
        let mut ways = vec![];
        for (i, &from) in places.iter().enumerate() {
            let most = if i == 0 { CHECK } else { BRANCH };
            let len = (w.draft.len() - from).min(most).min(ROOM - next);
            ways.push((from, len, rows.len()));
            let (text, trunk) = if i == 0 { (0, 0) } else { ((PARTS + i) as i32, next as i32) };
            rows.extend(w.draft[from..][..len].iter().enumerate().map(|(k, &id)| Row {
                text,
                trunk,
                ..self.main_row(next + k, id)
            }));
        }
        let mut tried = vec![];
        for (i, way) in others.iter().enumerate() {
            let len = way.len().min(BRANCH).min(ROOM - next);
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
            p.row.id = p.out[p.out.len() - 1];
            rows.push(p.row);
        }
        let answers = self.step(&rows, 1)?.to_vec();
        for (p, &new) in w.parts.iter_mut().filter(|p| !p.done).zip(&answers[first_part..]) {
            p.write(new, &self.pieces, self.end);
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
            w.done = true;
            return Ok(());
        }
        w.out.extend(&best[..=good]);
        w.kept = next;
        if by_part {
            w.near = self.pieces.again(&w.draft, w.near, &w.out);
        } else if let Some((i, from)) = way {
            if i == 0 {
                w.kept += good;
            }
            w.near = from + good;
            if !writing {
                self.pieces.repair(&mut w.draft, from, &best, good, self.end);
            }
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
