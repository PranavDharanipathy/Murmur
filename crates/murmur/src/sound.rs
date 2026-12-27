//! Sound files, read piece by piece as one channel at 16 kHz, so that their length does not matter.

use crate::end::{Code, Result, Stop};
use crate::folders::shown;
use crate::media::Media;
use crate::resample::Resampler;
use crate::wav::{NotOurs, Wav};
use std::path::Path;

/// Something that gives sound at its own rate.
pub trait Source {
    /// Adds the next piece, as one channel. Returns its rate, or None at the end.
    fn next(&mut self, to: &mut Vec<f32>) -> std::result::Result<Option<u32>, String>;

    /// Something the person should know at the end, such as that the file is cut off.
    fn note(&self) -> Option<String> {
        None
    }
}

pub struct Sound {
    source: Box<dyn Source>,
    name: String,
    rate: u32,
    resampler: Option<Resampler>,
    piece: Vec<f32>,
    ended: bool,
}

fn unreadable(what: String) -> Stop {
    let next = "try the file in a media player, or make a WAV file of it, such as with \
        `ffmpeg -i FILE -ar 16000 -ac 1 new.wav`";
    Stop::new(Code::Sound, what, next)
}

impl Sound {
    pub fn open(path: &Path) -> Result<Sound> {
        let name = shown(path);
        let look = |what: String| Stop::new(Code::Sound, what, "check the name of the file");
        let about = std::fs::metadata(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => look(format!("there is no file {name}")),
            _ => look(format!("{name}: {e}")),
        })?;
        if about.is_dir() {
            return Err(look(format!("{name} is a folder")));
        }
        if about.len() == 0 {
            return Err(look(format!("{name} is empty")));
        }
        let source: Box<dyn Source> = match Wav::open(path) {
            Ok(wav) => Box::new(wav),
            Err(NotOurs::Broken(e)) => return Err(unreadable(format!("{name}: {e}"))),
            Err(NotOurs::Other) => match Media::open(path) {
                Ok(media) => Box::new(media),
                Err(e) => return Err(unreadable(format!("{name}: {e}"))),
            },
        };
        Ok(Sound { source, name, rate: 0, resampler: None, piece: vec![], ended: false })
    }

    /// Adds the next piece. False: that was the end.
    pub fn next(&mut self, to: &mut Vec<f32>) -> Result<bool> {
        if self.ended {
            return Ok(false);
        }
        self.piece.clear();
        let rate = self.source.next(&mut self.piece);
        let rate = rate.map_err(|e| unreadable(format!("{}: {e}", self.name)))?;
        if rate != Some(self.rate) {
            if let Some(mut old) = self.resampler.take() {
                old.end(to);
            }
            let Some(rate) = rate else {
                self.ended = true;
                return Ok(false);
            };
            (self.rate, self.resampler) = (rate, Resampler::new(rate));
        }
        for x in &mut self.piece {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
        match &mut self.resampler {
            Some(r) => r.put(&self.piece, to),
            None => to.extend_from_slice(&self.piece),
        }
        Ok(true)
    }

    pub fn note(&self) -> Option<String> {
        self.source.note().map(|n| format!("{}: {n}", self.name))
    }

    /// All of it.
    pub fn all(mut self) -> Result<Vec<f32>> {
        let mut out = vec![];
        while self.next(&mut out)? {}
        Ok(out)
    }
}

/// The mean of the channels.
pub fn mix(sound: impl Iterator<Item = f32>, channels: usize, to: &mut Vec<f32>) {
    if channels == 1 {
        to.extend(sound);
        return;
    }
    let (mut sum, mut count) = (0.0, 0);
    for x in sound {
        sum += x;
        count += 1;
        if count == channels {
            to.push(sum / channels as f32);
            (sum, count) = (0.0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::tests::folder;
    use crate::wav::tests::wav;

    fn read(name: &str, bytes: &[u8]) -> Result<Vec<f32>> {
        let folder = folder("sound");
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        Sound::open(&path)?.all()
    }

    #[test]
    fn stereo_at_another_rate_becomes_one_channel_at_16_khz() {
        let tone =
            |i: usize| (0.4 * (i as f64 * std::f64::consts::TAU * 300.0 / 48_000.0).sin()) as f32;
        let both: Vec<f32> = (0..48_000).flat_map(|i| [tone(i) + 0.2, tone(i) - 0.2]).collect();
        let bytes: Vec<u8> = both.iter().flat_map(|x| x.to_le_bytes()).collect();
        let sound = read("a.wav", &wav(3, 2, 48_000, 32, &bytes)).unwrap();
        assert_eq!(sound.len(), 16_000);
        for (i, x) in sound.iter().enumerate().take(15_500).skip(500) {
            assert!((x - tone(3 * i)).abs() < 1e-3, "{i}");
        }
    }

    #[test]
    fn sound_at_16_khz_stays_as_it_is() {
        let bytes: Vec<u8> = (0..1000i16).flat_map(|i| (i * 31).to_le_bytes()).collect();
        let sound = read("a.wav", &wav(1, 1, 16_000, 16, &bytes)).unwrap();
        assert!(sound.iter().enumerate().all(|(i, &x)| x == i as f32 * 31.0 / 32768.0));
    }

    #[test]
    fn what_is_no_sound_is_told() {
        for (name, bytes) in
            [("a.wav", &b""[..]), ("a.wav", b"Hello, I am a text.\n"), ("a", b"RIFF")]
        {
            assert_eq!(read(name, bytes).unwrap_err().code, Code::Sound, "{bytes:?}");
        }
        assert_eq!(Sound::open(Path::new("none.wav")).err().unwrap().code, Code::Sound);
        assert_eq!(Sound::open(&std::env::temp_dir()).err().unwrap().code, Code::Sound);
    }
}
