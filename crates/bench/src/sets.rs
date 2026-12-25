//! Recorded speech, and the names an engine may expect in it.
//!
//! A set is a folder outside the repository with `audio.bin` (all recordings one after another,
//! little-endian f32, 16 kHz) and `set.json`.

use crate::engines::Config;
use crate::util::Fallible;
use serde_json::Value;
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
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

    /// Seconds of the phrases, without the pauses between them, and of the whole recordings.
    pub fn seconds(&self) -> (f64, f64) {
        let speech = self.recordings.iter().flat_map(|r| &r.phrases).map(ExactSizeIterator::len);
        let sound = self.recordings.iter().map(|r| r.samples.len());
        (speech.sum::<usize>() as f64 / RATE, sound.sum::<usize>() as f64 / RATE)
    }

    pub fn refs(&self) -> Vec<String> {
        self.recordings.iter().map(|r| normalize(&r.text)).collect()
    }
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
        if !config.has("names") && !config.has("list") {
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
        assert_eq!(set.seconds(), (3.0, 4.0));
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
}
