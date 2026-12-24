//! Text to word pieces and back, with the results of the tokenizer that ships with the model.
//!
//! It reads the model's `tokenizer.json` and knows only what that file uses: a character map, a
//! leading `▁`, byte pair merges with single bytes as a last resort, and special tokens that are
//! cut out of the text first.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::path::Path;

use serde_json::{Value, json};

const SPACE: char = '▁';

type Map<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

pub struct Tokenizer {
    pieces: Vec<String>,
    ids: Map<String, u32>,
    /// The left and right piece in one key, to the rank of the merge and the piece it makes.
    merges: Map<u64, (u32, u32)>,
    /// The id of each single byte.
    bytes: [u32; 256],
    /// By id: the byte a piece like `<0x41>` stands for.
    byte_of: Vec<Option<u8>>,
    /// Longest first, because the longest match wins.
    special: Vec<(String, u32)>,
    is_special: Vec<bool>,
    map: CharMap,
}

impl Tokenizer {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn from_json(text: &[u8]) -> Result<Self, String> {
        let file: Value = serde_json::from_slice(text).map_err(|e| e.to_string())?;
        let model = &file["model"];
        check(&file)?;

        let vocab = model["vocab"].as_object().ok_or("no vocab")?;
        let mut pieces = vec![String::new(); vocab.len()];
        let mut ids = Map::with_capacity_and_hasher(vocab.len(), Default::default());
        for (piece, id) in vocab {
            let id = id.as_u64().ok_or("a piece without an id")? as usize;
            let free = pieces.get_mut(id).filter(|old| old.is_empty());
            *free.ok_or("the ids have gaps")? = piece.clone();
            ids.insert(piece.clone(), id as u32);
        }

        let pairs = model["merges"].as_array().ok_or("no merges")?;
        let mut merges = Map::with_capacity_and_hasher(pairs.len(), Default::default());
        let mut joined = String::new();
        for (rank, pair) in pairs.iter().enumerate() {
            let (Some(left), Some(right)) = (pair[0].as_str(), pair[1].as_str()) else {
                return Err(format!("merge {rank} is not a pair"));
            };
            let id = |piece: &str| {
                let id = ids.get(piece).copied();
                id.ok_or_else(|| format!("merge {rank}: {piece} is not a piece"))
            };
            joined.clear();
            joined.extend([left, right]);
            let made = id(&joined)?;
            merges.insert(pair_key(id(left)?, id(right)?), (rank as u32, made));
        }

        let mut bytes = [0; 256];
        let mut byte_of = vec![None; pieces.len()];
        for byte in 0..=255u8 {
            let id = *ids.get(&format!("<0x{byte:02X}>")).ok_or("a byte piece is missing")?;
            bytes[byte as usize] = id;
            byte_of[id as usize] = Some(byte);
        }

        let mut special = Vec::new();
        let mut is_special = vec![false; pieces.len()];
        for token in file["added_tokens"].as_array().ok_or("no added_tokens")? {
            let plain = ["single_word", "lstrip", "rstrip", "normalized"];
            let content = token["content"].as_str().unwrap_or_default();
            // `encode` looks for special tokens only where there is a `<`.
            let id = ids.get(content).copied();
            let id = id.filter(|&id| token["id"] == id && content.starts_with('<'));
            let (Some(id), true) = (id, plain.iter().all(|key| token[key] == false)) else {
                return Err(format!("unexpected added token {token}"));
            };
            is_special[id as usize] = token["special"] == true;
            special.push((content.to_string(), id));
        }
        special.sort_by_key(|(content, _)| Reverse(content.len()));

        let map = file["normalizer"]["normalizers"][0]["precompiled_charsmap"].as_str();
        let map = CharMap::new(map.ok_or("no character map")?)?;
        Ok(Self { pieces, ids, merges, bytes, byte_of, special, is_special, map })
    }

    /// The ids of a text. Special tokens written out in it become their ids; none are added.
    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::with_capacity(text.len() / 3 + 2);
        let (mut start, mut at) = (0, 0);
        while let Some(found) = text[at..].find('<') {
            at += found;
            match self.special.iter().find(|(content, _)| text[at..].starts_with(content)) {
                Some((content, id)) => {
                    self.encode_plain(&text[start..at], &mut out);
                    out.push(*id);
                    at += content.len();
                    start = at;
                }
                None => at += 1,
            }
        }
        self.encode_plain(&text[start..], &mut out);
        out
    }

    /// The text of some ids. Ids that do not exist are left out.
    pub fn decode(&self, ids: &[u32], skip_special: bool) -> String {
        let mut out = String::new();
        let mut run = Vec::new();
        for &id in ids {
            let Some(piece) = self.pieces.get(id as usize) else { continue };
            if skip_special && self.is_special[id as usize] {
                continue;
            }
            if let Some(byte) = self.byte_of[id as usize] {
                run.push(byte);
                continue;
            }
            end_run(&mut run, &mut out);
            out.extend(piece.chars().map(|c| if c == SPACE { ' ' } else { c }));
        }
        end_run(&mut run, &mut out);
        if out.starts_with(' ') {
            out.remove(0);
        }
        out
    }

    /// The id of a special token such as `<|en|>`.
    pub fn special(&self, content: &str) -> Option<u32> {
        self.ids.get(content).copied().filter(|&id| self.is_special[id as usize])
    }

    /// Whether a space and the word are a single piece. In Nano's tokenizer they never are: it puts
    /// a space of its own in front, so there are always two. Use `encode(word)` to ask for one.
    pub fn is_one_piece(&self, word: &str) -> bool {
        self.encode(&format!(" {word}")).len() == 1
    }

    fn encode_plain(&self, text: &str, out: &mut Vec<u32>) {
        let text = self.map.apply(text);
        if text.is_empty() {
            return;
        }
        let mut symbols = Vec::with_capacity(text.len() + 1);
        let mut utf8 = [0; 4];
        for c in std::iter::once(SPACE).chain(text.chars()) {
            let c = if c == ' ' { SPACE } else { c };
            let c = &*c.encode_utf8(&mut utf8);
            match self.ids.get(c) {
                Some(&id) => symbols.push(id),
                None => symbols.extend(c.bytes().map(|b| self.bytes[b as usize])),
            }
        }
        self.merge(&symbols, out);
    }

    /// Joins neighbours, the lowest rank first and then from the left, until no merge fits.
    fn merge(&self, symbols: &[u32], out: &mut Vec<u32>) {
        const GONE: u32 = u32::MAX;
        let end = symbols.len();
        let mut ids = symbols.to_vec();
        let mut next: Vec<usize> = (1..=end).collect();
        let mut prev: Vec<usize> = (0..end).map(|i| i.wrapping_sub(1)).collect();
        let find = |left, right| self.merges.get(&pair_key(left, right)).copied();
        let mut queue: BinaryHeap<_> = (1..end)
            .filter_map(|i| find(ids[i - 1], ids[i]).map(|(rank, id)| Reverse((rank, i - 1, id))))
            .collect();
        while let Some(Reverse((_, at, id))) = queue.pop() {
            let right = next[at];
            // The queue keeps old entries. Like the original, only compare what the pair makes now.
            if ids[at] == GONE || right == end {
                continue;
            }
            if find(ids[at], ids[right]).is_none_or(|(_, now)| now != id) {
                continue;
            }
            ids[at] = id;
            ids[right] = GONE;
            next[at] = next[right];
            if next[at] < end {
                prev[next[at]] = at;
                if let Some((rank, id)) = find(ids[at], ids[next[at]]) {
                    queue.push(Reverse((rank, at, id)));
                }
            }
            if at > 0
                && let Some((rank, id)) = find(ids[prev[at]], ids[at])
            {
                queue.push(Reverse((rank, prev[at], id)));
            }
        }
        out.extend(ids.into_iter().filter(|&id| id != GONE));
    }
}

fn pair_key(left: u32, right: u32) -> u64 {
    (left as u64) << 32 | right as u64
}

/// A hash that is much cheaper than the standard one. The keys come from the model, not from
/// someone who would want them to collide.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        for part in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..part.len()].copy_from_slice(part);
            self.write_u64(u64::from_le_bytes(word));
        }
    }

    fn write_u64(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn finish(&self) -> u64 {
        // The map uses the low bits, and a product mixes only upwards.
        self.0 ^ self.0 >> 32
    }
}

/// Refuses a file that asks for something this code does not do.
fn check(file: &Value) -> Result<(), String> {
    let model = &file["model"];
    let steps = file["normalizer"]["normalizers"].as_array().map_or(&[][..], |s| s);
    let replace = json!({"type": "Replace", "pattern": {"String": " "}, "content": "▁"});
    let decoder = json!([
        {"type": "Replace", "pattern": {"String": "▁"}, "content": " "},
        {"type": "ByteFallback"},
        {"type": "Fuse"},
        {"type": "Strip", "content": " ", "start": 1, "stop": 0},
    ]);
    let known = [
        ("model", model["type"] == "BPE" && model["byte_fallback"] == true),
        ("dropout", model["dropout"].is_null()),
        ("continuing_subword_prefix", model["continuing_subword_prefix"].is_null()),
        ("end_of_word_suffix", model["end_of_word_suffix"].is_null()),
        ("ignore_merges", model["ignore_merges"] != true),
        ("pre_tokenizer", file["pre_tokenizer"].is_null()),
        ("decoder", file["decoder"]["decoders"] == decoder),
        (
            "normalizer",
            steps.len() == 3
                && steps[0]["type"] == "Precompiled"
                && steps[1] == json!({"type": "Prepend", "prepend": "▁"})
                && steps[2] == replace,
        ),
    ];
    match known.iter().find(|(_, ok)| !ok) {
        Some((what, _)) => Err(format!("unexpected {what}")),
        None => Ok(()),
    }
}

/// Bytes that are not valid text together become one replacement character each.
fn end_run(run: &mut Vec<u8>, out: &mut String) {
    match std::str::from_utf8(run) {
        Ok(text) => out.push_str(text),
        Err(_) => out.extend(run.iter().map(|_| char::REPLACEMENT_CHARACTER)),
    }
    run.clear();
}

/// SentencePiece's character map: a double-array trie from text to an offset in `texts`, where
/// the replacement ends with a zero byte.
struct CharMap {
    trie: Vec<u32>,
    texts: String,
    classes: Vec<(u32, u32, Class)>,
}

impl CharMap {
    fn new(base64: &str) -> Result<Self, String> {
        let data = decode_base64(base64).ok_or("the character map is not base64")?;
        let (size, rest) = data.split_first_chunk().ok_or("the character map is empty")?;
        let (trie, texts) = rest
            .split_at_checked(u32::from_le_bytes(*size) as usize)
            .ok_or("the character map is cut off")?;
        let trie = trie.as_chunks().0.iter().map(|unit| u32::from_le_bytes(*unit)).collect();
        let texts = String::from_utf8(texts.to_vec()).map_err(|e| e.to_string())?;
        Ok(Self { trie, texts, classes: classes() })
    }

    /// The replacement for the shortest start of `text` that the map knows.
    fn find(&self, text: &str) -> Option<&str> {
        let offset = |unit: u32| ((unit >> 10) << ((unit & 0x200) >> 6)) as usize;
        let mut at = offset(*self.trie.first()?);
        for byte in text.bytes().take_while(|&b| b != 0) {
            at ^= byte as usize;
            let unit = *self.trie.get(at)?;
            if unit & 0x8000_00ff != byte as u32 {
                return None;
            }
            at ^= offset(unit);
            if unit & 0x100 != 0 {
                let start = (self.trie.get(at)? & 0x7fff_ffff) as usize;
                return self.texts.get(start..)?.split('\0').next();
            }
        }
        None
    }

    /// The original looks up a whole cluster (a letter with its marks) if it is under 6 bytes and
    /// replaces all of it even when only its start is in the map, so marks can get lost. The model
    /// learned from such text, so this does the same.
    fn apply(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while !rest.is_empty() {
            let (cluster, after) = rest.split_at(self.cluster_len(rest));
            rest = after;
            if cluster.len() < 6
                && let Some(new) = self.find(cluster)
            {
                out.push_str(new);
                continue;
            }
            let mut utf8 = [0; 4];
            for c in cluster.chars() {
                let c = &*c.encode_utf8(&mut utf8);
                out.push_str(self.find(c).unwrap_or(c));
            }
        }
        out
    }

    /// The length of the first grapheme cluster. Pairs of flag letters and Korean syllable parts
    /// are not joined: those are too long to be looked up whole and not in the map alone.
    fn cluster_len(&self, text: &str) -> usize {
        let bytes = text.as_bytes();
        if bytes.starts_with(b"\r\n") {
            return 2;
        }
        // Most text is ASCII followed by ASCII.
        if bytes[0] < 128 && bytes.get(1).is_none_or(|&b| b < 128) {
            return 1;
        }
        let mut chars = text.char_indices();
        let mut before = chars.next().map_or(Class::Other, |(_, c)| self.class(c));
        // An emoji with only marks after it, and a consonant with only marks or a linker after it.
        let mut emoji = before == Class::Emoji;
        let mut consonant = before == Class::Consonant;
        let mut linked = false;
        for (at, c) in chars {
            let class = self.class(c);
            let joins = match class {
                _ if before == Class::Control => false,
                Class::Control => false,
                Class::Mark | Class::NonJoiner | Class::Linker | Class::Joiner | Class::Vowel => {
                    true
                }
                _ if before == Class::Prefix => true,
                Class::Emoji => emoji && before == Class::Joiner,
                Class::Consonant => consonant && linked,
                _ => false,
            };
            if !joins {
                return at;
            }
            match class {
                Class::Mark => {}
                Class::Linker => linked = true,
                Class::Joiner => {}
                Class::NonJoiner => consonant = false,
                _ => {
                    emoji = class == Class::Emoji;
                    consonant = class == Class::Consonant;
                    linked = false;
                }
            }
            // A second joiner in a row ends an emoji sequence.
            emoji &= !(before == Class::Joiner && class != Class::Emoji);
            before = class;
        }
        text.len()
    }

    fn class(&self, c: char) -> Class {
        let c = c as u32;
        let after = self.classes.partition_point(|&(start, _, _)| start <= c);
        match after.checked_sub(1).map(|i| self.classes[i]) {
            Some((_, end, class)) if c <= end => class,
            _ => Class::Other,
        }
    }
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let six = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | six as u32;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Some(out)
}

/// What a character does in a grapheme cluster (Unicode Standard Annex 29).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Class {
    Other,
    Control,
    Mark,
    /// U+200C, a mark that also ends a chain of consonants.
    NonJoiner,
    /// U+200D.
    Joiner,
    /// Joins two Indic consonants.
    Linker,
    /// A mark with its own width.
    Vowel,
    /// Joins what follows it.
    Prefix,
    Emoji,
    Consonant,
}

/// The ranges in `CLASSES` as first and last character.
fn classes() -> Vec<(u32, u32, Class)> {
    let hex = |text: &str| u32::from_str_radix(text, 16).unwrap_or(0);
    let mut end = 0;
    let range = |entry: &str| {
        let letter = entry.find(|c: char| c.is_ascii_uppercase()).unwrap_or(0);
        let start = end + hex(&entry[..letter]);
        end = start + hex(&entry[letter + 1..]);
        let class = match entry.as_bytes()[letter] {
            b'C' => Class::Control,
            b'E' => Class::Mark,
            b'N' => Class::NonJoiner,
            b'J' => Class::Joiner,
            b'L' => Class::Linker,
            b'S' => Class::Vowel,
            b'R' => Class::Prefix,
            b'P' => Class::Emoji,
            _ => Class::Consonant,
        };
        (start, end, class)
    };
    CLASSES.split_ascii_whitespace().map(range).collect()
}

/// Every range as: distance from the end of the range before it, class letter, length minus one,
/// both numbers in hex. Found by asking the original about each character, so it fits
/// the Unicode version that one uses.
const CLASSES: &str = "\
    0C1f 60C20 aP 4C 1P 252E6f 114E6 108E2c 2E 2E1 2E1 2E 39R5 bEa 2C 2fE14 11E 66E6 1R 2E5 3E1 \
    2E3 22R 2E 1fE1a 5cEa 3bE8 aE 19E3 2E8 2E2 2E4 2cE2 35R1 6E8 2bE17 1R 1E1f 1S 12I24 1E 1S \
    1E 2S2 1E7 1S3 1L 1S1 2E6 1I7 3E1 15I7 2E 1S1 12I13 2I6 2I 4I3 3E 2E 1S1 1E3 3S1 3S1 1L aE \
    5I1 2I 3E1 dI1 dE 3E1 1S 39E 2S2 1E1 5E1 3E2 4E 1fE1 4E cE1 1S 12I13 2I6 2I1 2I4 3E 2S2 1E4 \
    2E1 1S 2S1 1L 15E1 16I 1E5 2E 1S1 12I13 2I6 2I1 2I4 3E 2E1 1S 1E3 3S1 3S1 1L 8E2 5I1 2I 3E1 \
    eI 11E 3cE 1S 1E 1S1 4S2 2S2 1E aE 29E 1S2 1E 11I13 2If 3E 2E2 1S3 2E2 2E2 1L 8E1 2I2 8E1 \
    1eE 1S1 39E 2S 1E1 1S 1E 1S1 2E2 2E3 8E1 cE1 10S dE1 1S1 12I25 1E1 2E 1S1 1E3 2S2 2S2 1L 1R \
    9E bE1 1eE 1S1 47E 5E 1S1 1E2 2E 2S6 1E 13S1 3eE 2S 1E6 dE7 63E 2S 1E8 cE6 4aE1 1cE 2E 2E \
    5S1 32Ed 1S 1E4 2E1 6Ea 2E23 aE 3aI2a 3E3 1S 1E5 2L 1E 1S1 1E1 1I 11I5 1S1 1E1 1I3 1E2 1I \
    4I1 8I2 1E3 1Ic 1E 2S 1E1 7E 1I fE 2c0E2 3b3E3 1dE2 1eE1 1fE1 dI33 1E1 1S 1E6 1S7 1E 1S1 \
    1E8 1L 1E aE 2eE2 1C 1E 76E1 23E 77E2 1S3 1E1 1S2 5S1 1E 1S5 1E2 dcE1 1S1 1E 5I34 1S 1E 1S \
    1E6 2L 2E 3E7 1S5 1E9 3E 31E2d 3Eb 15E3 1S 7I1 7I20 1E9 1S3 1E1 1L 1I7 1fE8 dE1 1S 1I1d 1S \
    1E3 1S1 1E2 1L 1E1 1I1 cI2 29E 1S 1E1 1S2 1E 1S 1E4 31S7 1E7 1S1 1E1 99E2 2Ec 1S 1E6 5E 7E \
    3S 1E1 c7E3f 20cC 1N 1J 1C1 19C6 eP dP 17Cf 61E20 32P 17P 5bP5 10P1 170P1 dP a7P 1aPa 5P2 c8P \
    e8P1 bP aP 3bP3 2P4 aP 3P 3P1 3P 5P 3P 2P1 3P 4P 4P1 9P2 6P 2P 6Pb cP1 3P 2P1 2P 13P 3P1 \
    13P5 2P 2P1 4P1 6P 3P1 5P1 cP1 6P1 3P 6P1 2P 2P1 15P1 6P5 2P3 3P 5P 3P 3P5 2P 3P 2P 2P 7P \
    4P 7P bP1 10P 3P 5P 2P 5P2 2P cP1 31P2 aP fP fP 175P1 1d0P2 14P1 34P 5P 19aE2 8eE 61E1f \
    22bE5 1P dP 5cE1 1fdP 2P 73d6E3 2E9 21E1 51E1 111E 4E 5E 18S1 1E1 1S 5E 54S1 33Sf 1E1 1bE11 \
    eE 27E7 1aEa 1S 1E 2dE2 1S 6I2 4I23 1E 1S1 1E3 1S1 1E1 1S1 1L 20I4 1E 2I8 bI4 2bE5 1S1 1E1 \
    1S1 1E1 dE 9E 1S 13If 2I2 7I 2E 2I1 31E 2E2 3E1 6E1 2E 1fIa 1S 1E1 1S1 6S 1L caI1a 9S1 1E \
    1S1 1E 1S1 2S 1E 4f31E 2e2Ef 11Ef d0C 9fE1 51Cb 202E e3E 96E4 686I 1E2 2E1 6E3 1I3 2I2 2I1c \
    3E2 5L a6E1 23eE3 42E4 13eE1 4eE5 47Ea 32E3 7bS 1E 1S 36Ee 2aE 3E1 bE2 1S 2eS2 1E3 1S1 1E1 \
    3R 5E bR 33E2 1I23 1E4 1S 1E5 1L 1E 10I 1S1 1I 2cE dE1 1S 31S2 1E8 1S 1E 2R1 6E3 2S 1E 5dS2 \
    1E2 1S1 1E3 7E 3E 9eE 1S2 1E7 16E1 1S1 38E1 2E 1S 1E 1S3 3S1 3S1 1E aE bS1 3E6 4E4 cI9 2I \
    3I 2I25 3E 1S1 1E5 2E 3E 2E2 1S 2S1 1E1 1L 1R 1E fE1 53S2 1E7 1S1 1E2 1S 1E 18E 52E 1S1 1E5 \
    1S 1E 1S1 1E 1S 1E1 1S 1E1 ecE 1S1 1E3 3S3 1E1 1S 1E1 1cE1 53S2 1E7 1S1 1E 1S 1E1 6bE 1S 1E \
    1S1 1E7 66E 1S 1E 3E3 1S 1E4 101S2 1E8 1S 1E1 c6I6 3I 3I7 2I1 2I17 1E 1S4 2S1 3E2 1L 1R 1S \
    1R 1S 1E 8eS2 1E3 3E1 1S3 1E 4S 1cI 1E9 1I27 1E5 1S 2E3 9L 9I 1E5 1S1 1E2 1I27 1R5 1Ec 1S \
    1E 1L c7E 1S 1E2 1S 1E 1S c8S 1E6 2E5 1S 1E 53E15 2S 1E6 1S 1E1 1S 1E1 7bE5 4E 2E1 2E6 1R \
    1E 43S4 2E1 2S1 1E 1S 1E 15cE1 1S1 aE1 1R 1S 1Ic 2I21 1S1 1E4 4S1 1E1 1L 18E 14d6Cf 1E 7Ee \
    2cc9Eb 1S2 1E2 9c1E4 3cE6 419E 2S36 8E3 52E cE1 4cacE1 2C3 125dE2d 3E16 21fE4 4E5 1C7 1E7 \
    3E6 1fE3 95E2 7bcE36 5E31 9E fE 17E4 2Ee 551E6 2E10 3E6 2E1 2E4 65E a1E6 178E 3eE3 1fdE3 \
    ffE1 f4E 3E 8E1 6E 1dbE6 6eE6 6baP 28P3 65Pb 10P1 10P fP1 26P9 71P1 dP1 fP 3P9 14P37 1cPe \
    bP 15P 3P8 2P3 aP16 7Pbb 3P6f 3P1 2P2 3P52 3P2 2P3 1E4 1Pfd 2P3e cP5 2P17 8P1 3P7 dP 3P3 3P \
    5P1 eP1 3P 9P1 aP 6P2 dP2 9P2 3P 2P 5P 7P 4P 7P55 31P45 6P7 3P10 4P 2P5 3Pc dbP25 dP3 39P7 \
    bP5 29P7 1fP1 dP3 3Pd aP26 dP2e 2P9 2Pb8 59P7 fP91 101P3fd c0003C1f 1E5f 1C7f 1Eef 1Ce0f";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clusters() {
        let map = CharMap { trie: vec![], texts: String::new(), classes: classes() };
        let split = |text: &str| {
            let (mut rest, mut sizes) = (text, vec![]);
            while !rest.is_empty() {
                let len = map.cluster_len(rest);
                sizes.push(rest[..len].chars().count());
                rest = &rest[len..];
            }
            sizes
        };
        assert_eq!(split("ab\r\n\n"), [1, 1, 2, 1]);
        assert_eq!(split("e\u{301}\u{323}x"), [3, 1]);
        assert_eq!(split("\t\u{301}"), [1, 1]);
        assert_eq!(split("\0\u{340}\u{301}"), [1, 2]);
        assert_eq!(split("™\u{301}\u{11000}\u{200d}™"), [4, 1]);
        assert_eq!(split("\u{600}ab"), [2, 1]);
        assert_eq!(split("👍🏽\u{200d}™™"), [4, 1]);
        assert_eq!(split("👍\u{200d}\u{200d}™"), [3, 1]);
        assert_eq!(split("a\u{200d}™"), [2, 1]);
        assert_eq!(split("क\u{94d}क\u{94d}\u{200d}कक"), [6, 1]);
        assert_eq!(split("क\u{94d}\u{200c}क"), [3, 1]);
    }

    #[test]
    fn base64() {
        assert_eq!(decode_base64("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        assert_eq!(decode_base64("a b"), None);
    }
}
