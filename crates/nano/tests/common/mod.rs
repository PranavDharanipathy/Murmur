//! What the tests of the whole engine share.

use nano::engine::{Engine, Files};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Says that something was not tested. Written past the test's captured output, so that it is
/// seen, and the check tool does not count the test as passed.
pub fn skipped(why: &str) {
    let _ = writeln!(std::io::stderr(), "\nskipped: {why}");
}

/// The engine, or a word about why it cannot be tested here.
pub fn open() -> Option<Engine> {
    let other = std::env::var_os("MURMUR_MODEL").map(PathBuf::from);
    let model = other.unwrap_or_else(|| repository().join("../models/nano"));
    if !model.join("model.safetensors").exists() {
        skipped("no model in ../models/nano or MURMUR_MODEL");
        return None;
    }
    let mut files = Files::of(&model);
    files.cache = repository().join("target/kernels");
    match Engine::open(&files) {
        Ok(e) => Some(e),
        // Without a card, or without the compiler for changed kernels, there is nothing to test
        Err(e) if e.0.contains("NVIDIA driver") || e.0.contains("must be compiled") => {
            skipped(&e.to_string());
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Speech from this crate's test data (see data/README.md there): 16-bit samples at 16 kHz, one channel.
pub fn speech() -> Vec<f32> {
    let bytes =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/physicsworks.wav"))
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
