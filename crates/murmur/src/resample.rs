//! Sound at any rate becomes sound at 16 kHz, piece by piece.

pub const RATE: u32 = 16_000;

/// Zero crossings of the filter on each side: more are sharper and slower.
const SIDE: usize = 24;
/// The part of the new band that stays as it is.
const KEEP: f64 = 0.94;
/// Filters for places between two samples. Rates that need more get the nearest one.
const MOST: usize = 1024;

pub struct Resampler {
    /// Steps of 1/`up` samples of the input: `down` for each sample of the output.
    up: u64,
    down: u64,
    /// One row of `taps` weights for each place between two samples.
    filters: Vec<f32>,
    rows: u64,
    taps: usize,
    /// The input that is still needed, and the number of its first sample.
    kept: Vec<f32>,
    first: i64,
    /// Samples given out so far, and put in.
    out: u64,
    put: u64,
}

fn divisor(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { divisor(b, a % b) }
}

impl Resampler {
    /// None: the sound has the right rate already.
    pub fn new(rate: u32) -> Option<Resampler> {
        if rate == RATE || rate == 0 {
            return None;
        }
        let by = divisor(u64::from(rate), u64::from(RATE));
        let (up, down) = (u64::from(RATE) / by, u64::from(rate) / by);
        // the lower of both bands, as a part of the input's
        let band = (f64::from(RATE) / f64::from(rate)).min(1.0) * KEEP;
        let half = (SIDE as f64 / band).ceil() as usize;
        let (taps, rows) = (2 * half, up.min(MOST as u64));
        let mut filters = Vec::with_capacity(taps * rows as usize);
        for row in 0..rows {
            let shift = row as f64 / rows as f64;
            let weight = |i: usize| {
                let x = i as f64 - (half as f64 - 1.0) - shift;
                let turn = std::f64::consts::PI * x * band;
                let sinc = if turn.abs() < 1e-9 { 1.0 } else { turn.sin() / turn };
                // Blackman's window
                let at = std::f64::consts::PI * x / half as f64;
                sinc * (0.42 + 0.5 * at.cos() + 0.08 * (2.0 * at).cos()).max(0.0)
            };
            let row: Vec<f64> = (0..taps).map(weight).collect();
            let sum: f64 = row.iter().sum();
            filters.extend(row.iter().map(|w| (w / sum) as f32)); // silence stays level
        }
        let first = -(half as i64);
        let kept = vec![0.0; half];
        Some(Resampler { up, down, filters, rows, taps, kept, first, out: 0, put: 0 })
    }

    pub fn put(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        self.put += sound.len() as u64;
        self.kept.extend_from_slice(sound);
        self.give(u64::MAX, out);
    }

    /// The end of the sound: as many samples as its length makes.
    pub fn end(&mut self, out: &mut Vec<f32>) {
        let all = (self.put * self.up).div_ceil(self.down);
        self.kept.resize(self.kept.len() + self.taps, 0.0);
        self.give(all, out);
    }

    fn give(&mut self, most: u64, out: &mut Vec<f32>) {
        let half = self.taps as i64 / 2;
        while self.out < most {
            let place = self.out * self.down;
            let (mut at, rest) = ((place / self.up) as i64, place % self.up);
            let mut row = if self.rows == self.up {
                rest
            } else {
                (rest * self.rows + self.up / 2) / self.up
            };
            if row == self.rows {
                (at, row) = (at + 1, 0);
            }
            let from = (at - half + 1 - self.first) as usize;
            let Some(sound) = self.kept.get(from..from + self.taps) else { break };
            let filter = &self.filters[row as usize * self.taps..][..self.taps];
            out.push(dot(sound, filter));
            self.out += 1;
        }
        // drop what no later sample needs, but not at every call
        let next = (self.out * self.down / self.up) as i64 - half + 1;
        let done = ((next - self.first).max(0) as usize).min(self.kept.len());
        if done > 1 << 16 {
            self.kept.drain(..done);
            self.first += done as i64;
        }
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; 8];
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    for (a, b) in a.iter().zip(b) {
        for i in 0..8 {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum::<f32>() + a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum::<f32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f64, seconds: f64) -> Vec<f32> {
        let count = (f64::from(rate) * seconds) as usize;
        let turn = std::f64::consts::TAU * hertz / f64::from(rate);
        (0..count).map(|i| (0.5 * (i as f64 * turn).sin()) as f32).collect()
    }

    fn change(rate: u32, sound: &[f32], part: usize) -> Vec<f32> {
        let (mut r, mut out) = (Resampler::new(rate).unwrap(), vec![]);
        sound.chunks(part).for_each(|p| r.put(p, &mut out));
        r.end(&mut out);
        out
    }

    #[test]
    fn tones_stay_what_and_where_they_are() {
        for rate in [8000, 11_025, 22_050, 32_000, 44_100, 48_000, 96_000, 44_099, 1000, 768_000] {
            let hertz = 440.0f64.min(f64::from(rate) * 0.3);
            let out = change(rate, &tone(rate, hertz, 1.5), 1000);
            let right = tone(RATE, hertz, 1.5);
            assert!(out.len().abs_diff(right.len()) <= 1, "{rate}: {}", out.len());
            let inner = 2000..out.len() - 2000;
            let off = out[inner.clone()].iter().zip(&right[inner]).map(|(a, b)| (a - b).abs());
            let off = off.fold(0f32, f32::max);
            assert!(off < 2e-3, "{rate}: {off}");
        }
    }

    #[test]
    fn what_16_khz_cannot_hold_goes_away() {
        for (rate, hertz) in [(44_100, 9000.0), (48_000, 12_000.0), (48_000, 20_000.0)] {
            let out = change(rate, &tone(rate, hertz, 1.0), 4096);
            let most = out[1000..15_000].iter().fold(0f32, |a, x| a.max(x.abs()));
            assert!(most < 1e-3, "{rate} {hertz}: {most}");
        }
    }

    #[test]
    fn the_pieces_do_not_matter() {
        let sound = tone(44_100, 700.0, 4.0);
        let whole = change(44_100, &sound, usize::MAX);
        for part in [1, 7, 441, 65_536] {
            assert_eq!(change(44_100, &sound, part), whole, "{part}");
        }
        assert_eq!(change(48_000, &[], 1), [0f32; 0]);
        assert_eq!(change(48_000, &[0.1], 1).len(), 1);
        assert!(Resampler::new(RATE).is_none());
    }
}
