//! Sound files, read piece by piece as one channel at 16 kHz, so that their length does not matter.

use crate::end::{Code, Result, Stop};
use crate::folders::shown_file;
use crate::media::Media;
use crate::resample::Resampler;
use crate::wav::{NotOurs, Wav};
use std::path::{Path, PathBuf};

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
    let next = "try to play the file in a media player, or convert it to WAV, for example with \
        `ffmpeg -i FILE -ar 16000 -ac 1 new.wav`";
    Stop::new(Code::Sound, what, next)
}

/// Whether most of Windows cannot open this path. WAV files can still be read.
fn is_long(path: &Path) -> bool {
    const MOST: usize = 260;
    let whole = std::path::absolute(path).unwrap_or_default();
    cfg!(windows) && whole.to_string_lossy().encode_utf16().count() >= MOST
}

/// Whether a file's name fits a pattern: `*` stands for any letters, `?` for one.
fn fits(name: &[char], pattern: &[char]) -> bool {
    // the last star, and where the name went on after it
    let (mut n, mut p, mut star) = (0, 0, None);
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => (n, p) = (n + 1, p + 1),
            _ => {
                let Some((at, from)) = star else { return false };
                star = Some((at, from + 1));
                (n, p) = (from + 1, at + 1);
            }
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// Whether a name stands for several files. No file of Windows can have such a name.
fn is_pattern(path: &Path) -> bool {
    let odd = |name: &std::ffi::OsStr| name.to_string_lossy().contains(['*', '?']);
    cfg!(windows) && path.file_name().is_some_and(odd)
}

/// Puts in the files for names such as `*.wav`, which the consoles of Windows leave to the
/// programs. One that fits nothing stays as it is, and is told
/// later like any other file that is missing.
pub fn all_named(names: &[PathBuf]) -> Vec<PathBuf> {
    let small =
        |t: &std::ffi::OsStr| -> Vec<char> { t.to_string_lossy().to_lowercase().chars().collect() };
    let mut all = vec![];
    for path in names {
        let name = path.file_name().map(small).unwrap_or_default();
        if !is_pattern(path) {
            all.push(path.clone());
            continue;
        }
        let pattern = if name == ['*', '.', '*'] { vec!['*'] } else { name };
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty());
        let entries = std::fs::read_dir(folder.unwrap_or(Path::new(".")));
        let mut found: Vec<PathBuf> = entries
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| fits(&small(&e.file_name()), &pattern) && e.path().is_file())
            .map(|e| folder.map_or(e.file_name().into(), |f| f.join(e.file_name())))
            .collect();
        if found.is_empty() {
            found.push(path.clone());
        }
        found.sort_by_key(|p| p.file_name().map(small));
        all.extend(found);
    }
    all
}

impl Sound {
    pub fn open(path: &Path) -> Result<Sound> {
        let name = shown_file(path);
        let look = |what: String| Stop::new(Code::Sound, what, "check the name of the file");
        let about = std::fs::metadata(path).map_err(|e| match e.kind() {
            _ if is_pattern(path) => Stop::new(
                Code::Sound,
                format!("no file matches {name}"),
                "check the folder and the ending, such as \"D:\\Talks\\*.mp3\"",
            ),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidFilename => Stop::new(
                Code::Sound,
                format!("there is no file {name}"),
                "use the full path, in quotation marks if it contains spaces",
            ),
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
                Err(_) if is_long(path) => {
                    let what = format!("{name}: the path is too long for Windows' media reader");
                    return Err(Stop::new(
                        Code::Sound,
                        what,
                        "move the file to a folder with a shorter path",
                    ));
                }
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

    #[cfg(windows)]
    #[test]
    fn stars_stand_for_files() {
        let folder = folder("stars");
        for name in ["b.wav", "A1.WAV", "a2.wav", "c.mp3", "d"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        std::fs::create_dir(folder.join("e.wav")).unwrap();
        let of = |names: &[&str]| -> Vec<String> {
            let paths: Vec<PathBuf> = names.iter().map(|n| folder.join(n)).collect();
            let name = |p: &PathBuf| p.strip_prefix(&*folder).unwrap().to_str().unwrap().into();
            all_named(&paths).iter().map(name).collect()
        };
        assert_eq!(of(&["*.wav"]), ["A1.WAV", "a2.wav", "b.wav"]);
        assert_eq!(of(&["c.mp3", "a?.w*"]), ["c.mp3", "A1.WAV", "a2.wav"]);
        assert_eq!(of(&["*.*"]).len(), 5);
        assert_eq!(of(&["*a*v"]).len(), 3);
        assert_eq!(of(&["none"]), ["none"]); // told later, with the others
        for none in ["*.flac", "no/*.wav"] {
            assert_eq!(of(&[none, "d"]), [none, "d"]);
            let stop = Sound::open(&folder.join(none)).err().unwrap();
            assert!(stop.code == Code::Sound && stop.what.contains("no file matches"), "{stop}");
        }
        assert_eq!(of(&["?"]), ["d"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_that_is_too_long_for_windows() {
        let folder = folder("long");
        let long = folder.join("a".repeat(120)).join("b".repeat(120));
        std::fs::create_dir_all(&long).unwrap();
        std::fs::write(long.join("a.wav"), wav(1, 1, 16_000, 16, &[0; 100])).unwrap();
        std::fs::write(long.join("a.mp3"), "x".repeat(100)).unwrap();
        assert_eq!(Sound::open(&long.join("a.wav")).unwrap().all().unwrap().len(), 50);
        let stop = Sound::open(&long.join("a.mp3")).err().unwrap();
        assert!(stop.code == Code::Sound && stop.next.contains("shorter"), "{stop}");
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
