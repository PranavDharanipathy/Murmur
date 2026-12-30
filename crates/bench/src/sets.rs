//! Recorded speech, and the names an engine may expect in it.
//!
//! A set is a folder outside the repository with `audio.bin` (all recordings one after another,
//! little-endian f32, 16 kHz) and `set.json`.

use crate::engines::Config;
use crate::util::Fallible;
use nano::voice::{BLOCK, Detector};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use words::names::NameLists;
use words::normalizer::normalize;

pub const RATE: f64 = 16000.0;

#[derive(Debug)]
pub struct Recording {
    pub id: String,
    pub text: String,
    /// The speaker if known, otherwise the recording itself.
    pub speaker: String,
    /// Samples of the whole recording, and of every phrase, as places in the set's audio.
    pub samples: Range<usize>,
    pub phrases: Vec<Range<usize>>,
}

#[derive(Debug)]
pub struct Set {
    pub name: String,
    pub recordings: Vec<Recording>,
    audio: Vec<f32>,
}

impl Set {
    pub fn open(folder: &Path) -> Fallible<Set> {
        let mut set = Set::without_audio(folder)?;
        let path = folder.join("audio.bin");
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        set.audio = bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
        let needed = set.recordings.iter().map(|r| r.samples.end).max().unwrap_or(0);
        if set.audio.len() < needed {
            return Err(format!("{}: too short for set.json", path.display()));
        }
        Ok(set)
    }

    /// Enough for scoring.
    pub fn without_audio(folder: &Path) -> Fallible<Set> {
        let path = folder.join("set.json");
        let error = |e: String| format!("{}: {e}", path.display());
        let bytes = std::fs::read(&path).map_err(|e| error(e.to_string()))?;
        let json: Value = serde_json::from_slice(&bytes).map_err(|e| error(e.to_string()))?;
        Set::from_json(&json).ok_or_else(|| error("not in the shared format".into()))
    }

    fn from_json(json: &Value) -> Option<Set> {
        let number = |x: &Value| x.as_u64().map(|x| x as usize);
        let recording = |r: &Value| {
            let (start, length) = (number(&r["start"])?, number(&r["samples"])?);
            let phrase = |p: &Value| {
                let (first, last) = (number(&p[0])?, number(&p[1])?);
                (first < last && last <= length).then_some(start + first..start + last)
            };
            let id = r["id"].as_str()?.to_string();
            Some(Recording {
                text: r["text"].as_str()?.to_string(),
                speaker: r["speaker"].as_str().unwrap_or(&id).to_string(),
                id,
                samples: start..start + length,
                phrases: r["phrases"].as_array()?.iter().map(phrase).collect::<Option<_>>()?,
            })
        };
        let recordings = json["recordings"].as_array()?.iter().map(recording);
        let name = json["set"].as_str()?.to_string();
        Some(Set { name, recordings: recordings.collect::<Option<_>>()?, audio: vec![] })
    }

    pub fn sound(&self, phrase: &Range<usize>) -> &[f32] {
        &self.audio[phrase.clone()]
    }

    /// Every phrase as recording and place in it.
    pub fn phrases(&self) -> Vec<(usize, usize)> {
        let of = |(i, r): (usize, &Recording)| (0..r.phrases.len()).map(move |k| (i, k));
        self.recordings.iter().enumerate().flat_map(of).collect()
    }

    pub fn refs(&self) -> Vec<String> {
        self.recordings.iter().map(|r| normalize(&r.text)).collect()
    }
}

/// Builds a benchmark set (`audio.bin` and `set.json`) from 16 kHz mono WAV and transcript pairs.
/// Refuses to write inside a git repository so transcripts are not committed by accident.
pub fn build_set(folder: &Path, items: &[(PathBuf, PathBuf)]) -> Fallible<Set> {
    if items.is_empty() {
        return Err("name at least one FILE.wav=TEXT.txt pair".into());
    }
    let folder = ensure_outside_repo(folder)?;
    let mut detector = Detector::open()?;
    let mut audio: Vec<f32> = Vec::new();
    let mut json_recordings = Vec::with_capacity(items.len());
    for (wav_path, text_path) in items {
        let samples = read_wav_16k_mono(wav_path)?;
        let text = std::fs::read_to_string(text_path)
            .map_err(|e| format!("{}: {e}", text_path.display()))?;
        let id = wav_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{}: invalid recording file name", wav_path.display()))?
            .to_string();
        let start = audio.len();
        let phrases = detect_phrases(&mut detector, &samples);
        audio.extend_from_slice(&samples);
        json_recordings.push(json!({
            "id": id,
            "start": start,
            "samples": samples.len(),
            "text": text.trim(),
            "phrases": phrases.into_iter().map(|r| [r.start, r.end]).collect::<Vec<_>>(),
        }));
    }
    let name = folder.file_name().and_then(|s| s.to_str()).unwrap_or("set").to_string();
    let json = json!({ "set": name, "recordings": json_recordings });
    let error = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(&folder).map_err(|e| error(&folder, e))?;
    let audio_path = folder.join("audio.bin");
    let mut bytes = Vec::with_capacity(audio.len() * 4);
    for sample in &audio {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    std::fs::write(&audio_path, &bytes).map_err(|e| error(&audio_path, e))?;
    let set_path = folder.join("set.json");
    let body = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
    std::fs::write(&set_path, body).map_err(|e| error(&set_path, e))?;
    Set::from_json(&json).ok_or_else(|| "could not verify written set.json".into())
}

fn ensure_outside_repo(folder: &Path) -> Fallible<PathBuf> {
    let error = |e: std::io::Error| format!("{}: {e}", folder.display());
    let abs = std::path::absolute(folder).map_err(error)?;
    let mut existing = abs.as_path();
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| format!("{}: no existing parent folder", folder.display()))?;
    }
    let real = existing.canonicalize().map_err(error)?;
    if real.ancestors().any(|f| f.join(".git").exists()) {
        return Err(
            "benchmark sets hold transcripts, so they must be outside the repository".into()
        );
    }
    Ok(abs)
}

fn read_wav_16k_mono(path: &Path) -> Fallible<Vec<f32>> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let err = |msg: &str| Err(format!("{}: {msg}", path.display()));
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return err("not a RIFF/WAVE file");
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let Some(body_end) = body_start.checked_add(size) else {
            return err("truncated WAV chunk");
        };
        if body_end > bytes.len() {
            return err("truncated WAV chunk");
        }
        let chunk = &bytes[body_start..body_end];
        if id == b"fmt " {
            if chunk.len() < 16 {
                return err("invalid WAV fmt chunk");
            }
            let format = u16::from_le_bytes(chunk[0..2].try_into().unwrap());
            let channels = u16::from_le_bytes(chunk[2..4].try_into().unwrap());
            let sample_rate = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
            let bits = u16::from_le_bytes(chunk[14..16].try_into().unwrap());
            fmt = Some((format, channels, sample_rate, bits));
        } else if id == b"data" {
            data = Some(chunk);
        }
        pos = body_end.saturating_add(size & 1);
    }
    let Some((format, channels, sample_rate, bits)) = fmt else {
        return err("missing WAV fmt chunk");
    };
    let Some(data) = data else {
        return err("missing WAV data chunk");
    };
    if channels != 1 || sample_rate != RATE as u32 {
        return err(&format!(
            "expected 16 kHz mono WAV, got {sample_rate} Hz and {channels} channel(s)"
        ));
    }
    match (format, bits) {
        (1, 16) if data.len().is_multiple_of(2) => Ok(data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
            .collect()),
        (3, 32) if data.len().is_multiple_of(4) => {
            Ok(data.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect())
        }
        _ => err(&format!("unsupported WAV format {format} with {bits}-bit samples")),
    }
}

fn detect_phrases(detector: &mut Detector, samples: &[f32]) -> Vec<Range<usize>> {
    detector.reset();
    let mut phrases = Vec::new();
    let mut open: Option<usize> = None;
    let mut block = [0f32; BLOCK];
    for from in (0..samples.len()).step_by(BLOCK) {
        let len = (samples.len() - from).min(BLOCK);
        block[..len].copy_from_slice(&samples[from..from + len]);
        block[len..].fill(0.0);
        let prob = detector.speech(&block);
        match open {
            None if prob >= 0.5 => open = Some(from),
            Some(start) if prob < 0.35 => {
                if start < from {
                    phrases.push(start..from);
                }
                open = None;
            }
            _ => {}
        }
    }
    if let Some(start) = open
        && start < samples.len()
    {
        phrases.push(start..samples.len());
    }
    phrases
}

/// The names that an engine gets.
#[derive(Clone, Debug, Default)]
pub struct Given {
    pub names: Vec<String>,
    pub said: Vec<(String, Vec<String>)>,
}

/// Name lists, and the words that Whisper's tokenizer keeps in one piece.
pub struct Lists {
    pub names: NameLists,
    whole: HashSet<String>,
}

impl Lists {
    /// `folder` has names.json and rare_words.json, `tokenizer` is Whisper's tokenizer.json.
    pub fn open(folder: &Path, tokenizer: &Path) -> Fallible<Lists> {
        Ok(Lists { names: NameLists::open(folder)?, whole: whole_words(tokenizer)? })
    }

    pub fn is_whole(&self, word: &str) -> bool {
        self.whole.contains(&as_piece(word))
    }

    /// What a configuration's options ask for: `names=1` the names of the set and the decoys,
    /// `said=1` pronunciations too, `extra=N` more names that nobody says.
    pub fn given(&self, set: &Set, config: &Config) -> Fallible<Given> {
        let mut out = Given::default();
        if !config.has("names") {
            return Ok(out);
        }
        out.names = self.names.expected(&set.name)?;
        if config.has("said") {
            out.said = self.names.pronunciations(&set.name)?;
        }
        let more = config.number("extra")?.unwrap_or(0.0) as usize;
        let refs = set.refs();
        let mut used: HashSet<String> =
            refs.iter().flat_map(|r| r.split_whitespace()).map(String::from).collect();
        used.extend(out.names.iter().map(|n| normalize(n)));
        let extra = include_str!("../data/extra_names.txt").split_whitespace();
        let extra = extra.filter(|n| !used.contains(&normalize(n))).take(more).map(String::from);
        let before = out.names.len();
        out.names.extend(extra);
        if out.names.len() < before + more {
            return Err(format!("only {} extra names", out.names.len() - before));
        }
        Ok(out)
    }
}

/// A word with a space in front, as Whisper's vocabulary writes it: bytes that are no visible
/// characters are moved to 256 and up, in order.
pub(crate) fn as_piece(word: &str) -> String {
    let visible = |b: u8| matches!(b, 33..=126 | 161..=172 | 174..=255);
    let char_of = |b: u8| {
        let hidden = (0..b).filter(|&x| !visible(x)).count() as u32;
        if visible(b) { char::from(b) } else { char::from_u32(256 + hidden).unwrap() }
    };
    std::iter::once(b' ').chain(word.bytes()).map(char_of).collect()
}

/// A word that is in the vocabulary is never split.
pub(crate) fn whole_words(tokenizer: &Path) -> Fallible<HashSet<String>> {
    let error = |e: String| format!("{}: {e}", tokenizer.display());
    let text = std::fs::read(tokenizer).map_err(|e| error(e.to_string()))?;
    let json: Value = serde_json::from_slice(&text).map_err(|e| error(e.to_string()))?;
    let vocabulary = json["model"]["vocab"].as_object().ok_or_else(|| error("no vocab".into()))?;
    Ok(vocabulary.keys().filter(|k| k.starts_with('Ġ')).cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_the_shared_format() {
        let recording = |id: &str, start: usize| {
            json!({"id": id, "start": start, "samples": 32000, "text": "Good day.",
                   "phrases": [[0, 8000], [16000, 32000]], "speaker": "s"})
        };
        let json = json!({"set": "x", "recordings": [recording("a", 0), recording("b", 32000)]});
        let set = Set::from_json(&json).unwrap();
        assert_eq!(set.phrases(), [(0, 0), (0, 1), (1, 0), (1, 1)]);
        assert_eq!(set.recordings[1].phrases[1], 48000..64000);
        assert_eq!(set.refs()[0], "good day");
        let outside =
            json!({"id": "a", "start": 0, "samples": 9, "text": "", "phrases": [[0, 10]]});
        assert!(Set::from_json(&json!({"set": "x", "recordings": [outside]})).is_none());
    }

    #[test]
    fn pieces_as_whisper_writes_them() {
        assert_eq!(as_piece("fire"), "Ġfire");
        assert_eq!(as_piece("né"), "ĠnÃ©");
        assert_eq!(as_piece("\u{ad}"), "ĠÂŃ");
    }

    fn write_wav(path: &Path, sample_rate: u32, channels: u16, samples: &[f32], float: bool) {
        let (format, bits, data): (u16, u16, Vec<u8>) = if float {
            (3, 32, samples.iter().flat_map(|s| s.to_le_bytes()).collect())
        } else {
            let pcm = samples.iter().flat_map(|s| {
                let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                v.to_le_bytes()
            });
            (1, 16, pcm.collect())
        };
        let block_align = channels * (bits / 8);
        let byte_rate = sample_rate * u32::from(block_align);
        let mut out = Vec::with_capacity(44 + data.len());
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&format.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        std::fs::write(path, out).unwrap();
    }

    fn synthetic_voice(blocks: usize) -> Vec<f32> {
        let near = |f: f64, at: f64, wide: f64| (-((f - at) / wide).powi(2)).exp();
        (0..blocks * BLOCK)
            .map(|i| {
                let t = i as f64 / RATE;
                if (16..26).contains(&(i / BLOCK)) {
                    return 0.0;
                }
                let pitch = std::f64::consts::TAU * (120.0 * t + 1.5 * (4.0 * t).sin());
                let (one, two) =
                    (500.0 + 250.0 * (9.0 * t).sin(), 1500.0 + 500.0 * (7.0 * t).cos());
                let tone = |k: i32| {
                    let f = 120.0 * f64::from(k);
                    (near(f, one, 150.0) + 0.6 * near(f, two, 200.0)) * (pitch * f64::from(k)).sin()
                };
                ((1..30).map(tone).sum::<f64>() * 0.08) as f32
            })
            .collect()
    }

    #[test]
    fn builds_a_set_that_open_accepts_and_refuses_repositories() {
        let base = std::env::temp_dir().join(format!("bench-build-set-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let wav = base.join("clip.wav");
        let txt = base.join("clip.txt");
        let out = base.join("demo-set");
        let sound = synthetic_voice(40);
        write_wav(&wav, 16000, 1, &sound, false);
        std::fs::write(&txt, "Hello world.\n").unwrap();

        let built = build_set(&out, &[(wav.clone(), txt.clone())]).unwrap();
        assert_eq!(built.name, "demo-set");
        assert_eq!(built.recordings.len(), 1);
        assert!(!built.recordings[0].phrases.is_empty());

        let reopened = Set::open(&out).unwrap();
        assert_eq!(reopened.recordings[0].text, "Hello world.");
        assert_eq!(reopened.recordings[0].phrases, built.recordings[0].phrases);
        assert!(!reopened.sound(&reopened.recordings[0].phrases[0]).is_empty());

        // Float32 WAV and invalid sample-rate/channel checks.
        let wav_f32 = base.join("clip32.wav");
        write_wav(&wav_f32, 16000, 1, &sound, true);
        assert_eq!(read_wav_16k_mono(&wav_f32).unwrap().len(), sound.len());
        let bad = base.join("bad.wav");
        write_wav(&bad, 8000, 2, &sound, false);
        assert!(read_wav_16k_mono(&bad).unwrap_err().contains("16 kHz mono"));

        let inside = Path::new(env!("CARGO_MANIFEST_DIR")).join("never-create-this-set");
        assert!(build_set(&inside, &[(wav, txt)]).unwrap_err().contains("outside"));
        assert!(!inside.exists());

        let _ = std::fs::remove_dir_all(&base);
    }
}
