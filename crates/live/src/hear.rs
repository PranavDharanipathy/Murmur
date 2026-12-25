//! Is there speech, or any sound at all?

pub use nano::voice::Detector;

/// Notices the first sign of any sound, long before it is known to be speech: a block that is
/// clearly louder than the room.
#[derive(Default)]
pub struct Room {
    /// Loudness of the room in decibels.
    quiet: Option<f32>,
}

/// Louder than the room by this counts as a sound.
const LOUDER: f32 = 8.0;
/// Nothing below this counts, however quiet the room is.
const NOTHING: f32 = -65.0;

impl Room {
    pub fn stirs(&mut self, block: &[f32]) -> bool {
        let power: f32 = block.iter().filter(|x| x.is_finite()).map(|x| x * x).sum();
        let loud = (10.0 * (power / block.len().max(1) as f32).log10()).max(-100.0);
        let quiet = self.quiet.unwrap_or(loud);
        // falls at once, rises by about 1.5 dB a second
        self.quiet = Some(loud.min(quiet + 0.05));
        loud > (quiet + LOUDER).max(NOTHING)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::path::BLOCK;

    pub(crate) fn voice(blocks: usize) -> Vec<f32> {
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

    #[test]
    fn a_sound_stirs_the_room_and_steady_noise_does_not() {
        let mut room = Room::default();
        let noise = |loud: f32, i: usize| -> Vec<f32> {
            let one = |k: usize| loud * (((i * BLOCK + k) * 7919 % 1009) as f32 / 504.5 - 1.0);
            (0..BLOCK).map(one).collect()
        };
        assert!((0..100).all(|i| !room.stirs(&noise(0.01, i))));
        assert!(room.stirs(&noise(0.1, 100)));
        assert!((0..100).all(|i| !room.stirs(&noise(0.01, i))));
        // The room gets louder: after some seconds that is normal
        let louder = (0..600).filter(|&i| room.stirs(&noise(0.1, i))).count();
        assert!((100..400).contains(&louder), "{louder}");
        assert!(!Room::default().stirs(&[0.0; BLOCK]));
    }
}
