//! One phrase of sound in, word pieces out.

use crate::draft::{Lesson, Pieces, quiet_cuts};
use crate::forecast::{Answer, Forecast, NOBODY, PAIRS, Pairs, after, past};
use crate::gpu::{Buffer, Error, Gpu, Module, Recording, Result, fail, keep};
use crate::model::{
    Counts, GUESS_FILE, HOP, LIKELY, LONGEST, Model, NOTHING, ROOM, Row, Rows, SOUND_TILES, STEPS,
    Sound, TEXTS, TILES, VOCABULARY, WINDOW,
};
use crate::raised::{Fast, Raised};
use crate::voice::Detector;
use crate::weights::Weights;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The kernels as NVIDIA's compiler takes them.
pub const KERNELS: &str = include_str!("kernels.cu");
const DITHER: f32 = 1e-5;
/// Starts every English text: start, context, transcript, punctuation, word for word, English.
pub const PROMPT: [u32; 6] = [13764, 7, 4, 5, 221, 62];
pub const END: u32 = 3;
/// Word pieces in the longest text.
pub const MOST: usize = ROOM - PROMPT.len();

// The numbers from here to `BEHIND` were chosen by measuring on one card, an RTX 5070 Laptop (8 GB), in
// December 2026, with other recordings than the published benchmark has, some of them other parts of
// the same calls (lab/REPORT.md, sections 16 and 19 to 21).
//
// These decide what the text is: `SURE`, `SCORED_S` and `DENSE`, by which the guard drops a text, and
// `LOOSE`, by which a draft may settle a mark or a capital, and so now and then a word after it.
// `CLEAR` must stay above -0.69, the logarithm of one half, or the text could depend on the order in
// which numbers are added. tests/made_up_words.rs tests the guard.
//
// All others only decide what is offered as a draft and how much of it is checked in one step. The
// model checks every piece, so a bad value costs time, and on another card other values may be
// quicker. With `LOOSE` at 0 they cannot change the text: tests/engine.rs compares drafts of all
// kinds, also spoilt ones, with what the model writes piece by piece. With `LOOSE` as it is, another
// draft can settle a mark in another way: when all of them were changed at once, 4 of the 1089 texts
// of that benchmark got another mark or capital, and none another word.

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
/// A piece with a higher log probability is the model's choice in whatever order its numbers are
/// added: no other piece can be as likely.
const CLEAR: f32 = -0.65;
/// So few pieces over the last full 16 are left out, if a step has at least so many without them.
const SPILL: usize = 6;
const NARROW: usize = 64;
/// Most word pieces in one step: what text 0 lacks from the step before, all ways, all parts.
pub const WIDEST: usize = 2 * CHECK_MOST + (WAYS - 1) * BRANCH + OTHERS * OTHER + PARTS;
/// Word pieces a second that a guessed draft must have. With fewer, though the model has begun to
/// write, the guess has missed the talk, and the draft is written in parts.
const SPARSE: f32 = 0.8;
/// See `Engine::loose`. A draft comes from the guess layer, which hears the sound itself, or is the
/// text from while the person still talked. Where the model is in doubt which mark to write, or
/// whether with a capital, the draft may settle it, which saves steps. It never settles a word.
const LOOSE: f32 = 1.0;
/// What a step over one tile of 16 rows more costs, as a part of a whole step: for the first one,
/// the second and so on. One tile alone takes as long as two. A checked draft has at most so many.
const PRICES: [f32; 10] = [0.0, 0.0, 0.06, 0.12, 0.21, 0.14, 0.2, 0.18, 0.14, 0.22];
/// Other ways are worth less than they seem by so much.
const DOUBT: f32 = 2.0;
/// To check a piece of a draft behind a wrong one is worth so much of a step, for what it teaches.
const LESSON: f32 = 0.4;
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

/// The same faint noise for every phrase: PyTorch's normal numbers for seed 0, so that
/// the scores can be compared with those of the model in PyTorch.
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
    pairs: Rc<Pairs>,
    voice: Detector,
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
    /// How much less likely than the model's own piece one of the draft may be and still stand, as
    /// a difference of logarithms, if only a capital differs or which mark stands there. 0: the text
    /// is what the model writes piece by piece.
    pub loose: f32,
    /// Tests set it, to spoil the second half of every guess.
    pub misled: bool,
    /// Draft with the guess layer, if there is one, and not in parts.
    pub guesses: bool,
    /// Log probability of the text written so far, and of no text at all. NaN: not known, as after
    /// a correction; then `fit` tells it.
    odds: f32,
    none: f32,
    /// Decoder steps of the last phrase.
    pub steps: usize,
    /// The engine never leaves the thread that opened it.
    _fast: Fast,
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
    /// The checked pieces so far: the model's own, but for `Engine::loose`.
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
    /// What the guess layer heard, if the draft comes from it.
    forecast: Option<Forecast>,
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
    /// What the decoder looks at.
    Keys(usize),
    /// Weights for the next step.
    Bring,
    /// Tiles of word pieces, steps in a row.
    Next(usize, usize, usize),
}

/// Tells one model file from another by its length and 4 kB out of every 256 kB.
fn fingerprint(file: &Path) -> Result<u64> {
    let mut file = std::fs::File::open(file)?;
    let len = file.metadata()?.len();
    let mut print = 0xcbf2_9ce4_8422_2325 ^ len;
    let mut part = vec![];
    for at in (0..len).step_by(256 << 10) {
        file.seek(SeekFrom::Start(at))?;
        part.clear();
        (&mut file).take(4096).read_to_end(&mut part)?;
        for &b in &part {
            print = (print ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    Ok(print)
}

impl Engine {
    pub fn open(files: &Files) -> Result<Engine> {
        let gpu = Gpu::open()?;
        let module = Engine::kernels(&gpu, files)?;
        Engine::with(gpu, module, files)
    }

    /// The first step of `open`: the only one that may need the compiler.
    pub fn kernels(gpu: &Gpu, files: &Files) -> Result<Module> {
        gpu.compile(KERNELS, &files.cache, files.compiler.as_deref())
    }

    /// The second step: loads the model.
    pub fn with(gpu: Gpu, module: Module, files: &Files) -> Result<Engine> {
        let weights = Weights::open(&files.model.join("model.safetensors"))?;
        let pieces = Pieces::load(&files.model.join("tokenizer.json"), VOCABULARY)?;
        let file = files.model.join(GUESS_FILE);
        let guess = file.exists().then(|| Weights::open(&file)).transpose()?;
        let m = Model::load(gpu, module, weights, guess, &noise(LONGEST * HOP + WINDOW))?;
        let mut e = Engine {
            pieces,
            pairs: Rc::new(Pairs(vec![])),
            voice: Detector::open().map_err(Error)?,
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
            odds: f32::NAN,
            none: f32::NAN,
            loose: LOOSE,
            misled: false,
            guesses: m.guesses(),
            m,
            _fast: Fast::new(),
        };
        if e.guesses {
            e.pairs = Rc::new(Pairs::new(e.pairs(files)?));
        }
        Ok(e)
    }

    /// What the model writes after each single piece when it hears nothing. It takes a while, so it is
    /// kept beside the kernels, under the fingerprint of the model it belongs to: with `loose` above 0
    /// a draft may settle marks and capitals, so another model's file could change those.
    fn pairs(&mut self, files: &Files) -> Result<Vec<[(u32, f32); PAIRS]>> {
        const SIZE: usize = VOCABULARY * PAIRS * 8;
        let print = fingerprint(&files.model.join("model.safetensors"))?;
        let file = files.cache.join(format!("pairs-{PAIRS}-{print:016x}.bin"));
        let number = |b: &[u8; 4]| u32::from_le_bytes(*b);
        if let Ok(all) = std::fs::read(&file)
            && all.len() == SIZE
        {
            let pair = |b: &[u8; 8]| {
                let [id, p] = [0, 4].map(|i| number(b[i..i + 4].try_into().unwrap()));
                (id, f32::from_bits(p))
            };
            let all: Vec<_> = all.as_chunks::<8>().0.iter().map(pair).collect();
            // a damaged file is made again
            let falls = |a: &[(u32, f32); PAIRS]| a.is_sorted_by(|x, y| x.1 >= y.1);
            let right = |x: &(u32, f32)| x.0 < VOCABULARY as u32 && x.1 > 0.0 && x.1 <= 1.0;
            let table = all.as_chunks().0;
            if all.iter().all(right) && table.iter().all(falls) {
                return Ok(table.to_vec());
            }
        }
        self.hear(&[0.0; 16000])?;
        self.feed(0, &PROMPT)?;
        let at = PROMPT.len();
        let mut all = Vec::with_capacity(VOCABULARY);
        for ids in (0..VOCABULARY as u32).collect::<Vec<_>>().chunks(TEXTS - 16) {
            // only the first frame, because a model that hears nothing at all is lost
            let row = |(i, &id): (usize, &u32)| {
                let (text, trunk) = (i as i32 + 1, at as i32);
                Row { text, trunk, to: 1, ..self.main_row(at, id) }
            };
            let rows: Vec<Row> = ids.iter().enumerate().map(row).collect();
            self.step(&rows, 1)?;
            let scores = self.m.logits(rows.len().div_ceil(16))?;
            for scores in scores.chunks(VOCABULARY).take(rows.len()) {
                let top = scores.iter().copied().fold(f32::MIN, f32::max);
                let sum: f32 = scores.iter().map(|x| (x - top).exp()).sum();
                let mut best: Vec<u32> = (0..VOCABULARY as u32).collect();
                let order = |a: &u32, b: &u32| scores[*b as usize].total_cmp(&scores[*a as usize]);
                best.select_nth_unstable_by(PAIRS, order);
                best[..PAIRS].sort_unstable_by(order);
                all.push(std::array::from_fn(|k| {
                    (best[k], (scores[best[k] as usize] - top).exp() / sum)
                }));
            }
        }
        let bytes: Vec<u8> = all
            .iter()
            .flatten()
            .flat_map(|x: &(u32, f32)| [x.0, x.1.to_bits()].map(u32::to_le_bytes))
            .flatten()
            .collect();
        // without a place to keep it, it is made again next time
        let _ = std::fs::create_dir_all(&files.cache)
            .map_err(Error::from)
            .and_then(|()| keep(&file, &bytes));
        Ok(all)
    }

    fn run(&self, job: Job) -> Result<()> {
        let known = self.recorded.borrow().get(&job).cloned();
        let recording = match known {
            Some(r) => r,
            None => {
                let work = || match job {
                    Job::Hear(mt) => self.m.hear(mt),
                    Job::Keys(mt) => self.m.hear_keys(mt),
                    Job::Bring => self.m.bring(),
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

    /// Puts the samples where the card's first kernel finds them, which then does what the model's own
    /// processor does with them. Most sound was recorded in whole numbers of 16 bits: then these are
    /// enough, and only half as much has to go to the card. Returns whether they are.
    fn hand_over(&mut self, audio: &[f32]) -> bool {
        // SAFETY: a number of 32 bits has room for two of 16, and any bits make a number.
        let (_, short, _) = unsafe { self.m.samples.align_to_mut::<i16>() };
        // This sum has the whole number in its last bits. No casts, and a check without branches, so that
        // the compiler can use the processor's wide instructions
        const SHIFT: f32 = 12_582_912.0;
        let mut parts = audio.chunks(4096).zip(short.chunks_mut(4096));
        let whole = parts.all(|(from, to)| {
            let mut off = 0;
            for (x, to) in from.iter().zip(to) {
                let x = x * 32768.0;
                *to = (x + SHIFT).to_bits() as i16;
                off |= (*to as f32 != x) as u32;
            }
            off == 0
        });
        if !whole {
            self.m.samples[..audio.len()].copy_from_slice(audio);
        }
        whole
    }

    /// Hears a phrase. False: too short for any text.
    pub fn hear(&mut self, audio: &[f32]) -> Result<bool> {
        self.m.gpu.wait()?; // the last phrase may still be using the shared memory
        self.heard = 0;
        (self.odds, self.none) = (f32::NAN, f32::NAN);
        let frames = audio.len() / HOP;
        if frames > LONGEST {
            return fail(format!("phrases may be at most {} s long", LONGEST / 100));
        }
        if frames < 2 {
            return Ok(false); // nothing to hear, and the spread needs two frames
        }
        let audio = &audio[..audio.len().min(frames * HOP + WINDOW / 2)];
        let whole = self.hand_over(audio);
        let counts = Counts::of(frames);
        self.heard = counts.heard as usize;
        self.tiles = self.heard.div_ceil(16);
        self.m.about[0] = Sound { counts, samples: audio.len() as u32, whole: whole as u32 };
        self.run(Job::Hear(self.tiles))?;
        // The guess is ready here, and the first check is thought out while the card goes on
        self.m.gpu.mark()?;
        self.run(Job::Keys(self.tiles))?;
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
        self.m.gpu.mark()?;
        self.run(Job::Bring)?;
        self.m.gpu.wait_for_mark()?;
        self.steps += steps;
        Ok(&self.m.picked[..tiles * 16 * steps])
    }

    /// A piece of text 0, which hears everything.
    fn main_row(&self, at: usize, id: u32) -> Row {
        Row { id, text: 0, at: at as i32, from: 0, to: self.heard as i32, trunk: 0, want: -1 }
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

    /// A row that tells how likely it is that nothing was said: the piece that stands for no text,
    /// after which the model should end.
    fn no_text(&self) -> Row {
        let place = PROMPT.len();
        Row { text: TEXTS as i32 - 1, trunk: place as i32, ..self.main_row(place, PROMPT[0]) }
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
        // One row more tells how likely no text at all is: PROMPT's first piece, then the end
        let count = rows.len();
        rows.push(self.no_text());
        let first = self.step(&rows, 1)?[LAST..count].to_vec();
        self.odds = self.m.odds[LAST];
        self.none = self.m.none[3 * LAST + 1] + self.m.none[3 * count];
        let text = |(i, (&row, first)): (usize, (&Row, u32))| Text {
            row,
            done: first == self.end,
            out: if first == self.end { vec![] } else { vec![first] },
            most: if (1..=short).contains(&i) { SHORT_PART } else { PART },
        };
        Ok(rows[LAST..count].iter().zip(first).enumerate().map(text).collect())
    }

    /// Finishes text 0 without any draft, with so many steps in one go.
    fn go_on(&mut self, mut out: Vec<u32>, most: usize) -> Result<Vec<u32>> {
        while out.len() < MOST {
            let at = PROMPT.len() + out.len() - 1;
            let steps = most.min(MOST - out.len());
            let row = self.main_row(at, out[out.len() - 1]);
            let new: Vec<u32> = self.step(&[row], steps)?.iter().step_by(16).copied().collect();
            let end = new.iter().position(|&x| x == self.end);
            let count = end.map_or(steps, |end| end + 1);
            self.odds += (0..count).map(|i| self.m.odds[i * 16]).sum::<f32>();
            out.extend(&new[..end.unwrap_or(steps)]);
            if end.is_some() {
                return Ok(out);
            }
        }
        self.odds = f32::NAN; // it has no end
        Ok(out)
    }

    /// The text that the guess layer reads from the phrase just heard. Its work must be over.
    fn guess(&self) -> Vec<u32> {
        let frames = &self.m.guessed[..self.heard];
        let new = |i: usize| i == 0 || frames[i - 1] != frames[i];
        (0..frames.len()).filter(|&i| frames[i] != NOTHING && new(i)).map(|i| frames[i]).collect()
    }

    /// What it heard frame by frame, for other ways to read it.
    fn forecast(&self, other: impl Fn(usize, u32) -> u32) -> Forecast {
        // see `rank` in kernels.cu
        let score = |r: u32| f32::from_bits(if r >> 31 == 1 { r ^ 0x8000_0000 } else { !r });
        let likely = self.m.likely[..self.heard * LIKELY].iter().enumerate();
        let likely =
            likely.map(|(i, &x)| (other(i / LIKELY, !(x as u32)), score((x >> 32) as u32)));
        let nothing = self.m.levels[..self.heard].iter().copied();
        Forecast::new(nothing, likely, self.end, &self.pairs)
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

    /// The text of a phrase: the model's own, but for marks and capitals within `loose`. The guess
    /// layer drafts it and the model checks every piece. Without that layer, or if it heard too
    /// little, a short phrase is written plainly and a long one in parts that are then checked.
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
        self.m.gpu.wait_for_mark()?;
        let draft = self.guess();
        let spoilt = |frame: usize| self.misled && 2 * frame > self.heard;
        let forecast = self.forecast(|frame, id| id ^ spoilt(frame) as u32);
        if (draft.len() as f32) < SPARSE * audio.len() as f32 / 16000.0 || draft.is_empty() {
            return self.in_parts(audio);
        }
        // the first check reads the start of text 0 as well
        self.odds = 0.0;
        self.finish(&mut Writing { draft, forecast: Some(forecast), ..Writing::default() })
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
        let gain = self.gain();
        let doubtful = self.doubtful(audio, value, &text, gain)?;
        Ok(if doubtful { vec![] } else { text })
    }

    /// Whether the model wrote words for a sound without any. Only for the final text of the
    /// phrase heard last.
    pub fn made_up(&mut self, audio: &[f32], text: &[u32]) -> Result<bool> {
        let value = self.voice.highest(audio, SURE[1].0);
        self.doubtful(audio, value, text, f32::NAN)
    }

    /// How much likelier the last text of `clip` is than none, by the way. NaN: not known.
    pub fn gain(&self) -> f32 {
        self.odds - self.none
    }

    /// The detector hears no voice, or the text fits hardly better than none. `gain`: how much
    /// likelier the text is than none, NaN if that is not known.
    fn doubtful(&mut self, audio: &[f32], value: f32, text: &[u32], gain: f32) -> Result<bool> {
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
        if !gain.is_nan() {
            return Ok(gain < fits);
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

    /// The text, once the model has checked every piece. Only for the phrase heard last.
    pub fn finish(&mut self, w: &mut Writing) -> Result<Vec<u32>> {
        let _raised = Raised::new();
        while !w.done {
            self.check(w)?;
        }
        Ok(w.out.clone())
    }

    /// `check` for a guessed draft: the likeliest way on and beside it, where that is in doubt,
    /// others, each of which begins somewhere on it.
    fn look_ahead(&mut self, w: &mut Writing, f: &mut Forecast) -> Result<()> {
        let next = PROMPT.len() + w.out.len();
        f.go_to(&w.out);
        let opens = w.kept == 0;
        let fixed = next - w.kept + opens as usize;
        let price = |tiles: usize| PRICES.get(tiles).copied().unwrap_or(f32::INFINITY);
        let used = Cell::new(0);
        let room = |sure: &[f32]| {
            // The more of the way is checked now, the likelier no other step is needed
            let all = sure.len();
            let cost = |keep: usize| -> f32 {
                let more = match keep.checked_sub(1) {
                    Some(k) if keep < all => sure[k] + LESSON * (1.0 - sure[k]),
                    None if all > 0 => 1.0,
                    _ => 0.0,
                };
                (0..(fixed + keep).div_ceil(16)).map(price).sum::<f32>() + more
            };
            let (mut keep, mut best) = (all, cost(all));
            for tiles in fixed.div_ceil(16).max(2)..(fixed + all).div_ceil(16) {
                let cut = tiles * 16 - fixed;
                if cost(cut) < best {
                    (keep, best) = (cut, cost(cut));
                }
            }
            used.set((fixed + keep).div_ceil(16).max(2));
            (keep, used.get() * 16 - fixed - keep)
        };
        let worth = |more: usize| DOUBT * price(used.get() + more);
        let tree = f.grow(ROOM - next, TEXTS - 2, room, worth);
        let known = |at: usize| {
            let id = PROMPT.get(at).copied().unwrap_or_else(|| w.out[at - PROMPT.len()]);
            self.main_row(at, id)
        };
        let mut rows: Vec<Row> = (w.kept..next).map(known).collect();
        let last = rows.len() - 1;
        rows.extend(tree.main.iter().enumerate().map(|(k, &id)| self.main_row(next + k, id)));
        for i in 1..rows.len() {
            rows[i - 1].want = rows[i].id as i32;
        }
        let mut begins = vec![];
        for (i, (depth, way)) in tree.ways.iter().enumerate() {
            begins.push(rows.len());
            rows.extend(way.iter().enumerate().map(|(k, &id)| Row {
                text: i as i32 + 1,
                trunk: (next + depth) as i32,
                want: way.get(k + 1).map_or(-1, |&x| x as i32),
                ..self.main_row(next + depth + k, id)
            }));
        }
        if opens {
            rows.push(self.no_text());
        }
        let answers = self.step(&rows, 1)?.to_vec();
        if opens {
            self.none = self.m.none[3 * last + 1] + self.m.none[3 * (rows.len() - 1)];
        }
        let odds = |row: usize| self.m.odds[row];
        let loose = self.loose;
        let near = |row: usize| loose > 0.0 && self.m.none[3 * row + 2] + loose >= self.m.odds[row];
        // Pieces taken from another way have now been read by text 0 as well
        let place = |i: usize| (w.kept + i + 1).checked_sub(PROMPT.len());
        let same = |i: usize, id: u32| {
            let before = place(i).and_then(|at| w.out[..at].last().copied());
            answers[i] == id || near(i) && self.pieces.same_words(before, answers[i], id)
        };
        let other = |&i: &usize| place(i).is_some_and(|at| !same(i, w.out[at]));
        if let Some(i) = (0..last).find(other) {
            w.out.truncate(place(i).unwrap_or(0));
            w.done = answers[i] == self.end;
            if !w.done {
                w.out.push(answers[i]);
            }
            w.kept += i + 1;
            w.flows = false;
            self.odds = f32::NAN;
            return Ok(());
        }
        // The likeliest way: the row before each piece, and what the model writes there
        let main = &tree.main;
        let lined = opens || w.flows;
        let take = |k: usize| match main.get(k) {
            Some(&piece)
                if (k > 0 || lined)
                    && near(last + k)
                    && self.pieces.same_words(
                        if k > 0 { Some(main[k - 1]) } else { w.out.last().copied() },
                        piece,
                        answers[last + k],
                    ) =>
            {
                piece
            }
            _ => answers[last + k],
        };
        let own: Vec<u32> = (0..=main.len()).map(take).collect();
        let right = own.iter().zip(main).take_while(|(a, b)| a == b).count();
        let (mut good, mut won) = (right, None);
        for (i, (depth, way)) in tree.ways.iter().enumerate() {
            if *depth > right || own[*depth] != way[0] {
                continue;
            }
            let more =
                1 + way[1..].iter().zip(&answers[begins[i]..]).take_while(|(a, b)| a == b).count();
            if depth + more > good {
                (good, won) = (depth + more, Some(i));
            }
        }
        // the rows that the new pieces come after, and these pieces
        let (from, mut new): (Vec<usize>, Vec<u32>) = match won {
            None => ((last..=last + good).collect(), own[..=good].to_vec()),
            Some(i) => {
                let depth = tree.ways[i].0;
                let begin = begins[i];
                let more = good - depth;
                let mut new = own[..=depth].to_vec();
                new.extend(&answers[begin..begin + more]);
                ((last..=last + depth).chain(begin..begin + more).collect(), new)
            }
        };
        // a mark of the draft has its own odds, not those of the model's
        let said = |r: usize, id: u32| {
            if id == answers[r] { odds(r) } else { self.m.none[3 * r + 2] }
        };
        let each: Vec<f32> = from.iter().zip(&new).map(|(&r, &id)| said(r, id)).collect();
        let sum = |count: usize| each[..count].iter().sum::<f32>();
        w.draft.clone_from(main);
        w.near = right;
        w.flows = won.is_none() && right == main.len();
        // text 0 has read so much of it
        let read = next + tree.ways.get(won.unwrap_or(usize::MAX)).map_or(good, |x| x.0);
        if let Some(end) = new.iter().position(|&x| x == self.end) {
            // text 0 has the last word: other ways add the same numbers in another order
            w.done = from[..=end].iter().all(|&r| r <= last + main.len() || odds(r) > CLEAR);
            new.truncate(end);
            w.out.extend(&new);
            self.odds += sum(end + w.done as usize);
            w.kept = read;
            return Ok(());
        }
        let mut pasts = vec![past(&w.out)];
        main.iter().for_each(|&id| pasts.push(after(&pasts[pasts.len() - 1], id)));
        self.odds += sum(good + 1);
        w.out.extend(&new);
        w.kept = read;
        // what the model said after pieces that were not reached
        let chance = |x: f32| x.exp();
        let mut learn = |past, row: usize, draft: Option<&u32>| {
            let draft = draft.filter(|&&d| d != answers[row]);
            f.answers.push(Answer {
                past,
                own: (answers[row], chance(odds(row))),
                draft: draft.map_or((NOBODY, 0.0), |&d| (d, chance(self.m.none[3 * row + 2]))),
            });
        };
        for ((depth, way), &begin) in tree.ways.iter().zip(&begins) {
            let mut past = pasts[*depth];
            for (k, &id) in way.iter().enumerate() {
                past = after(&past, id);
                learn(past, begin + k, way.get(k + 1));
            }
        }
        for k in (right..main.len()).rev() {
            learn(pasts[k + 1], last + 1 + k, main.get(k + 1));
        }
        w.done = w.out.len() >= MOST;
        if w.done {
            w.out.truncate(MOST);
            self.odds = f32::NAN; // it has no end
        }
        Ok(())
    }

    /// One step: checks the draft from where it is known to be right, and writes the parts on.
    fn check(&mut self, w: &mut Writing) -> Result<()> {
        if let Some(mut f) = w.forecast.take() {
            let result = self.look_ahead(w, &mut f);
            w.forecast = Some(f);
            return result;
        }
        let writing = w.parts.iter().any(|p| !p.done);
        let drafting = w.parts[..w.joined].iter().any(|p| !p.done);
        if !w.drafted && w.joined > 0 {
            let texts: Vec<&[u32]> = w.parts[..w.joined].iter().map(|p| &p.out[..]).collect();
            (w.draft, w.from) = self.pieces.join_from(&texts);
            self.pieces.remember(&mut w.draft, &w.lessons);
            w.drafted = !drafting; // from now on corrections stay
        }
        let next = PROMPT.len() + w.out.len(); // the place of the next piece
        let wrote: Vec<&[u32]> = w.parts.iter().map(|p| &p.out[..]).collect();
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
        for i in 1..rows.len() {
            rows[i - 1].want = rows[i].id as i32;
        }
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
            let want = |k: usize| w.draft.get(k).map_or(-1, |&id| id as i32);
            if i == 0 {
                rows[last].want = want(from);
            }
            let (text, trunk) = if i == 0 { (0, 0) } else { ((PARTS + i) as i32, next as i32) };
            rows.extend(w.draft[from..][..len].iter().enumerate().map(|(k, &id)| Row {
                text,
                trunk,
                want: want(from + k + 1),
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
        let odds = |row: usize| self.m.odds[row];
        // A piece of the draft stands in for the model's own if it is as good, or nearly
        let loose = self.loose;
        let near = |row: usize| loose > 0.0 && self.m.none[3 * row + 2] + loose >= self.m.odds[row];
        let take = |row: usize, before: Option<u32>, piece: Option<&u32>| match piece {
            Some(&piece) if near(row) && self.pieces.same_words(before, piece, answers[row]) => {
                piece
            }
            _ => answers[row],
        };
        for (p, &new) in w.parts.iter_mut().filter(|p| !p.done).zip(&answers[first_part..]) {
            p.write(new, &self.pieces, self.end);
        }
        // Pieces taken from a branch have now been read by text 0 as well. A branch adds the same
        // numbers in another order, so where two pieces are as good as equal it may choose the other
        let place = |i: usize| (w.kept + i + 1).checked_sub(PROMPT.len()); // none: in the prompt
        let same = |i: usize, id: u32| {
            let before = place(i).and_then(|at| w.out[..at].last().copied());
            answers[i] == id || near(i) && self.pieces.same_words(before, answers[i], id)
        };
        let other = |&i: &usize| place(i).is_some_and(|at| !same(i, w.out[at]));
        if let Some(i) = (0..last).find(other) {
            w.out.truncate(place(i).unwrap_or(0));
            w.done = answers[i] == self.end;
            if !w.done {
                w.out.push(answers[i]);
            }
            w.kept += i + 1;
            w.near = self.pieces.again(&w.draft, w.near, &w.out);
            w.flows = false;
            self.odds = f32::NAN;
            return Ok(());
        }
        // The way on with the most right pieces, and what the model writes after them
        let (mut good, mut way) = (0, None);
        let mut best = vec![answers[last]];
        let mut from_row = 0; // of the answers after the first one in `best`
        for (i, &(from, len, row)) in ways.iter().enumerate() {
            let mine = |k: usize| w.draft.get(from + k);
            let first =
                if i == 0 { take(last, w.out.last().copied(), mine(0)) } else { answers[last] };
            let mut own = vec![first];
            own.extend((0..len).map(|k| take(row + k, mine(k).copied(), mine(k + 1))));
            let run = own.iter().zip(&w.draft[from..][..len]).take_while(|(a, b)| a == b).count();
            if way.is_none() || run > good {
                (good, way, best, from_row) = (run, Some((i, from)), own, row);
            }
        }
        let mut by_part = false;
        for (pieces, row) in tried {
            let mut own = vec![answers[last]];
            own.extend(&answers[row..row + pieces.len()]);
            let run = own.iter().zip(pieces).take_while(|(a, b)| a == b).count();
            if run > good {
                (good, best, by_part, from_row) = (run, own, true, row);
            }
        }
        // a mark of the draft has its own odds, not those of the model's
        let said = |(i, &id): (usize, &u32)| {
            let row = if i == 0 { last } else { from_row + i - 1 };
            if id == answers[row] { odds(row) } else { self.m.none[3 * row + 2] }
        };
        let each: Vec<f32> = best.iter().enumerate().map(said).collect();
        let sum = |count: usize| each[..count.max(1)].iter().sum::<f32>();
        if let Some(end) = best[..=good].iter().position(|&x| x == self.end) {
            w.out.extend(&best[..end]);
            w.done = end == 0 || !by_part && matches!(way, Some((0, _)));
            self.odds += sum(end + w.done as usize);
            if !w.done {
                // text 0 has the last word: it reads these pieces in the next step
                w.kept = next;
                w.near = self.pieces.again(&w.draft, w.near, &w.out);
                w.flows = false;
            }
            return Ok(());
        }
        self.odds += sum(good + 1);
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
        if w.done {
            w.out.truncate(MOST);
            self.odds = f32::NAN; // it has no end
        }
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
