//! The model on the graphics card: its weights, and the order in which its kernels run.

use crate::gpu::{Arg, Buffer, Error, Gpu, Kernel, Module, Pinned, Result};
use crate::weights::{Matrix, Weights, in_turns, round16, tiled, wide};
use std::cell::RefCell;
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
kernels!(fetch features feature_stats conv_first conv_apart conv_mix conv_flat multiply row_norm
    encoder_attention conv_time sound_keys embed text_attention
    sound_attention next_pick guess_pick chances chance);

/// Tiles that a block of a product makes, down and across, and how many warps share them.
pub type Shape = [usize; 3];

/// Kernels that come in several shapes, which suit short and long phrases.
struct Shaped {
    name: &'static str,
    kinds: Vec<(Shape, Kernel)>,
}

const SHAPES: [Shape; 6] = [[1, 2, 4], [1, 2, 8], [1, 4, 4], [2, 2, 4], [2, 2, 8], [2, 4, 2]];
const HEAD_SHAPES: [Shape; 3] = [[1, 6, 1], [1, 6, 2], [1, 6, 4]];
/// The decoder has few rows, so its blocks are always one tile high. In place of that comes the
/// number of tiles that a warp has on their way.
const PEN_SHAPES: [Shape; 8] =
    [[2, 4, 4], [4, 4, 4], [2, 4, 8], [4, 4, 2], [4, 2, 8], [4, 4, 8], [4, 8, 2], [2, 8, 4]];
const PEN_HEAD_SHAPES: [Shape; 3] = [[2, 8, 4], [4, 8, 4], [4, 8, 2]];

/// Names for `shaped`, the kernels behind them, and their shapes.
pub const SHAPED: [(&str, &str, &[Shape]); 5] = [
    ("feed_up", "feed_up", &SHAPES),
    ("feed_down", "add_to", &SHAPES),
    ("conv_up", "conv_up", &SHAPES),
    ("add", "add_to", &SHAPES),
    ("ear_heads", "ear_heads", &HEAD_SHAPES),
];
pub const PEN_SHAPED: [(&str, &str, &[Shape]); 6] = [
    ("text_heads", "text_heads", &PEN_HEAD_SHAPES),
    ("sound_questions", "sound_questions", &PEN_HEAD_SHAPES),
    ("few_add", "few_add", &PEN_SHAPES),
    ("few_down", "few_add", &PEN_SHAPES),
    ("few_up", "few_up", &PEN_SHAPES),
    ("next_piece", "next_piece", &PEN_SHAPES),
];

/// The shape that was fastest for this many tiles of sound or text, and whether the norm before
/// the product is done in the same kernel.
fn fastest(name: &str, mt: usize) -> (Shape, bool) {
    match name {
        "feed_up" => {
            if mt < 4 {
                ([1, 2, 4], true)
            } else {
                ([2, 4, 2], false)
            }
        }
        "feed_down" => (
            if mt < 2 {
                [1, 2, 8]
            } else if mt < 7 {
                [2, 2, 8]
            } else {
                [2, 2, 4]
            },
            true,
        ),
        "conv_up" => {
            if mt < 7 {
                ([1, 2, 4], true)
            } else {
                ([1, 4, 4], false)
            }
        }
        "add" => (if mt < 7 { [1, 2, 4] } else { [2, 2, 4] }, true),
        "ear_heads" => (
            if mt < 4 {
                [1, 6, 4]
            } else if mt < 11 {
                [1, 6, 2]
            } else {
                [1, 6, 1]
            },
            mt < 5,
        ),
        "text_heads" | "sound_questions" => ([2, 8, 4], true),
        "few_add" => ([2, 4, 8], true),
        "few_down" => ([4, 2, 8], true),
        "few_up" => ([2, 8, 4], true),
        _ => ([2, 4, 4], true),
    }
}

macro_rules! args {
    ($($x:expr),* $(,)?) => { &[$(Arg::from($x)),*] };
}

struct FeedForward {
    norm: Buffer,
    up: Buffer,
    up_bias: Buffer,
    down: Buffer,
    down_bias: Buffer,
}

struct EarLayer {
    first: FeedForward,
    norm: Buffer,
    heads: Buffer,
    head_norm: Buffer,
    out: Buffer,
    out_bias: Buffer,
    conv_norm: Buffer,
    conv_up: Buffer,
    conv_up_bias: Buffer,
    filter: Buffer,
    filter_bias: Buffer,
    after: Buffer,
    conv_out: Buffer,
    conv_out_bias: Buffer,
    second: FeedForward,
}

struct PenLayer {
    norm: Buffer,
    heads: Buffer,
    head_norm: Buffer,
    out: Buffer,
    sound_norm: Buffer,
    asks: Buffer,
    ask_norm: Buffer,
    sound_out: Buffer,
    up_norm: Buffer,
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
    out: [Buffer; 2],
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
            row: [Row { id: 0, text: -1, at: 0, from: 0, to: 0, trunk: 0 }; 16],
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
    pub shapes: RefCell<HashMap<&'static str, (Shape, bool)>>,
    _module: Module,
    ear: Vec<EarLayer>,
    ear_norm: Buffer,
    ear_turns: Buffer,
    filters: Filters,
    window: Buffer,
    circle: Buffer,
    mel: Buffer,
    range: Buffer,
    bridge: Buffer,
    sound_keys: Buffer,
    sound_key_norm: Buffer,
    sound_values: Buffer,
    pen: Vec<PenLayer>,
    pen_norm: Buffer,
    pen_turns: Buffer,
    table: Buffer,
    // What the kernels read and write
    pub wave: Buffer,
    pub counts: Buffer,
    ids: Buffer,
    rows: Buffer,
    /// Shared memory: rows to read, and the piece after each of them, step by step.
    pub asked: Pinned<Rows>,
    pub picked: Pinned<u32>,
    /// The likeliest piece of every encoder frame, or NOTHING.
    pub guessed: Pinned<u32>,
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
    text_up: Buffer,
}

/// A small layer, trained apart from the model, that guesses the whole text from the finished
/// encoder in one look. The guess is only a draft: the model checks every piece of it.
struct Guess {
    up: Buffer,
    up_bias: Buffer,
    down: Buffer,
    down_bias: Buffer,
    norm: Buffer,
    blank: Buffer,
}

/// The file with it, beside the model's own. Without it texts are drafted in parts.
pub const GUESS_FILE: &str = "guess.safetensors";
const GUESS_UP: usize = 1536;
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

/// Reads and uploads weights.
struct Loader<'a> {
    w: Weights,
    gpu: &'a Gpu,
}

impl Loader<'_> {
    fn get(&mut self, name: &str, rows: usize, cols: usize) -> Result<Matrix> {
        self.w.get(name, rows, cols)
    }

    fn tiles<'a>(&self, rows: impl IntoIterator<Item = &'a [u16]>) -> Result<Buffer> {
        self.gpu.upload(&tiled(rows))
    }

    fn matrix(&mut self, name: &str, rows: usize, cols: usize) -> Result<Buffer> {
        let m = self.get(name, rows, cols)?;
        self.tiles(m.iter())
    }

    fn floats(&mut self, name: &str, count: usize) -> Result<Buffer> {
        self.gpu.upload(&self.w.floats(name, count)?)
    }

    fn feed_forward(&mut self, norm: &str, name: &str) -> Result<FeedForward> {
        let part = |x: &str, y: &str| format!("{name}.{x}_proj.{y}");
        let gate = self.get(&part("gate", "weight"), EAR_UP, EAR)?;
        let up = self.get(&part("up", "weight"), EAR_UP, EAR)?;
        let gate_bias = self.get(&part("gate", "bias"), EAR_UP, 1)?;
        let up_bias = self.get(&part("up", "bias"), EAR_UP, 1)?;
        let bias = in_turns(&gate_bias.data, &up_bias.data, 1);
        Ok(FeedForward {
            norm: self.floats(norm, EAR)?,
            up: self.tiles(in_turns(&gate.data, &up.data, EAR))?,
            up_bias: self.gpu.upload(&bias.iter().map(|b| wide(b[0])).collect::<Vec<_>>())?,
            down: self.matrix(&part("down", "weight"), EAR, EAR_UP)?,
            down_bias: self.floats(&part("down", "bias"), EAR)?,
        })
    }

    fn ear_layer(&mut self, i: usize) -> Result<EarLayer> {
        let name = |x: &str| format!("encoder.layers.{i}.{x}");
        let q = self.get(&name("self_attn.linear_q.weight"), EAR, EAR)?;
        let k = self.get(&name("self_attn.linear_k.weight"), EAR, EAR)?;
        let v = self.get(&name("self_attn.linear_v.weight"), EAR, EAR)?;
        let q_norm = self.w.floats(&name("self_attn.q_norm.weight"), EAR_HEAD)?;
        let k_norm = self.w.floats(&name("self_attn.k_norm.weight"), EAR_HEAD)?;
        let heads = EAR / EAR_HEAD;
        // The first half goes on, the second decides how much of it
        let up = self.get(&name("conv.pointwise_conv1.weight"), 2 * EAR, EAR)?;
        let up_bias = self.get(&name("conv.pointwise_conv1.bias"), 2 * EAR, 1)?;
        let (value, gate) = up.data.split_at(EAR * EAR);
        let (value_bias, gate_bias) = up_bias.data.split_at(EAR);
        let conv_up = self.tiles(in_turns(gate, value, EAR))?;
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
        Ok(EarLayer {
            first: self.feed_forward(&name("norm_feed_forward1.weight"), &name("feed_forward1"))?,
            norm: self.floats(&name("norm_self_att.weight"), EAR)?,
            heads: self.tiles(q.iter().chain(k.iter()).chain(v.iter()))?,
            head_norm: self.gpu.upload(&[q_norm.repeat(heads), k_norm.repeat(heads)].concat())?,
            out: self.matrix(&name("self_attn.linear_out.weight"), EAR, EAR)?,
            out_bias: self.floats(&name("self_attn.linear_out.bias"), EAR)?,
            conv_norm: self.floats(&name("norm_conv.weight"), EAR)?,
            conv_up,
            conv_up_bias: self.gpu.upload(&bias)?,
            filter: self.floats(&name("conv.depthwise_conv.weight"), EAR * 9)?,
            filter_bias: self.floats(&name("conv.depthwise_conv.bias"), EAR)?,
            after: self.gpu.upload(&after)?,
            conv_out: self.matrix(&name("conv.pointwise_conv2.weight"), EAR, EAR)?,
            conv_out_bias: self.floats(&name("conv.pointwise_conv2.bias"), EAR)?,
            second: self
                .feed_forward(&name("norm_feed_forward2.weight"), &name("feed_forward2"))?,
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
        let out =
            [self.tiles(turned.chunks(CHANNELS * 16))?, self.floats(&name("out", "bias"), EAR)?];
        Ok(Filters { first, apart, mix, out })
    }

    fn pen_layer(&mut self, i: usize) -> Result<PenLayer> {
        let name = |x: &str| format!("transf_decoder._decoder.layers.{i}.{x}.weight");
        let heads = [
            self.get(&name("self_attention.q_proj"), PEN, PEN)?,
            self.get(&name("self_attention.k_proj"), PEN / 2, PEN)?,
            self.get(&name("self_attention.v_proj"), PEN / 2, PEN)?,
        ];
        let q_norm = self.w.floats(&name("self_attention.q_norm"), PEN_HEAD)?;
        let k_norm = self.w.floats(&name("self_attention.k_norm"), PEN_HEAD)?;
        let ask_norm = self.w.floats(&name("cross_attention.q_norm"), PEN_HEAD)?;
        let gate = self.get(&name("ffn.gate_proj"), PEN_UP, PEN)?;
        let up = self.get(&name("ffn.up_proj"), PEN_UP, PEN)?;
        let memory = TEXTS * ROOM / 16 * (PEN / 2 / 16) * TILE;
        Ok(PenLayer {
            norm: self.floats(&name("self_norm"), PEN)?,
            heads: self.tiles(heads.iter().flat_map(|m| m.iter()))?,
            head_norm: self.gpu.upload(&[q_norm, k_norm].concat())?,
            out: self.matrix(&name("self_attention.o_proj"), PEN, PEN)?,
            sound_norm: self.floats(&name("cross_norm"), PEN)?,
            asks: self.matrix(&name("cross_attention.q_proj"), PEN, PEN)?,
            ask_norm: self.gpu.upload(&ask_norm)?,
            sound_out: self.matrix(&name("cross_attention.o_proj"), PEN, PEN)?,
            up_norm: self.floats(&name("ffn_norm"), PEN)?,
            up: self.tiles(in_turns(&gate.data, &up.data, PEN))?,
            down: self.matrix(&name("ffn.down_proj"), PEN, PEN_UP)?,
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
            up: self.tiles(in_turns(gate, value, EAR))?,
            up_bias: self.gpu.upload(&bias)?,
            down: self.matrix("down", PEN, GUESS_UP)?,
            down_bias: self.floats("down_bias", PEN)?,
            norm: self.gpu.upload(&norm)?,
            blank: self.gpu.upload(&blank)?,
        })
    }

    /// One matrix for all decoder layers' keys (or values) of the sound.
    fn heard(&mut self, which: &str) -> Result<Buffer> {
        let mut all = vec![];
        for i in 0..PEN_LAYERS {
            let name = format!("transf_decoder._decoder.layers.{i}.cross_attention.{which}.weight");
            all.push(self.get(&name, PEN, PEN)?);
        }
        self.tiles(all.iter().flat_map(|m| m.iter()))
    }
}

impl Model {
    pub fn load(
        gpu: Gpu,
        module: Module,
        weights: Weights,
        guess: Option<Weights>,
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
        let mut l = Loader { w: weights, gpu: &gpu };
        let ear = (0..EAR_LAYERS).map(|i| l.ear_layer(i)).collect::<Result<_>>()?;
        let pen = (0..PEN_LAYERS).map(|i| l.pen_layer(i)).collect::<Result<_>>()?;
        let filters = l.filters()?;
        let (ear_norm, bridge) = (
            l.floats("encoder.final_norm.weight", EAR)?,
            l.matrix("transf_decoder._decoder.encoder_bridge.weight", PEN, EAR)?,
        );
        let mut key_norm = vec![];
        for i in 0..PEN_LAYERS {
            let name = format!("transf_decoder._decoder.layers.{i}.cross_attention.k_norm.weight");
            key_norm.extend(l.w.floats(&name, PEN_HEAD)?.repeat(PEN / PEN_HEAD));
        }
        let (sound_keys, sound_values) = (l.heard("k_proj")?, l.heard("v_proj")?);
        let pen_norm = l.floats("transf_decoder._decoder.final_norm.weight", PEN)?;
        let table =
            l.matrix("transf_decoder._decoder.embedding.token_embedding.weight", VOCABULARY, PEN)?;
        let guess = guess.map(|w| Loader { w, gpu: &gpu }.guess()).transpose();
        let guess = guess.map_err(|e| Error(format!("{GUESS_FILE}: {e}")))?;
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
            wave: g.alloc((sound * HOP + WINDOW) * 4)?,
            counts: g.alloc(size_of::<Counts>())?,
            ids: g.alloc(TEXTS * ROOM * 4)?,
            rows: g.alloc(TILES * size_of::<Rows>())?,
            asked: g.pinned(TILES)?,
            picked: g.pinned(TILES * 16 * STEPS)?,
            guessed: g.pinned(SOUND_TILES * 16)?,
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
            text_up: g.alloc(pen_bytes(PEN_UP))?,
            _module: module,
            gpu,
        })
    }

    fn norm(&self, x: &Buffer, weight: &Buffer, out: &Buffer, mt: usize, kt: usize) -> Result<()> {
        self.gpu.launch(self.k.row_norm, mt, 128, args![x, weight, out, kt, EPS])
    }

    fn shape(&self, name: &str, mt: usize) -> (Shape, bool) {
        self.shapes.borrow().get(name).copied().unwrap_or_else(|| fastest(name, mt))
    }

    /// What a product needs to norm the encoder's state: here at once, or later in its kernel.
    fn normed(&self, name: &str, weight: &Buffer, mt: usize) -> Result<[Arg; 2]> {
        if self.shape(name, mt).1 {
            return Ok([Arg::from(&self.x), Arg::from(weight)]);
        }
        self.norm(&self.x, weight, &self.y, mt, EAR / 16)?;
        Ok([Arg::from(&self.y), Arg::from(0u64)])
    }

    /// Starts one of the products that come in several shapes. It makes `mt` x `nt` tiles.
    fn product(&self, name: &str, mt: usize, nt: usize, args: &[Arg]) -> Result<()> {
        let (shape, _) = self.shape(name, mt);
        let of = self.shaped.iter().find(|s| s.name == name).expect("a name from SHAPED");
        let (_, kernel) = of.kinds.iter().find(|k| k.0 == shape).expect("a shape from SHAPED");
        let [down, across, warps] = shape;
        let down = if PEN_SHAPED.iter().any(|p| p.0 == name) { 1 } else { down };
        self.gpu.launch(*kernel, mt.div_ceil(down) * nt.div_ceil(across), 32 * warps, args)
    }

    /// x += scale * (a * b + bias)
    fn add(&self, a: &Buffer, [b, bias]: [&Buffer; 2], scale: f32, mt: usize) -> Result<()> {
        let nt = EAR / 16;
        self.product("add", mt, nt, args![a, b, bias, &self.x, scale, mt, nt, nt])
    }

    fn multiply(
        &self,
        a: &Buffer,
        b: &Buffer,
        bias: Option<&Buffer>,
        out: &Buffer,
        [mt, nt, kt]: [usize; 3],
    ) -> Result<()> {
        let args = args![a, b, bias.map_or(0, |b| b.at), out, mt, nt, kt];
        self.gpu.launch(self.k.multiply, mt.div_ceil(2) * nt.div_ceil(2), 128, args)
    }

    fn feed_forward(&self, f: &FeedForward, mt: usize) -> Result<()> {
        let (kt, nt, up) = (EAR / 16, 2 * EAR_UP / 16, EAR_UP / 16);
        let [x, norm] = self.normed("feed_up", &f.norm, mt)?;
        let args = args![x, &f.up, norm, &f.up_bias, &self.wide, mt, nt, kt, EPS];
        self.product("feed_up", mt, nt, args)?;
        let args = args![&self.wide, &f.down, &f.down_bias, &self.x, 0.5f32, mt, kt, up];
        self.product("feed_down", mt, kt, args)
    }

    /// Sound features and the first filters, for `mt` tiles of encoder frames.
    pub fn hear_start(&self, mt: usize) -> Result<()> {
        let (g, k, f, n) = (&self.gpu, &self.k, &self.filters, &self.counts);
        let args =
            args![&self.wave, &self.window, &self.circle, &self.mel, &self.range, &self.sound, n];
        g.launch(k.features, mt * BANDS / 2, 64, args)?;
        g.launch(k.feature_stats, 16, 256, args![&self.sound, &self.stats, n])?;
        let [a, b] = &self.side;
        let args = args![&self.sound, &self.stats, &f.first[0], &f.first[1], a, n];
        g.launch(k.conv_first, mt * 64 * 4, 32, args)?;
        let args = args![a, &f.apart[0][0], &f.apart[0][1], b, n, 4usize];
        g.launch(k.conv_apart, mt * 32 * 2 * 4, 32, args)?;
        let tiles = mt * 32 * 2;
        let args = args![b, &f.mix[0][0], &f.mix[0][1], a, tiles];
        g.launch(k.conv_mix, tiles / 4 * 8, 32, args)?;
        let args = args![a, &f.apart[1][0], &f.apart[1][1], b, n, 2usize];
        g.launch(k.conv_apart, mt * 16 * 4, 32, args)?;
        let args = args![b, &f.mix[1][0], &f.mix[1][1], a, mt * 16];
        g.launch(k.conv_flat, mt * 4 * 8, 32, args)?;
        self.multiply(a, &f.out[0], Some(&f.out[1]), &self.x, [mt, EAR / 16, CHANNELS])
    }

    pub fn hear_layer(&self, i: usize, mt: usize) -> Result<()> {
        let (g, k, l, n) = (&self.gpu, &self.k, &self.ear[i], &self.counts);
        let across = EAR / 16;
        self.feed_forward(&l.first, mt)?;
        let [x, norm] = self.normed("ear_heads", &l.norm, mt)?;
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
        self.product("ear_heads", mt, 3 * across, args)?;
        let args = args![&self.wide, &self.values, &self.z, mt, n];
        g.launch(k.encoder_attention, mt * 8, 128, args)?;
        self.add(&self.z, [&l.out, &l.out_bias], 1.0, mt)?;
        let nt = 2 * across;
        let [x, norm] = self.normed("conv_up", &l.conv_norm, mt)?;
        let args = args![x, &l.conv_up, norm, &l.conv_up_bias, &self.wide, mt, nt, across, EPS];
        self.product("conv_up", mt, nt, args)?;
        let args = args![&self.wide, &l.filter, &l.filter_bias, &l.after, &self.z, n, across];
        g.launch(k.conv_time, mt * across / 4, 32, args)?;
        self.add(&self.z, [&l.conv_out, &l.conv_out_bias], 1.0, mt)?;
        self.feed_forward(&l.second, mt)
    }

    /// Last norm, then the keys and values for the decoder's look at the sound.
    pub fn hear_end(&self, mt: usize) -> Result<()> {
        let (across, all) = (PEN / 16, PEN * PEN_LAYERS / 16);
        self.norm(&self.x, &self.ear_norm, &self.y, mt, EAR / 16)?;
        self.multiply(&self.y, &self.bridge, None, &self.z, [mt, across, EAR / 16])?;
        let (keys, norm) = (&self.sound_keys, &self.sound_key_norm);
        let args = args![&self.z, keys, norm, &self.keys_heard, mt, all, across, EPS];
        self.gpu.launch(self.k.sound_keys, mt * all / 8, 64, args)?;
        self.multiply(&self.sound_values, &self.z, None, &self.values_heard, [all, mt, across])?;
        self.guess.as_ref().map_or(Ok(()), |l| self.guess_text(l, mt))
    }

    /// From the encoder's last states in `y` and the decoder's view of them in `z`, which nothing
    /// else needs any more, to a piece for every frame.
    fn guess_text(&self, l: &Guess, mt: usize) -> Result<()> {
        let (across, up) = (PEN / 16, GUESS_UP / 16);
        let args = args![&self.y, &l.up, 0u64, &l.up_bias, &self.wide, mt, 2 * up, EAR / 16, 0f32];
        self.product("feed_up", mt, 2 * up, args)?;
        let args = args![&self.wide, &l.down, &l.down_bias, &self.z, 1f32, mt, across, up];
        self.product("feed_down", mt, across, args)?;
        let args = args![&self.z, &self.table, &l.norm, &self.best, &self.rows, mt, EPS];
        self.product("next_piece", mt, VOCABULARY / 16, args)?;
        let args = args![&self.z, &l.blank, &self.best, self.guessed.address(), across, EPS];
        self.gpu.launch(self.k.guess_pick, mt, 32, args)
    }

    /// Whether there is a layer that guesses texts.
    pub fn guesses(&self) -> bool {
        self.guess.is_some()
    }

    pub fn hear(&self, mt: usize) -> Result<()> {
        self.hear_start(mt)?;
        (0..EAR_LAYERS).try_for_each(|i| self.hear_layer(i, mt))?;
        self.hear_end(mt)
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
        g.launch(k.embed, mt, 128, args![&self.ids, &self.table, x, rows, shift, across])?;
        for (i, l) in self.pen.iter().enumerate() {
            let args = args![
                x,
                &l.heads,
                &l.norm,
                &l.head_norm,
                &self.pen_turns,
                &self.asks,
                &l.keys,
                &l.said,
                rows,
                shift,
                mt,
                EPS
            ];
            self.product("text_heads", mt, 128, args)?;
            let args = args![&self.asks, &l.keys, &l.said, &self.answers, rows, shift, mt];
            g.launch(k.text_attention, mt * 8, 128, args)?;
            self.product("few_add", mt, across, args![&self.answers, &l.out, x, mt, across])?;
            let args = args![x, &l.asks, &l.sound_norm, &l.ask_norm, &self.asks, mt, EPS];
            self.product("sound_questions", mt, across, args)?;
            let (keys, values) = (&self.keys_heard, &self.values_heard);
            let args = args![&self.asks, keys, values, &self.answers, rows, i, mt, heard];
            g.launch(k.sound_attention, mt * 8, 128, args)?;
            self.product("few_add", mt, across, args![&self.answers, &l.sound_out, x, mt, across])?;
            let args = args![x, &l.up, &l.up_norm, &self.text_up, mt, EPS];
            self.product("few_up", mt, 2 * PEN_UP / 16, args)?;
            let args = args![&self.text_up, &l.down, x, mt, PEN_UP / 16];
            self.product("few_down", mt, across, args)?;
        }
        Ok(())
    }

    /// The likeliest piece after each row goes to `picked`.
    pub fn next(&self, mt: usize, shift: usize, heard: usize) -> Result<()> {
        self.read(mt, shift, heard)?;
        let (g, k, rows) = (&self.gpu, &self.k, &self.rows);
        let args = args![&self.text, &self.table, &self.pen_norm, &self.best, rows, mt, EPS];
        self.product("next_piece", mt, VOCABULARY / 16, args)?;
        let picked = self.picked.address();
        g.launch(k.next_pick, mt, 16, args![&self.best, &self.ids, picked, rows, shift, mt])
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
        self.multiply(&self.asks, &self.table, None, &out, [mt, all, across])?;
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
