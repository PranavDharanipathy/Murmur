//! Checks of the whole engine. They need the model (MURMUR_MODEL, or ../models/nano next to the
//! repository) and an NVIDIA card, and are skipped without them.

use nano::engine::{Engine, Files, MOST};
use std::path::{Path, PathBuf};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn open() -> Option<Engine> {
    let other = std::env::var_os("MURMUR_MODEL").map(PathBuf::from);
    let model = other.unwrap_or_else(|| repository().join("../models/nano"));
    if !model.join("model.safetensors").exists() {
        eprintln!("skipped: no model in {}", model.display());
        return None;
    }
    let mut files = Files::of(&model);
    files.cache = repository().join("target/kernels");
    match Engine::open(&files) {
        Ok(e) => Some(e),
        // Without a card, or without the compiler for changed kernels, there is nothing to test
        Err(e) if e.0.contains("NVIDIA driver") || e.0.contains("must be compiled") => {
            eprintln!("skipped: {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Speech from the repository's test data: 16-bit samples at 16 kHz, one channel.
fn speech() -> Vec<f32> {
    let bytes = std::fs::read(repository().join("tests/data/physicsworks.wav")).unwrap();
    let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
    let number = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    assert_eq!([number(22), number(24), number(34)], [1, 16000, 16]);
    let sample = |b: &[u8; 2]| i16::from_le_bytes(*b) as f32 / 32768.0;
    bytes[data..].as_chunks::<2>().0.iter().map(sample).collect()
}

/// One test, because loading the model takes seconds and the card should have one user.
#[test]
fn engine() {
    let Some(mut e) = open() else { return };
    let speech = speech();

    // Drafts and early hearing never change the text
    let mut words = 0;
    for seconds in [0.5, 1.28, 1.29, 2.0, 3.0, 5.12, 7.0, 10.0, 12.8, 15.99, 16.0] {
        let sound = &speech[32000..][..(seconds * 16000.0) as usize];
        let plain = e.plain(sound).unwrap();
        assert_eq!(e.clip(sound).unwrap(), plain, "{seconds} s in parts");
        for part in [sound.len() / 3, sound.len() * 2 / 3] {
            e.ahead(&sound[..part]).unwrap();
        }
        let mut w = e.first(sound).unwrap();
        assert_eq!(e.finish(&mut w).unwrap(), plain, "{seconds} s heard ahead");
        assert!(w.done() && w.text() == plain);
        words += plain.len();
    }
    assert!(words > 100, "only {words} pieces for {} s of speech", 75);

    // A draft of something else is no harm
    e.ahead(&speech[400_000..500_000]).unwrap();
    let sound = &speech[32000..112_000];
    let mut w = e.first(sound).unwrap();
    let text = e.finish(&mut w).unwrap();
    assert_eq!(text, e.plain(sound).unwrap());

    // The spoken text fits better than one with another word
    let mut other = text.clone();
    other[1] = 9;
    let fits = e.fit(&[&text, &other]).unwrap();
    assert!(fits[0] > fits[1] + 1.0 && fits[0] <= 0.0, "{fits:?}");
    assert!(e.fit(&[]).is_err() && e.fit(&[&[9; 160]]).is_err());
    assert!(e.fit(&[&[9, 16384]]).is_err() && e.fit(&[&[u32::MAX]]).is_err());
    assert!(e.clip(&[]).unwrap().is_empty());
    assert!(e.fit(&[&text]).is_err(), "nothing was heard, so nothing can fit");

    // Sounds without words, and broken ones
    let tone = |i: usize| (i as f32 * 0.05).sin() * 0.3;
    let noise = |i: usize| ((i * 7919 % 1009) as f32 / 1009.0 - 0.5) * 0.2;
    let kinds: [&dyn Fn(usize) -> f32; 7] = [
        &|_| 0.0,
        &tone,
        &noise,
        &|_| f32::NAN,
        &|_| f32::INFINITY,
        &|i| if i % 1000 == 0 { f32::NAN } else { tone(i) },
        &|i| if i % 2 == 0 { 1e30 } else { -1e30 },
    ];
    for (k, kind) in kinds.iter().enumerate() {
        for samples in [0, 1, 159, 319, 320, 480, 1600, 20_480, 20_481, 100_000, 256_000, 256_159] {
            let sound: Vec<f32> = (0..samples).map(kind).collect();
            let plain = e.plain(&sound).unwrap();
            assert!(plain.len() <= MOST);
            assert_eq!(e.clip(&sound).unwrap(), plain, "kind {k}, {samples} samples");
            assert!(samples >= 320 || plain.is_empty());
        }
    }
    assert!(e.clip(&vec![0.0; 256_160]).is_err());

    // Texts and parts that never end stop at the limit
    let end = std::mem::replace(&mut e.end, u32::MAX);
    for seconds in [1, 4, 16] {
        let sound = &speech[..seconds * 16000];
        let plain = e.plain(sound).unwrap();
        assert_eq!(plain.len(), MOST);
        assert_eq!(e.clip(sound).unwrap(), plain, "{seconds} s without end");
    }
    e.end = end;

    // And the engine still works
    assert_eq!(e.clip(sound).unwrap(), text);
}
