//! The model on the graphics card: its weights, and the order in which its kernels run.

use crate::gpu::{Arg, Buffer, Error, Gpu, Kernel, Module, Pinned, Result};
use crate::weights::{Matrix, Weights, in_turns, round16, tiled, wide};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

pub const HOP: usize = 160; // samples from one sound frame to the next
pub const WINDOW: usize = 400; // samples in one
pub const LONGEST: usize = 1600; // sound frames in the longest phrase
pub const VOCABULARY: usize = 16384;
pub const ROOM: usize = 160; // word pieces of one text, as in kernels.cu
pub const TEXTS: usize = 64; // texts kept side by side
pub const TILES: usize = 40; // most tiles of 16 word pieces in one step
pub const STEPS: usize = 4; // at most in one go

const BANDS: usize = 128;
const CHANNELS: usize = 256;
const EAR: usize = 768; // width of the encoder
const EAR_UP: usize = 2304;
const EAR_LAYERS: usize = 24;
const EAR_HEAD: usize = 96;
const PEN: usize = 1024; // width of the decoder
const PEN_UP: usize = 3072;
const PEN_LAYERS: usize = 4;
const PEN_HEAD: usize = 128;
const EPS: f32 = 2.441_406_2e-10;
const TILE: usize = 512; // bytes

/// Sound tiles (16 encoder frames each) of the longest phrase.
pub const SOUND_TILES: usize = LONGEST.div_ceil(BANDS);

macro_rules! kernels {
    ($($name:ident)*) => {
        struct Kernels { $($name: Kernel,)* }
        impl Kernels {
            fn find(m: &Module) -> Result<Kernels> {
                Ok(Kernels { $($name: m.kernel(stringify!($name), stringify!($name))?,)* })
            }
        }
    };
}
kernels!(fetch fetch_sound features feature_stats conv_first conv_apart conv_mix conv_flat
    multiply_whole multiply_thin row_norm encoder_attention encoder_attention_long conv_time sound_keys
    long_multiply long_values long_keys_whole long_keys_pairs embed bring text_attention
    sound_attention next_pick guess_pick guess_tops chances chance);

/// Tiles that a block of a product makes, down and across, and how many warps share them.
pub type Shape = [usize; 3];

/// Kernels that come in several shapes, which suit short and long phrases.
struct Shaped {
    name: &'static str,
    kinds: Vec<(Shape, Kernel)>,
}

/// Added to the last number of a shape: its kernel also brings weights for the next ones, see `Ahead`.
const EARLY: usize = 100_000;

/// From so many tiles of sound on, a phrase is long.
const LONG_FROM: usize = 7;

/// The warps of a tall block, if the last number of a shape stands for one: down (0: for all rows),
/// across, and so many that share the columns. kernels.cu says what its digits mean.
fn tall(code: usize) -> Option<[usize; 3]> {
    (code >= 10_000).then_some([code / 1000 % 10, code / 100 % 10, code / 10 % 10])
}

const UPS: [Shape; 17] = [
    [1, 2, 100_004],
    [2, 2, 100_004],
    [1, 2, 112_142],
    [1, 4, 112_121],
    [1, 2, 120_112],
    [1, 2, 60412],
    [1, 4, 60211],
    [1, 4, 65222],
    [2, 2, 62422],
    [1, 2, 4],
    [1, 2, 8],
    [1, 4, 4],
    [2, 2, 4],
    [2, 2, 8],
    [2, 4, 2],
    [4, 2, 4],
    [4, 4, 2],
];
const ADDS: [Shape; 15] = [
    [1, 2, 100_004],
    [1, 2, 100_008],
    [2, 2, 100_004],
    [1, 2, 112_142],
    [1, 2, 73242],
    [1, 2, 75222],
    [2, 2, 72232],
    [1, 2, 4],
    [1, 2, 8],
    [1, 4, 4],
    [2, 2, 4],
    [2, 2, 8],
    [2, 4, 2],
    [4, 2, 4],
    [4, 4, 2],
];
const NEXTS: [Shape; 2] = [[1, 4, 10111], [1, 4, 20111]];
const HEAD_SHAPES: [Shape; 8] = [
    [1, 6, 100_004],
    [1, 6, 112_122],
    [1, 6, 63222],
    [1, 6, 64122],
    [1, 6, 65212],
    [1, 6, 1],
    [1, 6, 2],
    [1, 6, 4],
];
/// The decoder's blocks have one tile of rows for each warp down.
const PEN_SHAPES: [Shape; 6] =
    [[1, 1, 11182], [1, 2, 11182], [2, 2, 11182], [2, 2, 11144], [1, 4, 11142], [1, 4, 11182]];
/// Those for `few_up`, whose tiles come in pairs.
const PEN_PAIR_SHAPES: [Shape; 5] =
    [[1, 2, 11182], [2, 2, 11182], [2, 2, 11144], [1, 4, 11142], [1, 4, 11182]];
/// Bytes of the next kernel's weights that a kernel of the decoder asks for early.
const SOON: usize = 256 << 10;

/// Names for `shaped`, the kernels behind them, and their shapes.
pub const SHAPED: [(&str, &str, &[Shape]); 6] = [
    ("guess_piece", "guess_piece", &NEXTS),
    ("feed_up", "feed_up", &UPS),
    ("feed_down", "add_to", &ADDS),
    ("conv_up", "conv_up", &UPS),
    ("add", "add_to", &ADDS),
    ("ear_heads", "ear_heads", &HEAD_SHAPES),
];
pub const PEN_SHAPED: [(&str, &str, &[Shape]); 6] = [
    ("text_heads", "text_heads", &PEN_SHAPES),
    ("sound_questions", "sound_questions", &PEN_SHAPES),
    ("few_add", "few_add", &PEN_SHAPES),
    ("few_down", "few_add", &PEN_SHAPES),
    ("few_up", "few_up", &PEN_PAIR_SHAPES),
    ("next_piece", "next_piece", &PEN_SHAPES),
];

/// How far ahead of itself a kernel of hearing brings weights, in bytes, and how many blocks it has
/// just for that (0: all its warps ask for some while they work). On longer phrases the card's memory
/// is not what holds the kernels up.
fn early(mt: usize) -> (u64, usize) {
    const MB: u64 = 1 << 20;
    match mt {
        0..=2 => (4 * MB, 18),
        3..=5 => (15 * MB / 2, 36),
        6 => (4 * MB, 36),
        _ => (0, 0),
    }
}

/// The shape that was fastest for this many tiles of sound or text.
fn fastest(name: &str, mt: usize) -> Shape {
    match (name, mt) {
        // On up to 9 tiles, these bring weights for the next ones
        ("feed_up", 0..=1) => [1, 2, 100_004],
        ("feed_up", 2) => [2, 2, 100_004],
        ("feed_up", 3 | 4 | 6) => [1, 4, 112_121],
        ("feed_up", 5..=6) => [1, 2, 120_112],
        ("feed_up", 7..=8) => [1, 2, 60412],
        ("feed_up", _) => [1, 4, 60211],
        ("feed_down", 0..=2) => [1, 2, 100_008],
        ("feed_down", 3) => [1, 2, 100_004],
        ("feed_down", 4..=6) => [2, 2, 100_004],
        ("feed_down", 7..=9) => [1, 2, 73242],
        ("feed_down", 10..=12) => [2, 2, 72232],
        ("feed_down", _) => [1, 2, 75222],
        ("conv_up", 2) => [1, 2, 112_142],
        ("conv_up", 0..=3) => [1, 2, 100_004],
        ("conv_up", 4..=6) => [2, 2, 100_004],
        ("conv_up", 7..=12) => [2, 2, 62422],
        ("conv_up", _) => [1, 4, 65222],
        ("add", 0..=3) => [1, 2, 100_008],
        ("add", 4) => [1, 2, 100_004],
        ("add", 5..=6) => [2, 2, 100_004],
        ("add", 7..=9) => [1, 2, 73242],
        ("add", 10..=12) => [2, 2, 72232],
        ("add", _) => [1, 2, 75222],
        ("ear_heads", 0..=3) => [1, 6, 100_004],
        ("ear_heads", 4..=6) => [1, 6, 112_122],
        ("ear_heads", 7..=9) => [1, 6, 63222],
        ("ear_heads", 10..=12) => [1, 6, 64122],
        ("ear_heads", _) => [1, 6, 65212],
        ("guess_piece", 13..) => [1, 4, 20111],
        ("guess_piece", _) => [1, 4, 10111],
        // The decoder's. How many warps share the columns decides the order of the sums, so it is the
        // same for all numbers of rows: a row's result must not depend on the rows beside it.
        ("few_up", 2 | 4) => [2, 2, 11144],
        ("few_up" | "next_piece", _) => [1, 4, 11142],
        ("text_heads", 2..) => [1, 4, 11182],
        ("few_add" | "few_down", 0..=3) => [1, 1, 11182],
        ("few_add" | "few_down", _) => [2, 2, 11182],
        _ => [1, 2, 11182],
    }
}

macro_rules! args {
    ($($x:expr),* $(,)?) => { &[$(Arg::from($x)),*] };
}

/// Weights in the encoder's one long buffer, where they lie in the order in which they are needed.
struct Span {
    at: u64,
    end: u64,
}

impl From<&Span> for Arg {
    fn from(x: &Span) -> Self {
        Arg::from(x.at)
    }
}

struct FeedForward {
    up: Span,
    up_bias: Buffer,
    down: Span,
    down_bias: Buffer,
}

struct EarLayer {
    first: FeedForward,
    heads: Span,
    head_norm: Buffer,
    out: Span,
    out_bias: Buffer,
    conv_up: Span,
    conv_up_bias: Buffer,
    filter: Buffer,
    filter_bias: Buffer,
    after: Buffer,
    conv_out: Span,
    conv_out_bias: Buffer,
    second: FeedForward,
}

struct PenLayer {
    heads: Buffer,
    head_norm: Buffer,
    out: Buffer,
    asks: Buffer,
    ask_norm: Buffer,
    sound_out: Buffer,
    up: Buffer,
    down: Buffer,
    keys: Buffer,
    said: Buffer,
}

/// The filters in front of the encoder: weights and shifts.
struct Filters {
    first: [Buffer; 2],
    apart: [[Buffer; 2]; 2],
    mix: [[Buffer; 2]; 2],
    out: (Span, Buffer),
}

/// Frames of one phrase: of the sound, and after each filter that halves them.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub sound: u32,
    pub half: u32,
    pub quarter: u32,
    pub heard: u32,
}

impl Counts {
    pub fn of(sound: usize) -> Counts {
        let sound = sound as u32;
        let half = sound.div_ceil(2);
        let quarter = half.div_ceil(2);
        Counts { sound, half, quarter, heard: quarter.div_ceil(2) }
    }
}

/// A phrase as the card finds it in the shared memory: its lengths, and what its samples are.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    pub counts: Counts,
    pub samples: u32,
    /// 1: whole numbers of 16 bits, 0: real ones.
    pub whole: u32,
}

/// One word piece for the decoder: its number, its text (below 0: none), its place, and the
/// frames it hears.
/// A text may be a branch of text 0: it sees that text's places before `trunk`, and its own after.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub id: u32,
    pub text: i32,
    pub at: i32,
    pub from: i32,
    pub to: i32,
    pub trunk: i32,
    /// The piece that the draft has next, or -1: the card tells how likely that one is.
    pub want: i32,
}

/// 16 of them, and for all together: the texts, their last places, and the sound tiles.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Rows {
    texts: i32,
    from: i32,
    to: i32,
    none: i32,
    text: [i32; TEXTS],
    last: [i32; TEXTS],
    row: [Row; 16],
}

impl Rows {
    pub fn of(rows: &[Row]) -> Rows {
        assert!(rows.len() <= 16 && !rows.is_empty());
        let mut out = Rows {
            texts: 0,
            from: rows.iter().map(|r| r.from).min().unwrap_or(0) / 16,
            to: (rows.iter().map(|r| r.to).max().unwrap_or(0) + 15) / 16,
            none: 0,
            text: [0; TEXTS],
            last: [0; TEXTS],
            row: [Row { id: 0, text: -1, at: 0, from: 0, to: 0, trunk: 0, want: -1 }; 16],
        };
        for (i, r) in rows.iter().enumerate() {
            assert!((0..TEXTS as i32).contains(&r.text) && (0..ROOM as i32).contains(&r.at));
            assert!((r.id as usize) < VOCABULARY && r.from >= 0 && r.trunk <= ROOM as i32);
            out.row[i] = *r;
            out.look_at(r.text, r.at);
            if r.trunk > 0 {
                out.look_at(0, r.trunk - 1);
            }
        }
        out
    }

    /// Makes the memory of `text` up to a place part of what the rows may look at.
    fn look_at(&mut self, text: i32, last: i32) {
        let used = self.texts as usize;
        let i = self.text[..used].iter().position(|&t| t == text).unwrap_or(used);
        if i == used {
            self.texts += 1;
        }
        (self.text[i], self.last[i]) = (text, self.last[i].max(last));
    }
}

pub struct Model {
    pub gpu: Gpu,
    k: Kernels,
    shaped: Vec<Shaped>,
    /// Shapes to use in place of the fastest ones, for tuning.
    pub shapes: RefCell<HashMap<&'static str, Shape>>,
    _module: Module,
    /// All weights of the encoder in one line, and up to where kernels have brought them so far.
    line: Buffer,
    brought: Cell<u64>,
    ear: Vec<EarLayer>,
    ear_norm: Buffer,
    ear_turns: Buffer,
    filters: Filters,
    window: Buffer,
    circle: Buffer,
    mel: Buffer,
    range: Buffer,
    bridge: Span,
    sound_keys: Span,
    sound_key_norm: Buffer,
    sound_values: Span,
    pen: Vec<PenLayer>,
    pen_norm: Buffer,
    pen_turns: Buffer,
    table: Buffer,
    // What the kernels read and write
    wave: Buffer,
    counts: Buffer,
    /// Shared memory: the phrase and what there is to know about it. A kernel brings them to the card,
    /// which starts sooner than a copy by the driver.
    pub samples: Pinned<f32>,
    pub about: Pinned<Sound>,
    noise: Buffer,
    ids: Buffer,
    rows: Buffer,
    /// Shared memory: rows to read, and the piece after each of them, step by step.
    pub asked: Pinned<Rows>,
    pub picked: Pinned<u32>,
    /// The likeliest piece of every encoder frame, or NOTHING.
    pub guessed: Pinned<u32>,
    /// The LIKELY best ones, see `rank` in kernels.cu, and those of NOTHING.
    pub likely: Pinned<u64>,
    pub levels: Pinned<f32>,
    tops: Buffer,
    /// The log probability of each piece in `picked`, and those of END and of
    /// PROMPT's first piece, which stands for no text, in its place.
    pub odds: Pinned<f32>,
    pub none: Pinned<f32>,
    sums: Buffer,
    ends: Buffer,
    guess: Option<Guess>,
    pub wanted_ids: Buffer,
    pub chances: Buffer,
    best: Buffer,
    some: Buffer,
    wanted: Buffer,
    pub sound: Buffer,
    pub stats: Buffer,
    side: [Buffer; 2],
    pub x: Buffer,
    y: Buffer,
    pub z: Buffer,
    wide: Buffer,
    values: Buffer,
    keys_heard: Buffer,
    values_heard: Buffer,
    pub text: Buffer,
    asks: Buffer,
    answers: Buffer,
    /// For each head of keys, how many of its parts are there.
    done: Buffer,
    text_up: Buffer,
}

/// A small layer, trained apart from the model, that guesses the whole text from the finished
/// encoder in one look. The guess is only a draft: the model checks every piece of it.
struct Guess {
    up: Span,
    up_bias: Buffer,
    down: Span,
    down_bias: Buffer,
    norm: Buffer,
    blank: Buffer,
}

/// The file with it, beside the model's own. Without it texts are drafted in parts.
pub const GUESS_FILE: &str = "guess.safetensors";
const GUESS_UP: usize = 1536;
/// Pieces of each frame in `likely`.
pub const LIKELY: usize = 8;
/// In `guessed`: no new piece in this frame.
pub const NOTHING: u32 = u32::MAX;

/// Cosines, then sines, for every position.
fn turns(positions: usize, head: usize) -> Vec<f32> {
    let half = head / 2;
    let mut out = Vec::with_capacity(positions * head);
    for p in 0..positions {
        let angle = |i: usize| {
            let speed = 1.0 / 10000f32.powf((2 * i) as f32 / head as f32);
            (p as f32 * speed) as f64
        };
        out.extend((0..half).map(|i| wide(round16(angle(i).cos() as f32))));
        out.extend((0..half).map(|i| wide(round16(angle(i).sin() as f32))));
    }
    out
}

/// Puts the weight of the norm before a product into the product's own weights.
fn fold(m: &mut Matrix, norm: &[f32]) {
    for row in m.data.chunks_exact_mut(norm.len()) {
        row.iter_mut().zip(norm).for_each(|(x, n)| *x = round16(wide(*x) * n));
    }
}

/// Tiles with 12 bits for each number in place of 16, as `ThinTile` in kernels.cu wants them. All but
/// 1 in 10000 keep their value: only those over 2^15 times smaller than the largest of their 16 rows
/// are moved to the least size there is. Eight rows of tiles lie side by side, see `thin_at` there.
fn thin(tiles: &[u16], across: usize) -> Vec<u32> {
    let group = 8 * across; // tiles in eight rows
    assert!(tiles.len().is_multiple_of(group * 256), "the rows of thin weights come in 8 x 16");
    let mut out = vec![0u32; tiles.len() / 256 * 96 + tiles.len() / 256 / across];
    let (words, least) = out.split_at_mut(tiles.len() / 256 * 96);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let part = (least.len() / 8).div_ceil(workers);
    std::thread::scope(|s| {
        let work = tiles.chunks(part * group * 256).zip(words.chunks_mut(part * group * 96));
        for ((tiles, words), least) in work.zip(least.chunks_mut(part * 8)) {
            s.spawn(move || {
                for (i, (row, least)) in tiles.chunks(across * 256).zip(least).enumerate() {
                    let most = row.iter().map(|x| x & 0x7f80).max().unwrap_or(0);
                    let low = most.saturating_sub(15 << 7).max(1 << 7);
                    *least = low as u32 * 0x1_0001;
                    for (k, tile) in row.chunks(256).enumerate() {
                        let at = i / 8 * group + k * 8 + i % 8;
                        thin_tile(tile, low, &mut words[at * 96..][..96]);
                    }
                }
            });
        }
    });
    out
}

fn thin_tile(tile: &[u16], low: u16, words: &mut [u32]) {
    let short = |x: u16| (x & 0x8000 | ((x & 0x7fff).max(low) - low)) as u32;
    for (t, x) in tile.chunks(8).enumerate() {
        let [a, b, c, d] = [0, 2, 4, 6].map(|i| short(x[i]) | short(x[i + 1]) << 16);
        words[2 * t] = a | (d & 0x000f_000f) << 11;
        words[2 * t + 1] = b | (d & 0x00f0_00f0) << 7;
        words[64 + t] = c | (d & 0x0700_0700) << 3 | (d & 0x8000_8000) >> 1;
    }
}

/// Reads and uploads weights.
struct Loader<'a> {
    w: Weights,
    gpu: &'a Gpu,
    /// The encoder's weights, and how many bytes of them are there.
    line: Option<Buffer>,
    used: usize,
}

impl Loader<'_> {
    fn get(&mut self, name: &str, rows: usize, cols: usize) -> Result<Matrix> {
        self.w.get(name, rows, cols)
    }

    fn tiles<'a>(&self, rows: impl IntoIterator<Item = &'a [u16]>) -> Result<Buffer> {
        self.gpu.upload(&tiled(rows))
    }

    /// Puts a matrix behind the others in the encoder's buffer.
    fn queue<'a>(&mut self, rows: impl IntoIterator<Item = &'a [u16]>) -> Result<Span> {
        let (data, line) = (tiled(rows), self.line.as_ref().expect("the encoder's buffer"));
        let at = self.used;
        self.gpu.write(line, at, &data)?;
        self.gpu.wait()?;
        self.used += size_of_val(&data[..]);
        Ok(Span { at: line.plus(at), end: line.plus(self.used) })
    }

    fn queue_matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<Span> {
        let m = self.get(name, rows, cols)?;
        self.queue(m.iter())
    }

    fn matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<Buffer> {
        let m = self.get(name, rows, cols)?;
        self.tiles(m.iter())
    }

    /// Tiles for the kernels that take thin weights.
    fn thin<'a>(&self, rows: impl IntoIterator<Item = &'a [u16]>) -> Result<Buffer> {
        let rows: Vec<&[u16]> = rows.into_iter().collect();
        self.gpu.upload(&thin(&tiled(rows.iter().copied()), rows[0].len() / 16))
    }

    fn thin_matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<Buffer> {
        let m = self.get(name, rows, cols)?;
        self.thin(m.iter())
    }

    fn floats(&mut self, name: &str, count: usize) -> Result<Buffer> {
        self.gpu.upload(&self.w.floats(name, count)?)
    }

    fn feed_forward(&mut self, norm: &str, name: &str) -> Result<FeedForward> {
        let part = |x: &str, y: &str| format!("{name}.{x}_proj.{y}");
        let scale = self.w.floats(norm, EAR)?;
        let mut gate = self.get(&part("gate", "weight"), EAR_UP, EAR)?;
        let mut up = self.get(&part("up", "weight"), EAR_UP, EAR)?;
        fold(&mut gate, &scale);
        fold(&mut up, &scale);
        let gate_bias = self.get(&part("gate", "bias"), EAR_UP, 1)?;
        let up_bias = self.get(&part("up", "bias"), EAR_UP, 1)?;
        let bias = in_turns(&gate_bias.data, &up_bias.data, 1);
        Ok(FeedForward {
            up: self.queue(in_turns(&gate.data, &up.data, EAR))?,
            up_bias: self.gpu.upload(&bias.iter().map(|b| wide(b[0])).collect::<Vec<_>>())?,
            down: {
                let down = self.get(&part("down", "weight"), EAR, EAR_UP)?;
                self.queue(down.iter())?
            },
            down_bias: self.floats(&part("down", "bias"), EAR)?,
        })
    }

    fn ear_layer(&mut self, i: usize) -> Result<EarLayer> {
        let name = |x: &str| format!("encoder.layers.{i}.{x}");
        let mut q = self.get(&name("self_attn.linear_q.weight"), EAR, EAR)?;
        let mut k = self.get(&name("self_attn.linear_k.weight"), EAR, EAR)?;
        let mut v = self.get(&name("self_attn.linear_v.weight"), EAR, EAR)?;
        let scale = self.w.floats(&name("norm_self_att.weight"), EAR)?;
        [&mut q, &mut k, &mut v].into_iter().for_each(|m| fold(m, &scale));
        let q_norm = self.w.floats(&name("self_attn.q_norm.weight"), EAR_HEAD)?;
        let k_norm = self.w.floats(&name("self_attn.k_norm.weight"), EAR_HEAD)?;
        let count = EAR / EAR_HEAD;
        // The first half goes on, the second decides how much of it
        let mut up = self.get(&name("conv.pointwise_conv1.weight"), 2 * EAR, EAR)?;
        fold(&mut up, &self.w.floats(&name("norm_conv.weight"), EAR)?);
        let up_bias = self.get(&name("conv.pointwise_conv1.bias"), 2 * EAR, 1)?;
        let (value, gate) = up.data.split_at(EAR * EAR);
        let (value_bias, gate_bias) = up_bias.data.split_at(EAR);
        let bias: Vec<f32> =
            in_turns(gate_bias, value_bias, 1).iter().map(|b| wide(b[0])).collect();
        let mut batch = |x: &str| self.w.floats(&name(&format!("conv.batch_norm.{x}")), EAR);
        let (w, b) = (batch("weight")?, batch("bias")?);
        let (mean, spread) = (batch("running_mean")?, batch("running_var")?);
        let after: Vec<f32> = (0..EAR)
            .flat_map(|i| {
                let factor = w[i] / (spread[i] + 1e-5).sqrt();
                [factor, b[i] - mean[i] * factor]
            })
            .collect();
        let out = self.get(&name("self_attn.linear_out.weight"), EAR, EAR)?;
        let conv_out = self.get(&name("conv.pointwise_conv2.weight"), EAR, EAR)?;
        // In the order of `hear_layer`
        let first =
            self.feed_forward(&name("norm_feed_forward1.weight"), &name("feed_forward1"))?;
        let heads = self.queue(q.iter().chain(k.iter()).chain(v.iter()))?;
        let out = self.queue(out.iter())?;
        let conv_up = self.queue(in_turns(gate, value, EAR))?;
        let conv_out = self.queue(conv_out.iter())?;
        let second =
            self.feed_forward(&name("norm_feed_forward2.weight"), &name("feed_forward2"))?;
        Ok(EarLayer {
            first,
            heads,
            head_norm: self.gpu.upload(&[q_norm.repeat(count), k_norm.repeat(count)].concat())?,
            out,
            out_bias: self.floats(&name("self_attn.linear_out.bias"), EAR)?,
            conv_up,
            conv_up_bias: self.gpu.upload(&bias)?,
            filter: self.floats(&name("conv.depthwise_conv.weight"), EAR * 9)?,
            filter_bias: self.floats(&name("conv.depthwise_conv.bias"), EAR)?,
            after: self.gpu.upload(&after)?,
            conv_out,
            conv_out_bias: self.floats(&name("conv.pointwise_conv2.bias"), EAR)?,
            second,
        })
    }

    fn filters(&mut self) -> Result<Filters> {
        let name = |i: &str, x: &str| format!("encoder.pre_encode.{i}.{x}");
        let mut small = |i: &str| -> Result<[Buffer; 2]> {
            let weight = self.floats(&name(i, "weight"), CHANNELS * 9)?;
            Ok([weight, self.floats(&name(i, "bias"), CHANNELS)?])
        };
        let (first, apart) = (small("conv.0")?, [small("conv.2")?, small("conv.5")?]);
        let mut mix = |i: &str| -> Result<[Buffer; 2]> {
            let weight = self.matrix(&name(i, "weight"), CHANNELS, CHANNELS)?;
            Ok([weight, self.floats(&name(i, "bias"), CHANNELS)?])
        };
        let mix = [mix("conv.3")?, mix("conv.6")?];
        // The model lays channels out band by band within a channel, the kernels the other way
        let out = self.get(&name("out", "weight"), EAR, CHANNELS * 16)?;
        let turned: Vec<u16> = out
            .iter()
            .flat_map(|row| (0..CHANNELS * 16).map(|i| row[i % CHANNELS * 16 + i / CHANNELS]))
            .collect();
        let bias = self.floats(&name("out", "bias"), EAR)?;
        let out = (self.queue(turned.chunks(CHANNELS * 16))?, bias);
        Ok(Filters { first, apart, mix, out })
    }

    fn pen_layer(&mut self, i: usize) -> Result<PenLayer> {
        let name = |x: &str| format!("transf_decoder._decoder.layers.{i}.{x}.weight");
        let mut heads = [
            self.get(&name("self_attention.q_proj"), PEN, PEN)?,
            self.get(&name("self_attention.k_proj"), PEN / 2, PEN)?,
            self.get(&name("self_attention.v_proj"), PEN / 2, PEN)?,
        ];
        let scale = self.w.floats(&name("self_norm"), PEN)?;
        heads.iter_mut().for_each(|m| fold(m, &scale));
        let q_norm = self.w.floats(&name("self_attention.q_norm"), PEN_HEAD)?;
        let k_norm = self.w.floats(&name("self_attention.k_norm"), PEN_HEAD)?;
        let ask_norm = self.w.floats(&name("cross_attention.q_norm"), PEN_HEAD)?;
        let mut asks = self.get(&name("cross_attention.q_proj"), PEN, PEN)?;
        fold(&mut asks, &self.w.floats(&name("cross_norm"), PEN)?);
        let mut gate = self.get(&name("ffn.gate_proj"), PEN_UP, PEN)?;
        let mut up = self.get(&name("ffn.up_proj"), PEN_UP, PEN)?;
        let scale = self.w.floats(&name("ffn_norm"), PEN)?;
        [&mut gate, &mut up].into_iter().for_each(|m| fold(m, &scale));
        let memory = TEXTS * ROOM / 16 * (PEN / 2 / 16) * TILE;
        Ok(PenLayer {
            heads: self.thin(heads.iter().flat_map(|m| m.iter()))?,
            head_norm: self.gpu.upload(&[q_norm, k_norm].concat())?,
            out: self.thin_matrix(&name("self_attention.o_proj"), PEN, PEN)?,
            asks: self.thin(asks.iter())?,
            ask_norm: self.gpu.upload(&ask_norm)?,
            sound_out: self.thin_matrix(&name("cross_attention.o_proj"), PEN, PEN)?,
            up: self.thin(in_turns(&gate.data, &up.data, PEN))?,
            down: self.thin_matrix(&name("ffn.down_proj"), PEN, PEN_UP)?,
            keys: self.gpu.alloc(memory)?,
            said: self.gpu.alloc(memory)?,
        })
    }

    fn guess(&mut self) -> Result<Guess> {
        let up = self.get("up", 2 * GUESS_UP, EAR)?;
        let (gate, value) = up.data.split_at(GUESS_UP * EAR);
        let up_bias = self.get("up_bias", 2 * GUESS_UP, 1)?;
        let (gate_bias, value_bias) = up_bias.data.split_at(GUESS_UP);
        let bias: Vec<f32> =
            in_turns(gate_bias, value_bias, 1).iter().map(|b| wide(b[0])).collect();
        let (norm, blank) = (self.w.floats("norm", PEN)?, self.w.floats("blank", PEN)?);
        let blank: Vec<f32> = blank.iter().zip(&norm).map(|(b, n)| b * n).collect();
        Ok(Guess {
            up: self.queue(in_turns(gate, value, EAR))?,
            up_bias: self.gpu.upload(&bias)?,
            down: self.queue_matrix("down", PEN, GUESS_UP)?,
            down_bias: self.floats("down_bias", PEN)?,
            norm: self.gpu.upload(&norm)?,
            blank: self.gpu.upload(&blank)?,
        })
    }

    /// One matrix for all decoder layers' keys (or values) of the sound.
    fn heard(&mut self, which: &str) -> Result<Span> {
        let mut all = vec![];
        for i in 0..PEN_LAYERS {
            let name = format!("transf_decoder._decoder.layers.{i}.cross_attention.{which}.weight");
            all.push(self.get(&name, PEN, PEN)?);
        }
        self.queue(all.iter().flat_map(|m| m.iter()))
    }
}

impl Model {
    pub fn load(
        gpu: Gpu,
        module: Module,
        weights: Weights,
        guess: Option<Weights>,
        noise: &[f32],
    ) -> Result<Model> {
        let k = Kernels::find(&module)?;
        let mut shaped = vec![];
        for (label, kernel, shapes) in SHAPED.into_iter().chain(PEN_SHAPED) {
            let mut kinds = vec![];
            for s in shapes {
                let name = format!("{kernel}_{}_{}_{}", s[0], s[1], s[2]);
                kinds.push((*s, module.kernel(&name, label)?));
            }
            shaped.push(Shaped { name: label, kinds });
        }
        const FEED: usize = 3 * EAR_UP * EAR; // numbers of one feed forward's weights
        let line = CHANNELS * 16 * EAR
            + EAR_LAYERS * (2 * FEED + 7 * EAR * EAR)
            + PEN * (EAR + 2 * PEN_LAYERS * PEN)
            + if guess.is_some() { GUESS_UP * (2 * EAR + PEN) } else { 0 };
        let line = Some(gpu.alloc(2 * line)?);
        let mut l = Loader { w: weights, gpu: &gpu, line, used: 0 };
        let filters = l.filters()?;
        let ear = (0..EAR_LAYERS).map(|i| l.ear_layer(i)).collect::<Result<_>>()?;
        let pen = (0..PEN_LAYERS).map(|i| l.pen_layer(i)).collect::<Result<_>>()?;
        let (ear_norm, bridge) = (
            l.floats("encoder.final_norm.weight", EAR)?,
            l.queue_matrix("transf_decoder._decoder.encoder_bridge.weight", PEN, EAR)?,
        );
        // The guess is made before the keys and values
        let guess = guess.map(|w| {
            let mut own = Loader { w, gpu: &gpu, line: l.line.take(), used: l.used };
            let guess = own.guess();
            (l.line, l.used) = (own.line, own.used);
            guess
        });
        let guess = guess.transpose().map_err(|e| Error(format!("{GUESS_FILE}: {e}")))?;
        let mut key_norm = vec![];
        for i in 0..PEN_LAYERS {
            let name = format!("transf_decoder._decoder.layers.{i}.cross_attention.k_norm.weight");
            key_norm.extend(l.w.floats(&name, PEN_HEAD)?.repeat(PEN / PEN_HEAD));
        }
        let (sound_keys, sound_values) = (l.heard("k_proj")?, l.heard("v_proj")?);
        let pen_norm = l.floats("transf_decoder._decoder.final_norm.weight", PEN)?;
        let table = l.thin_matrix(
            "transf_decoder._decoder.embedding.token_embedding.weight",
            VOCABULARY,
            PEN,
        )?;
        let line = l.line.take().expect("the encoder's buffer");
        assert_eq!(line.bytes, l.used);
        let g = &gpu;
        let circle: Vec<[f32; 2]> = (0..512)
            .map(|i| {
                let a = -std::f64::consts::TAU * i as f64 / 512.0;
                [a.cos() as f32, a.sin() as f32]
            })
            .collect();
        let window: Vec<f32> = (0..WINDOW)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / (WINDOW - 1) as f64;
                (0.5 - 0.5 * a.cos()) as f32
            })
            .collect();
        let (mel, range) = mel_filters();
        let (sound, half) = (SOUND_TILES * BANDS, SOUND_TILES * BANDS / 2);
        let ear_bytes = |cols: usize| SOUND_TILES * cols / 16 * TILE;
        let pen_bytes = |cols: usize| TILES * cols / 16 * TILE;
        Ok(Model {
            k,
            shaped,
            shapes: RefCell::default(),
            brought: Cell::new(0),
            line,
            ear,
            ear_norm,
            ear_turns: g.upload(&turns(SOUND_TILES * 16, EAR_HEAD))?,
            filters,
            window: g.upload(&window)?,
            circle: g.upload(&circle)?,
            mel: g.upload(&mel)?,
            range: g.upload(&range)?,
            bridge,
            sound_keys,
            sound_key_norm: g.upload(&key_norm)?,
            sound_values,
            pen,
            pen_norm,
            pen_turns: g.upload(&turns(ROOM, PEN_HEAD))?,
            table,
            // `fetch_sound` writes whole blocks of 1024 samples
            wave: g.alloc((sound * HOP + WINDOW).next_multiple_of(1024) * 4)?,
            counts: g.alloc(size_of::<Counts>())?,
            samples: g.pinned(sound * HOP + WINDOW)?,
            about: g.pinned(1)?,
            noise: g.upload(noise)?,
            ids: g.alloc(TEXTS * ROOM * 4)?,
            rows: g.alloc(TILES * size_of::<Rows>())?,
            asked: g.pinned(TILES)?,
            picked: g.pinned(TILES * 16 * STEPS)?,
            guessed: g.pinned(SOUND_TILES * 16)?,
            likely: g.pinned(SOUND_TILES * 16 * LIKELY)?,
            levels: g.pinned(SOUND_TILES * 16)?,
            tops: g.alloc(SOUND_TILES * 16 * 256 * 8)?,
            odds: g.pinned(TILES * 16 * STEPS)?,
            none: g.pinned(TILES * 16 * STEPS * 3)?,
            sums: g.alloc(TILES * 16 * 2 * 4)?,
            ends: g.alloc(TILES * 16 * 3 * 4)?,
            guess,
            wanted_ids: g.alloc(TILES * 16 * 4)?,
            chances: g.alloc(TILES * 16 * 4)?,
            best: g.alloc(TILES * 16 * 8)?,
            some: g.alloc(TILES * 16 * 256 * 8)?,
            wanted: g.alloc(TILES * 16 * 4)?,
            sound: g.alloc(sound * BANDS * 4)?,
            stats: g.alloc(2 * BANDS * 4)?,
            side: [g.alloc(half * 4 * 16 * TILE)?, g.alloc(half * 4 * 16 * TILE)?],
            x: g.alloc(ear_bytes(EAR))?,
            y: g.alloc(ear_bytes(PEN))?,
            z: g.alloc(ear_bytes(PEN))?,
            wide: g.alloc(ear_bytes(2 * EAR_UP))?,
            values: g.alloc(ear_bytes(EAR))?,
            keys_heard: g.alloc(ear_bytes(PEN * PEN_LAYERS))?,
            values_heard: g.alloc(ear_bytes(PEN * PEN_LAYERS))?,
            text: g.alloc(pen_bytes(PEN))?,
            asks: g.alloc(pen_bytes(PEN))?,
            answers: g.alloc(pen_bytes(PEN))?,
            done: g.alloc(TILES * 4 * 4)?,
            text_up: g.alloc(pen_bytes(PEN_UP))?,
            _module: module,
            gpu,
        })
    }

    fn norm(&self, x: &Buffer, weight: &Buffer, out: &Buffer, mt: usize, kt: usize) -> Result<()> {
        self.gpu.launch(self.k.row_norm, mt, 128, args![x, weight, out, kt, EPS])
    }

    fn shape(&self, name: &str, mt: usize) -> Shape {
        self.shapes.borrow().get(name).copied().unwrap_or_else(|| fastest(name, mt))
    }

    /// Starts one of the products that come in several shapes. It makes `mt` x `nt` tiles.
    fn product(&self, name: &str, mt: usize, nt: usize, args: &[Arg]) -> Result<()> {
        self.product_with(name, mt, nt, 0, args)
    }

    /// The same with `more` blocks, if the shape is one for `EARLY`.
    fn product_with(
        &self,
        name: &str,
        mt: usize,
        nt: usize,
        more: usize,
        args: &[Arg],
    ) -> Result<()> {
        let [down, across, warps] = self.shape(name, mt);
        let (warps, more) = if warps >= EARLY { (warps - EARLY, more) } else { (warps, 0) };
        if let Some([high, wide, share]) = tall(warps) {
            let high = if high == 0 { mt.div_ceil(down) } else { high };
            let blocks = more + mt.div_ceil(down * high) * nt.div_ceil(across * wide);
            return self.launch(name, mt, blocks, 32 * high * wide * share, args);
        }
        let blocks = more + mt.div_ceil(down) * nt.div_ceil(across);
        self.launch(name, mt, blocks, 32 * warps, args)
    }

    /// Starts the kernel `name` in its shape for `mt`.
    fn launch(
        &self,
        name: &str,
        mt: usize,
        blocks: usize,
        threads: usize,
        args: &[Arg],
    ) -> Result<()> {
        let shape = self.shape(name, mt);
        let of = self.shaped.iter().find(|s| s.name == name).expect("a name from SHAPED");
        let (_, kernel) = of.kinds.iter().find(|k| k.0 == shape).expect("a shape from SHAPED");
        self.gpu.launch(*kernel, blocks, threads, args)
    }

    /// A product with weights of the encoder's line. Its kernel also brings the weights behind them,
    /// as far as `early` says, but for those that others have brought before.
    fn encode(&self, name: &str, [mt, nt]: [usize; 2], own: &Span, args: &[Arg]) -> Result<()> {
        let (far, blocks) = early(mt);
        let from = own.end.max(self.brought.get());
        let to = (own.end + far).min(self.line.at + self.line.bytes as u64);
        let tiles = to.saturating_sub(from) as usize / TILE;
        let blocks = if tiles > 0 { blocks } else { 0 };
        self.brought.set(from.max(to));
        let args = [args, args![from, tiles, blocks]].concat();
        self.product_with(name, mt, nt, blocks, &args)
    }

    /// x += scale * (a * b + bias)
    fn add(&self, a: &Buffer, b: &Span, bias: &Buffer, scale: f32, mt: usize) -> Result<()> {
        let nt = EAR / 16;
        self.encode("add", [mt, nt], b, args![a, b, bias, &self.x, scale, mt, nt, nt])
    }

    fn multiply(
        &self,
        a: impl Into<Arg>,
        b: impl Into<Arg>,
        bias: Option<&Buffer>,
        out: &Buffer,
        [mt, nt, kt]: [usize; 3],
    ) -> Result<()> {
        let (a, b): (Arg, Arg) = (a.into(), b.into());
        let args = args![a, b, bias.map_or(0, |b| b.at), out, mt, nt, kt];
        self.gpu.launch(self.k.multiply_whole, mt.div_ceil(2) * nt.div_ceil(2), 128, args)
    }

    fn feed_forward(&self, f: &FeedForward, mt: usize) -> Result<()> {
        let (kt, nt, up) = (EAR / 16, 2 * EAR_UP / 16, EAR_UP / 16);
        let (x, norm) = (&self.x, 0u64); // the norm's weight is in the product's
        let args = args![x, &f.up, norm, &f.up_bias, &self.wide, mt, nt, kt, EPS];
        self.encode("feed_up", [mt, nt], &f.up, args)?;
        let args = args![&self.wide, &f.down, &f.down_bias, &self.x, 0.5f32, mt, kt, up];
        self.encode("feed_down", [mt, kt], &f.down, args)
    }

    /// Sound features and the first filters, for `mt` tiles of encoder frames.
    pub fn hear_start(&self, mt: usize) -> Result<()> {
        let (g, k, f, n) = (&self.gpu, &self.k, &self.filters, &self.counts);
        self.brought.set(self.line.at);
        let words = mt * BANDS * HOP + WINDOW;
        let (about, sound) = (self.about.address(), self.samples.address());
        let args = args![about, sound, &self.noise, &self.wave, n];
        g.launch(k.fetch_sound, words.div_ceil(1024), 256, args)?;
        let args =
            args![&self.wave, &self.window, &self.circle, &self.mel, &self.range, &self.sound, n];
        g.launch(k.features, mt * BANDS / 2, 64, args)?;
        g.launch(k.feature_stats, 16, 256, args![&self.sound, &self.stats, n])?;
        let [a, b] = &self.side;
        let args = args![&self.sound, &self.stats, &f.first[0], &f.first[1], a, n];
        g.launch(k.conv_first, mt * 64 * 4 * 4, 32, args)?;
        let args = args![a, &f.apart[0][0], &f.apart[0][1], b, n, 4usize];
        g.launch(k.conv_apart, mt * 32 * 2 * 16, 32, args)?;
        let tiles = mt * 32 * 2;
        let args = args![b, &f.mix[0][0], &f.mix[0][1], a, tiles];
        g.launch(k.conv_mix, tiles / 4 * 8, 32, args)?;
        let args = args![a, &f.apart[1][0], &f.apart[1][1], b, n, 2usize];
        g.launch(k.conv_apart, mt * 16 * 16, 32, args)?;
        let args = args![b, &f.mix[1][0], &f.mix[1][1], a, mt * 16];
        g.launch(k.conv_flat, mt * 4 * 8, 32, args)?;
        let nt = EAR / 16;
        if mt >= LONG_FROM {
            let args = args![a, &f.out.0, &f.out.1, &self.x, mt, nt, CHANNELS];
            return g.launch(k.long_multiply, mt.div_ceil(4) * nt / 4, 384, args);
        }
        self.multiply(a, &f.out.0, Some(&f.out.1), &self.x, [mt, nt, CHANNELS])
    }

    pub fn hear_layer(&self, i: usize, mt: usize) -> Result<()> {
        let (g, k, l, n) = (&self.gpu, &self.k, &self.ear[i], &self.counts);
        let across = EAR / 16;
        self.feed_forward(&l.first, mt)?;
        let (x, norm) = (&self.x, 0u64); // the norm's weight is in the product's
        let args = args![
            x,
            &l.heads,
            norm,
            &l.head_norm,
            &self.ear_turns,
            &self.wide,
            &self.values,
            mt,
            EPS
        ];
        self.encode("ear_heads", [mt, 3 * across], &l.heads, args)?;
        let args = args![&self.wide, &self.values, &self.z, mt, n];
        if mt <= 12 {
            g.launch(k.encoder_attention, mt * 8, 128, args)?;
        } else {
            g.launch(k.encoder_attention_long, mt.div_ceil(2) * 8, 192, args)?;
        }
        self.add(&self.z, &l.out, &l.out_bias, 1.0, mt)?;
        let nt = 2 * across;
        let (x, norm) = (&self.x, 0u64); // the norm's weight is in the product's
        let args = args![x, &l.conv_up, norm, &l.conv_up_bias, &self.wide, mt, nt, across, EPS];
        self.encode("conv_up", [mt, nt], &l.conv_up, args)?;
        let args = args![&self.wide, &l.filter, &l.filter_bias, &l.after, &self.z, n, across];
        g.launch(k.conv_time, mt * across, 32, args)?;
        self.add(&self.z, &l.conv_out, &l.conv_out_bias, 1.0, mt)?;
        self.feed_forward(&l.second, mt)
    }

    /// Last norm and the decoder's view of the states, in `z`. Then the guess.
    pub fn hear_guess(&self, mt: usize) -> Result<()> {
        let (g, k, y, z, across) = (&self.gpu, &self.k, &self.y, &self.z, PEN / 16);
        self.norm(&self.x, &self.ear_norm, y, mt, EAR / 16)?;
        if mt >= LONG_FROM {
            let bridge = args![y, &self.bridge, 0u64, z, mt, across, EAR / 16];
            g.launch(k.long_multiply, mt.div_ceil(4) * across / 4, 384, bridge)?;
        } else {
            self.multiply(y, &self.bridge, None, z, [mt, across, EAR / 16])?;
        }
        self.guess.as_ref().map_or(Ok(()), |l| self.guess_text(l, mt))
    }

    /// The keys and values for the decoder's look at the sound, from `z`.
    pub fn hear_keys(&self, mt: usize) -> Result<()> {
        let (across, all) = (PEN / 16, PEN * PEN_LAYERS / 16);
        let (g, k, z) = (&self.gpu, &self.k, &self.z);
        let (keys, norm) = (&self.sound_keys, &self.sound_key_norm);
        let args = args![z, keys, norm, &self.keys_heard, mt, all, across, EPS];
        if mt >= LONG_FROM {
            if mt <= 12 {
                g.launch(k.long_keys_whole, all / 8, 32 * mt, args)?;
            } else {
                // more warps than a processor has room for
                g.launch(k.long_keys_pairs, mt.div_ceil(2) * all / 8, 64, args)?;
            }
            let args = args![&self.sound_values, z, 0u64, &self.values_heard, all, mt, across];
            g.launch(k.long_values, all / 8 * mt.div_ceil(4), 256, args)
        } else {
            g.launch(k.sound_keys, mt * all / 8, 64, args)?;
            self.multiply(&self.sound_values, z, None, &self.values_heard, [all, mt, across])
        }
    }

    /// From the encoder's last states in `y` and the decoder's view of them in `z` to a piece for every
    /// frame. The keys need `z` afterwards, so this adds to a copy, in memory of the decoder, which
    /// has nothing to do yet.
    fn guess_text(&self, l: &Guess, mt: usize) -> Result<()> {
        let (across, up) = (PEN / 16, GUESS_UP / 16);
        let (states, scaled) = (&self.answers, &self.asks);
        let words = mt * across * TILE / 4;
        self.gpu.launch(self.k.fetch, words.div_ceil(256), 256, args![&self.z, states, words])?;
        let args = args![&self.y, &l.up, 0u64, &l.up_bias, &self.wide, mt, 2 * up, EAR / 16, 0f32];
        self.encode("feed_up", [mt, 2 * up], &l.up, args)?;
        let args = args![&self.wide, &l.down, &l.down_bias, states, 1f32, mt, across, up];
        self.encode("feed_down", [mt, across], &l.down, args)?;
        self.norm(states, &l.norm, scaled, mt, across)?;
        let args = args![scaled, &self.table, &self.best, &self.sums, &self.ends, mt, &self.tops];
        self.product("guess_piece", mt, VOCABULARY / 16, args)?;
        let args = args![
            states,
            &l.blank,
            &self.best,
            self.guessed.address(),
            across,
            EPS,
            &self.sums,
            self.levels.address()
        ];
        self.gpu.launch(self.k.guess_pick, mt, 32, args)?;
        self.gpu.launch(self.k.guess_tops, mt * 4, 128, args![&self.tops, self.likely.address()])
    }

    /// Whether there is a layer that guesses texts.
    pub fn guesses(&self) -> bool {
        self.guess.is_some()
    }

    /// Everything up to the guess.
    pub fn hear(&self, mt: usize) -> Result<()> {
        self.hear_start(mt)?;
        (0..EAR_LAYERS).try_for_each(|i| self.hear_layer(i, mt))?;
        self.hear_guess(mt)
    }

    /// The decoder over the first `mt` entries of `rows`, `shift` places further on.
    /// `heard`: how many sound tiles the keys were made for.
    fn read(&self, mt: usize, shift: usize, heard: usize) -> Result<()> {
        let (g, k, rows, across) = (&self.gpu, &self.k, &self.rows, PEN / 16);
        let x = &self.text;
        if shift == 0 {
            let words = mt * size_of::<Rows>() / 4;
            let args = args![self.asked.address(), rows, words];
            g.launch(k.fetch, words.div_ceil(256), 256, args)?;
        }
        // Each kernel also asks for the weights of the next one that has any
        let soon = |b: &Buffer| [Arg::from(b), Arg::from(b.bytes.min(SOON) / 128)];
        let with = |args: &[Arg], next: &Buffer| [args, &soon(next)].concat();
        let args = args![&self.ids, &self.table, x, rows, shift, across];
        g.launch(k.embed, mt, 128, &with(args, &self.pen[0].heads))?;
        for (i, l) in self.pen.iter().enumerate() {
            let (norm, turns) = (&l.head_norm, &self.pen_turns);
            let args = args![
                x,
                &l.heads,
                norm,
                turns,
                &self.asks,
                &self.answers,
                &self.done,
                &l.keys,
                &l.said,
                rows,
                shift,
                mt,
                EPS
            ];
            self.product("text_heads", mt, 128, &with(args, &l.out))?;
            let (asks, answers) = (&self.asks, &self.answers);
            let args = args![asks, &l.keys, &l.said, answers, rows, shift, mt, norm, turns, EPS];
            g.launch(k.text_attention, mt * 8, 128, &with(args, &l.asks))?;
            let args = args![&self.answers, &l.out, x, mt, across];
            self.product("few_add", mt, across, &with(args, &l.asks))?;
            let args = args![x, &l.asks, &self.asks, mt, EPS];
            self.product("sound_questions", mt, across, &with(args, &l.sound_out))?;
            let (keys, values) = (&self.keys_heard, &self.values_heard);
            let args = args![asks, keys, values, answers, rows, i, mt, heard, &l.ask_norm, EPS];
            g.launch(k.sound_attention, mt * 8, 128, &with(args, &l.up))?;
            let args = args![&self.answers, &l.sound_out, x, mt, across];
            self.product("few_add", mt, across, &with(args, &l.up))?;
            let args = args![x, &l.up, &self.text_up, mt, EPS];
            self.product("few_up", mt, 2 * PEN_UP / 16, &with(args, &l.down))?;
            let args = args![&self.text_up, &l.down, x, mt, PEN_UP / 16];
            let next = self.pen.get(i + 1).map_or(&self.table, |l| &l.heads);
            self.product("few_down", mt, across, &with(args, next))?;
        }
        Ok(())
    }

    /// Asks for the weights of the decoder's first layer, so that the card's memory does not rest while
    /// the processor thinks about the next step.
    pub fn bring(&self) -> Result<()> {
        let l = &self.pen[0];
        [&l.heads, &l.out, &l.asks, &l.sound_out, &l.up]
            .into_iter()
            .try_for_each(|b| self.gpu.launch(self.k.bring, 144, 256, args![b, b.bytes / 128]))
    }

    /// The likeliest piece after each row goes to `picked`.
    pub fn next(&self, mt: usize, shift: usize, heard: usize) -> Result<()> {
        self.read(mt, shift, heard)?;
        let (g, k, rows) = (&self.gpu, &self.k, &self.rows);
        let args = args![
            &self.text,
            &self.table,
            &self.pen_norm,
            &self.best,
            &self.sums,
            &self.ends,
            rows,
            mt,
            EPS
        ];
        self.product("next_piece", mt, VOCABULARY / 16, args)?;
        let picked = self.picked.address();
        let (odds, none) = (self.odds.address(), self.none.address());
        let args = args![
            &self.best, &self.ids, picked, rows, shift, mt, &self.sums, &self.ends, odds, none
        ];
        g.launch(k.next_pick, mt, 16, args)
    }

    /// Log probability of the piece after each row, to `chances`.
    pub fn score(&self, mt: usize, heard: usize) -> Result<()> {
        self.read(mt, 0, heard)?;
        let (g, k, some, wanted) = (&self.gpu, &self.k, &self.some, &self.wanted);
        let (table, norm, rows) = (&self.table, &self.pen_norm, &self.rows);
        let args = args![&self.text, table, norm, &self.wanted_ids, some, wanted, rows, mt, EPS];
        g.launch(k.chances, mt * VOCABULARY / 64, 64, args)?;
        g.launch(k.chance, (mt * 16).div_ceil(32), 32, args![some, wanted, &self.chances])
    }

    /// For tests: every piece's score after each row of the last step, row by row.
    pub fn logits(&self, mt: usize) -> Result<Vec<f32>> {
        let (across, all) = (PEN / 16, VOCABULARY / 16);
        let out = self.gpu.alloc(mt * all * TILE)?;
        self.norm(&self.text, &self.pen_norm, &self.asks, mt, across)?;
        let args = args![&self.asks, &self.table, 0u64, &out, mt, all, across];
        self.gpu.launch(self.k.multiply_thin, mt.div_ceil(2) * all / 2, 128, args)?;
        self.matrix(&out, mt * 16, VOCABULARY)
    }

    /// For tests: a matrix of tiles as rows of numbers.
    pub fn matrix(&self, from: &Buffer, rows: usize, cols: usize) -> Result<Vec<f32>> {
        let mut raw = vec![0u16; rows.next_multiple_of(16) * cols];
        self.gpu.read(from, 0, &mut raw)?;
        let at = |i| wide(raw[crate::weights::place(i / cols, i % cols, cols / 16)]);
        Ok((0..rows * cols).map(at).collect())
    }
}

/// 128 triangles over the 257 frequencies on Slaney's scale, and where each one starts and ends.
fn mel_filters() -> (Vec<f32>, Vec<[i32; 2]>) {
    const FREQUENCIES: usize = 257;
    let step = 27f64 / 6.4f64.ln();
    let mel = |hz: f64| if hz < 1000.0 { hz * 0.015 } else { 15.0 + (hz / 1000.0).ln() * step };
    let hz = |m: f64| if m < 15.0 { m / 0.015 } else { 1000.0 * ((m - 15.0) / step).exp() };
    let edge = |i: usize| hz(mel(8000.0) * i as f64 / (BANDS + 1) as f64);
    let (mut all, mut range) = (vec![], vec![]);
    for b in 0..BANDS {
        let (low, middle, high) = (edge(b), edge(b + 1), edge(b + 2));
        let row: Vec<f32> = (0..FREQUENCIES)
            .map(|k| {
                let f = 8000.0 * k as f64 / (FREQUENCIES - 1) as f64;
                let rise = ((f - low) / (middle - low)).min((high - f) / (high - middle));
                (rise.max(0.0) * 2.0 / (high - low)) as f32
            })
            .collect();
        let first = row.iter().position(|&x| x > 0.0).unwrap_or(0);
        let last = row.iter().rposition(|&x| x > 0.0).map_or(0, |i| i + 1);
        range.push([first as i32, last as i32]);
        all.extend(row);
    }
    (all, range)
}
