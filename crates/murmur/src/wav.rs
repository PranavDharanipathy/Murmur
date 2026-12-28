//! WAV files with plain numbers in them. Packed ones are left to Windows.

use crate::sound::{Source, mix};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

pub enum NotOurs {
    /// No WAV file, or one with packed sound: another reader may know it.
    Other,
    Broken(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// 8 bits, where 128 is silence.
    Small,
    Whole(usize),
    Real32,
    Real64,
}

pub struct Wav {
    file: BufReader<File>,
    kind: Kind,
    channels: usize,
    rate: u32,
    /// Bytes of one moment in all channels.
    frame: usize,
    /// Bytes of sound that are left. None: to the end of the file, as programs write it that do not
    /// know the length beforehand.
    left: Option<u64>,
    cut: bool,
}

impl Wav {
    pub fn open(path: &Path) -> Result<Wav, NotOurs> {
        let broken = |e: std::io::Error| NotOurs::Broken(e.to_string());
        let mut file = BufReader::with_capacity(1 << 18, File::open(path).map_err(broken)?);
        let mut head = [0; 12];
        if file.read_exact(&mut head).is_err()
            || !(head.starts_with(b"RIFF") || head.starts_with(b"RF64"))
            || &head[8..] != b"WAVE"
        {
            return Err(NotOurs::Other);
        }
        let mut format = None;
        loop {
            let mut head = [0; 8];
            if file.read_exact(&mut head).is_err() {
                return Err(NotOurs::Broken("this WAV file has no sound in it".into()));
            }
            let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
            match &head[..4] {
                b"fmt " => {
                    let mut all = vec![0; (size as usize).min(1 << 16)];
                    file.read_exact(&mut all).map_err(broken)?;
                    format = Some(read_format(&all)?);
                    let more = i64::from(size) - all.len() as i64 + i64::from(size % 2);
                    file.seek(SeekFrom::Current(more)).map_err(broken)?;
                }
                b"data" => {
                    let Some((kind, channels, rate, frame)) = format else {
                        return Err(NotOurs::Broken(
                            "this WAV file does not state its audio format".into(),
                        ));
                    };
                    let left = (size != u32::MAX && size != 0).then_some(u64::from(size));
                    return Ok(Wav { file, kind, channels, rate, frame, left, cut: false });
                }
                _ => {
                    let skip = i64::from(size) + i64::from(size % 2);
                    file.seek(SeekFrom::Current(skip)).map_err(broken)?;
                }
            }
        }
    }
}

fn read_format(all: &[u8]) -> Result<(Kind, usize, u32, usize), NotOurs> {
    if all.len() < 16 {
        return Err(NotOurs::Broken("this WAV file does not state its audio format".into()));
    }
    let short = |at: usize| u16::from_le_bytes([all[at], all[at + 1]]);
    let rate = u32::from_le_bytes([all[4], all[5], all[6], all[7]]);
    let (channels, frame, bits) = (usize::from(short(2)), usize::from(short(12)), short(14));
    let tag = match short(0) {
        0xfffe if all.len() >= 26 => short(24), // the longer form has the real one later
        tag => tag,
    };
    let kind = match (tag, bits) {
        (1, 8) => Kind::Small,
        (1, 16) => Kind::Whole(2),
        (1, 24) => Kind::Whole(3),
        (1, 32) => Kind::Whole(4),
        (3, 32) => Kind::Real32,
        (3, 64) => Kind::Real64,
        _ => return Err(NotOurs::Other),
    };
    let size = match kind {
        Kind::Small => 1,
        Kind::Whole(n) => n,
        Kind::Real32 => 4,
        Kind::Real64 => 8,
    };
    if channels == 0 || frame != channels * size || !(1000..=768_000).contains(&rate) {
        return Err(NotOurs::Broken("this WAV file has an invalid audio format".into()));
    }
    Ok((kind, channels, rate, frame))
}

impl Source for Wav {
    fn next(&mut self, to: &mut Vec<f32>) -> Result<Option<u32>, String> {
        let most = (1 << 17) / self.frame * self.frame;
        let most = most.max(self.frame) as u64;
        let want = self.left.map_or(most, |left| left.min(most));
        let mut bytes = Vec::with_capacity(want as usize);
        let read = (&mut self.file).take(want).read_to_end(&mut bytes);
        read.map_err(|e| e.to_string())?;
        if let Some(left) = &mut self.left {
            *left -= bytes.len() as u64;
            self.cut |= (bytes.len() as u64) < want;
        }
        let whole = bytes.len() / self.frame * self.frame;
        if whole == 0 {
            return Ok(None);
        }
        let (bytes, channels) = (&bytes[..whole], self.channels);
        match self.kind {
            Kind::Small => mix(bytes.iter().map(|&b| (f32::from(b) - 128.0) / 128.0), channels, to),
            Kind::Whole(2) => {
                let one = |b: &[u8; 2]| f32::from(i16::from_le_bytes(*b)) / 32768.0;
                mix(bytes.as_chunks().0.iter().map(one), channels, to);
            }
            Kind::Whole(n) => {
                let one = |b: &[u8]| {
                    let mut all = [0; 4];
                    all[4 - n..].copy_from_slice(b);
                    i32::from_le_bytes(all) as f32 / 2_147_483_648.0
                };
                mix(bytes.chunks(n).map(one), channels, to);
            }
            Kind::Real32 => {
                let one = |b: &[u8; 4]| f32::from_le_bytes(*b);
                mix(bytes.as_chunks().0.iter().map(one), channels, to);
            }
            Kind::Real64 => {
                let one = |b: &[u8; 8]| f64::from_le_bytes(*b) as f32;
                mix(bytes.as_chunks().0.iter().map(one), channels, to);
            }
        }
        Ok(Some(self.rate))
    }

    fn note(&self) -> Option<String> {
        self.cut.then(|| "the file is shorter than it says; its end may be missing".into())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::made::tests::folder;

    pub fn wav(tag: u16, channels: u16, rate: u32, bits: u16, sound: &[u8]) -> Vec<u8> {
        let frame = channels * bits / 8;
        let mut out = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        out.extend([tag, channels].map(u16::to_le_bytes).concat());
        out.extend([rate, rate * u32::from(frame)].map(u32::to_le_bytes).concat());
        out.extend([frame, bits].map(u16::to_le_bytes).concat());
        out.extend(b"LIST\x03\0\0\0abc\0data"); // a part of odd length, which is filled up
        out.extend((sound.len() as u32).to_le_bytes());
        out.extend(sound);
        out
    }

    fn read(bytes: &[u8]) -> Result<(Vec<f32>, bool), bool> {
        let folder = folder("wav");
        std::fs::write(folder.join("a"), bytes).unwrap();
        let mut wav = Wav::open(&folder.join("a")).map_err(|e| matches!(e, NotOurs::Broken(_)))?;
        let mut out = vec![];
        while wav.next(&mut out).unwrap().is_some() {}
        Ok((out, wav.note().is_some()))
    }

    #[test]
    fn all_plain_kinds_say_the_same() {
        let sound = [0.0f32, 0.5, -0.5, -1.0];
        let all =
            |f: &dyn Fn(f32) -> Vec<u8>| sound.iter().flat_map(|&x| f(x)).collect::<Vec<u8>>();
        let whole = |x: f32| (f64::from(x) * 2_147_483_648.0) as i32;
        for (tag, bits, bytes) in [
            (1, 8, all(&|x| vec![(x * 128.0 + 128.0) as u8])),
            (1, 16, all(&|x| whole(x).to_le_bytes()[2..].to_vec())),
            (1, 24, all(&|x| whole(x).to_le_bytes()[1..].to_vec())),
            (1, 32, all(&|x| whole(x).to_le_bytes().to_vec())),
            (3, 32, all(&|x| x.to_le_bytes().to_vec())),
            (3, 64, all(&|x| f64::from(x).to_le_bytes().to_vec())),
        ] {
            assert_eq!(read(&wav(tag, 1, 8000, bits, &bytes)), Ok((sound.to_vec(), false)));
            let two = read(&wav(tag, 2, 8000, bits, &bytes));
            assert_eq!(two, Ok((vec![0.25, -0.75], false)), "{bits}");
        }
    }

    #[test]
    fn lengths_that_are_wrong_or_unknown() {
        let whole = wav(1, 1, 8000, 16, &[0, 64, 0, 192]);
        let at = whole.len() - 8;
        for size in [0, u32::MAX] {
            let mut open = whole.clone();
            open[at..at + 4].copy_from_slice(&size.to_le_bytes());
            assert_eq!(read(&open), Ok((vec![0.5, -0.5], false)));
        }
        assert_eq!(read(&whole[..whole.len() - 1]), Ok((vec![0.5], true)));
        assert_eq!(read(&whole[..whole.len() - 4]), Ok((vec![], true)));
        // what comes after the sound does not belong to it
        assert_eq!(read(&[&whole[..], b"LIST\x02\0\0\0ab"].concat()), Ok((vec![0.5, -0.5], false)));
    }

    #[test]
    fn other_files_are_for_others_and_broken_ones_are_told() {
        assert_eq!(read(b"ID3 music"), Err(false));
        assert_eq!(read(&wav(17, 1, 8000, 4, &[0; 8])), Err(false)); // packed
        let whole = wav(1, 1, 8000, 16, &[0; 8]);
        assert_eq!(read(&whole[..30]), Err(true));
        assert_eq!(read(&whole[..45]), Err(true));
        assert_eq!(read(&wav(1, 0, 8000, 16, &[0; 8])), Err(true));
        assert_eq!(read(&wav(1, 1, 0, 16, &[0; 8])), Err(true));
    }
}
