//! What the tests of the whole engine share.

use nano::engine::{Engine, Files};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Says that a part of a test was left out. Written past the test's captured output, so that it is
/// seen, and `check` does not count the test as passed.
pub fn skipped(why: &str) {
    let _ = writeln!(std::io::stderr(), "\nskipped: {why}");
}

/// The folder of the model: MURMUR_MODEL, or `models/nano` beside the repository.
pub fn model() -> PathBuf {
    let other = std::env::var_os("MURMUR_MODEL").map(PathBuf::from);
    let model = other.unwrap_or_else(|| repository().join("../models/nano"));
    let found = model.join("model.safetensors").exists();
    assert!(found, "no model in ../models/nano or in the folder that MURMUR_MODEL names");
    model
}

pub fn open() -> Engine {
    let mut files = Files::of(&model());
    files.cache = repository().join("target/kernels");
    Engine::open(&files).unwrap_or_else(|e| panic!("{e}"))
}

/// 41 seconds of speech, see data/README.md: 16-bit samples at 16 kHz, one channel.
pub fn speech() -> Vec<f32> {
    let bytes =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/librispeech.wav"))
            .unwrap();
    let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
    let number = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    assert_eq!([number(22), number(24), number(34)], [1, 16000, 16]);
    samples(&bytes[data..])
}

pub fn samples(bytes: &[u8]) -> Vec<f32> {
    let sample = |b: &[u8; 2]| i16::from_le_bytes(*b) as f32 / 32768.0;
    bytes.as_chunks::<2>().0.iter().map(sample).collect()
}
