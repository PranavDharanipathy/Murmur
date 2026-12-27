//! Is this block of sound speech? The Silero speech detector, version 6.2 (MIT licence, in
//! data/LICENSE-SILERO). It is the file that faster-whisper has, so phrases begin and end where
//! they did in the Python programs.

static MODEL: &[u8] = include_bytes!("../data/silero_vad_v6.onnx");
/// The detector works on blocks of 32 ms.
pub const BLOCK: usize = 512;
/// Samples of the block before that are heard again.
const BEFORE: usize = 64;
/// Samples of silence before a sound that is judged as a whole.
const SILENCE: usize = 8000;
const SIZE: usize = BLOCK + BEFORE;
const PAD: usize = 128;
const WINDOW: usize = 256;
const BANDS: usize = 129;
const STATE: usize = 128;
const FRAMES: usize = 4;

/// One layer over time. Every output is a sum over `width` inputs in each of 3 frames.
struct Layer {
    weights: Vec<f32>,
    bias: Vec<f32>,
    width: usize,
    step: usize,
}

impl Layer {
    /// Frames in, frames out. Before the first and after the last there is silence.
    fn run(&self, x: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let one = |t: usize| {
            let out = |(row, bias): (&[f32], &f32)| {
                let mut sum = *bias;
                for (k, weights) in row.chunks(self.width).enumerate() {
                    if let Some(x) = (t * self.step + k).checked_sub(1).and_then(|i| x.get(i)) {
                        sum += dot(weights, x);
                    }
                }
                sum.max(0.0)
            };
            self.weights.chunks(3 * self.width).zip(&self.bias).map(out).collect()
        };
        (0..x.len().div_ceil(self.step)).map(one).collect()
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a, a_rest) = a.as_chunks::<8>();
    let (b, b_rest) = b.as_chunks::<8>();
    let mut sums = [0f32; 8];
    for (a, b) in a.iter().zip(b) {
        for i in 0..8 {
            sums[i] += a[i] * b[i];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    sums.iter().sum::<f32>() + rest
}

pub struct Detector {
    waves: Vec<f32>,
    layers: [Layer; 4],
    /// Of the memory: what it takes from the input, from its last output, and its bias.
    input: Vec<f32>,
    again: Vec<f32>,
    bias: Vec<f32>,
    last: Vec<f32>,
    last_bias: f32,
    before: [f32; BEFORE],
    h: Vec<f32>,
    c: Vec<f32>,
    /// Both after the whole blocks of `SILENCE`.
    silence: (Vec<f32>, Vec<f32>),
}

/// Numbers of the model, if there are as many as expected.
fn numbers(name: &str, count: usize) -> Result<Vec<f32>, String> {
    let raw = tensor(MODEL, name).filter(|raw| raw.len() == 4 * count);
    let raw = raw.ok_or_else(|| format!("the speech detector has no {name}"))?;
    Ok(raw.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

fn layer(i: usize, out: usize, width: usize, step: usize) -> Result<Layer, String> {
    let name = format!("encoder.conv_layers.{i}");
    let file = numbers(&format!("{name}.weight"), out * width * 3)?;
    // the file has the 3 frames of an input together, `run` wants the inputs of a frame together
    let mut weights = vec![0.0; file.len()];
    for (at, x) in file.into_iter().enumerate() {
        let (row, col, frame) = (at / (3 * width), at / 3 % width, at % 3);
        weights[(row * 3 + frame) * width + col] = x;
    }
    Ok(Layer { weights, bias: numbers(&format!("{name}.bias"), out)?, width, step })
}

impl Detector {
    pub fn open() -> Result<Detector, String> {
        let both = numbers("onnx::LSTM_211", 8 * STATE)?;
        let (first, second) = both.split_at(4 * STATE);
        let mut detector = Detector {
            waves: numbers("encoder.feature_extractor.forward_basis_buffer", 2 * BANDS * WINDOW)?,
            layers: [
                layer(0, 128, BANDS, 1)?,
                layer(1, 64, 128, 2)?,
                layer(2, 64, 64, 2)?,
                layer(3, STATE, 64, 1)?,
            ],
            input: numbers("onnx::LSTM_209", 4 * STATE * STATE)?,
            again: numbers("onnx::LSTM_210", 4 * STATE * STATE)?,
            bias: first.iter().zip(second).map(|(a, b)| a + b).collect(),
            last: numbers("decoder.conv1d.weight", STATE)?,
            last_bias: numbers("decoder.conv1d.bias", 1)?[0],
            before: [0.0; BEFORE],
            h: vec![0.0; STATE],
            c: vec![0.0; STATE],
            silence: Default::default(),
        };
        for _ in 0..SILENCE / BLOCK {
            detector.speech(&[0.0; BLOCK]);
        }
        detector.silence = (detector.h.clone(), detector.c.clone());
        detector.reset();
        Ok(detector)
    }

    pub fn reset(&mut self) {
        self.before.fill(0.0);
        self.h.fill(0.0);
        self.c.fill(0.0);
    }

    /// The highest value in a whole sound, or the first one that is at least `enough`. Half a
    /// second of silence comes first: without it, very short replies are not noticed.
    pub fn highest(&mut self, sound: &[f32], enough: f32) -> f32 {
        const WHOLE: usize = SILENCE / BLOCK * BLOCK;
        self.reset();
        (self.h, self.c) = self.silence.clone();
        let (mut best, mut block) = (0f32, [0f32; BLOCK]);
        let size = SILENCE + sound.len();
        for from in (WHOLE..size + 2 * BLOCK - size % BLOCK).step_by(BLOCK) {
            for (i, x) in block.iter_mut().enumerate() {
                let at = (from + i).checked_sub(SILENCE);
                *x = at.and_then(|at| sound.get(at)).copied().unwrap_or(0.0);
            }
            best = best.max(self.speech(&block));
            if best >= enough {
                break;
            }
        }
        self.reset();
        best
    }

    /// From 0 to 1, for a block of 32 ms. Broken samples count as silence.
    pub fn speech(&mut self, block: &[f32]) -> f32 {
        assert_eq!(block.len(), BLOCK);
        let mut x = [0f32; SIZE + PAD];
        x[..BEFORE].copy_from_slice(&self.before);
        for (to, &from) in x[BEFORE..].iter_mut().zip(block) {
            *to = if from.is_finite() { from.clamp(-1.0, 1.0) } else { 0.0 };
        }
        self.before.copy_from_slice(&x[BLOCK..SIZE]);
        // Both ends are mirrored in the original, but it leaves out the only frame with the start
        for i in 0..PAD {
            x[SIZE + i] = x[SIZE - 2 - i];
        }
        let frame = |t: usize| {
            let part = &x[t * PAD..][..WINDOW];
            let (even, odd) = self.waves.split_at(BANDS * WINDOW);
            let size = |(a, b): (&[f32], &[f32])| dot(a, part).hypot(dot(b, part));
            even.chunks(WINDOW).zip(odd.chunks(WINDOW)).map(size).collect::<Vec<f32>>()
        };
        let mut x: Vec<Vec<f32>> = (0..FRAMES).map(frame).collect();
        for layer in &self.layers {
            x = layer.run(&x);
        }
        let gate = |i: usize| {
            let input = dot(&self.input[i * STATE..][..STATE], &x[0]);
            input + dot(&self.again[i * STATE..][..STATE], &self.h) + self.bias[i]
        };
        let gates: Vec<f32> = (0..4 * STATE).map(gate).collect();
        let open = |x: f32| 1.0 / (1.0 + (-x).exp());
        for i in 0..STATE {
            // the file's order: in, out, forget, new
            let keep = open(gates[2 * STATE + i]) * self.c[i];
            self.c[i] = keep + open(gates[i]) * gates[3 * STATE + i].tanh();
            self.h[i] = open(gates[STATE + i]) * self.c[i].tanh();
        }
        let sum: f32 = self.h.iter().zip(&self.last).map(|(h, w)| h.max(0.0) * w).sum();
        open(sum + self.last_bias)
    }
}

/// The raw numbers of a tensor in an ONNX file, which is a protobuf: field 7 of the model is the
/// graph, and its fields 5 are tensors with a name (8) and data (9).
fn tensor<'a>(model: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let mut tensors = find(model, 7).flat_map(|graph| find(graph, 5));
    let named = tensors.find(|&t| find(t, 8).any(|n| n == name.as_bytes()))?;
    find(named, 9).next()
}

fn find(data: &[u8], wanted: u64) -> impl Iterator<Item = &[u8]> {
    fields(data).filter(move |f| f.0 == wanted).map(|f| f.1)
}

/// The fields that hold bytes, with their numbers.
fn fields(mut data: &[u8]) -> impl Iterator<Item = (u64, &[u8])> {
    std::iter::from_fn(move || {
        loop {
            let key = number(&mut data)?;
            let size = match key & 7 {
                0 => {
                    number(&mut data)?;
                    continue;
                }
                1 => 8,
                2 => number(&mut data)? as usize,
                5 => 4,
                _ => return None,
            };
            let (field, rest) = data.split_at_checked(size)?;
            data = rest;
            if key & 7 == 2 {
                return Some((key >> 3, field));
            }
        }
    })
}

fn number(data: &mut &[u8]) -> Option<u64> {
    let mut out = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = data.split_first()?;
        *data = rest;
        out |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(out);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_silence_as_silence() {
        let mut detector = Detector::open().unwrap();
        assert!((0..20).all(|_| detector.speech(&[0.0; BLOCK]) < 0.3));
        assert!((0..5).all(|_| detector.speech(&[f32::NAN; BLOCK]) < 0.3));
    }

    /// An invented voice, a buzz with two moving resonances, and a pause. The expected values are
    /// those of onnxruntime for the same sound.
    #[test]
    fn hears_what_the_original_hears() {
        let mut detector = Detector::open().unwrap();
        let sound = voice(40);
        let ours: Vec<f32> = sound.chunks(BLOCK).map(|b| detector.speech(b)).collect();
        for (i, (a, b)) in ours.iter().zip(ORIGINAL).enumerate() {
            assert!((a - b).abs() < 1e-3, "block {i}: {a}, not {b}");
        }
        assert_eq!(ours.len(), ORIGINAL.len());
        detector.reset();
        assert_eq!(detector.speech(&sound[..BLOCK]), ours[0]);
    }

    fn voice(blocks: usize) -> Vec<f32> {
        let near = |f: f64, at: f64, wide: f64| (-((f - at) / wide).powi(2)).exp();
        let sample = |i: usize| {
            let t = i as f64 / 16000.0;
            if (16..26).contains(&(i / BLOCK)) {
                return 0.0;
            }
            let pitch = std::f64::consts::TAU * (120.0 * t + 1.5 * (4.0 * t).sin());
            let (one, two) = (500.0 + 250.0 * (9.0 * t).sin(), 1500.0 + 500.0 * (7.0 * t).cos());
            let tone = |k: i32| {
                let f = 120.0 * f64::from(k);
                (near(f, one, 150.0) + 0.6 * near(f, two, 200.0)) * (pitch * f64::from(k)).sin()
            };
            ((1..30).map(tone).sum::<f64>() * 0.08) as f32
        };
        (0..blocks * BLOCK).map(sample).collect()
    }

    const ORIGINAL: [f32; 40] = [
        0.73899, 0.77415, 0.65752, 0.37232, 0.20551, 0.12577, 0.11019, 0.14772, 0.11099, 0.11169,
        0.17947, 0.43356, 0.58023, 0.70537, 0.88557, 0.79643, 0.00753, 0.00934, 0.00980, 0.00565,
        0.00674, 0.00624, 0.00730, 0.00735, 0.00798, 0.00869, 0.25730, 0.18827, 0.13234, 0.14253,
        0.11314, 0.11809, 0.30850, 0.54458, 0.75683, 0.81516, 0.77674, 0.62207, 0.42953, 0.22502,
    ];

    #[test]
    fn finds_the_highest_value() {
        let mut detector = Detector::open().unwrap();
        let sound = voice(40);
        let all = detector.highest(&sound, 2.0);
        assert!(all > 0.7 && all <= 1.0, "{all}");
        assert_eq!(detector.highest(&sound, 2.0), all, "nothing is left from the sound before");
        let soon = detector.highest(&sound, 0.25);
        assert!((0.25..=all).contains(&soon));
        assert!(detector.highest(&[], 2.0) < 0.1 && detector.highest(&[0.0; 9000], 2.0) < 0.1);
    }
}
