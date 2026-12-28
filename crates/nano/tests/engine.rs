//! Checks of the whole engine. They need the model (MURMUR_MODEL, or `models/nano` beside the
//! repository) and an NVIDIA card, so they only run with `--include-ignored`.

mod common;

use common::{open, skipped, speech};
use nano::engine::{MOST, PROMPT};

/// One test, because loading the model takes seconds and the card should have one user.
#[test]
#[ignore = "needs the model and an NVIDIA card"]
fn engine() {
    let mut e = open();
    let speech = speech();

    // Without any tolerance, drafts of any kind and early hearing never change the text
    let loose = std::mem::replace(&mut e.loose, 0.0);
    let guesses = e.guesses;
    if !guesses {
        skipped("no guess layer beside the model, so only drafts in parts are tested");
    }
    let mut words = 0;
    let mut steps = [0; 3];
    let mut known = 0;
    for seconds in [0.5, 1.28, 1.29, 2.0, 3.0, 5.12, 7.0, 10.0, 12.8, 15.99, 16.0] {
        let sound = &speech[32000..][..(seconds * 16000.0) as usize];
        let plain = e.plain(sound).unwrap();
        for (k, (guess, misled)) in [(false, false), (true, false), (true, true)].iter().enumerate()
        {
            (e.guesses, e.misled) = (*guess && guesses, *misled);
            assert_eq!(
                e.clip(sound).unwrap(),
                plain,
                "{seconds} s, guess {guess}, misled {misled}"
            );
            steps[k] += if seconds >= 5.0 { e.steps } else { 0 };
            // what the guard asks is known from the writing, and the same as when it is asked for
            let gain = e.gain();
            let fit = e.fit(&[&plain, &PROMPT[..1]]).unwrap();
            assert!(gain.is_nan() || (gain - fit[0] + fit[1]).abs() < 0.3, "{gain}, not {fit:?}");
            known += !gain.is_nan() as usize;
        }
        (e.guesses, e.misled) = (guesses, false);
        for part in [sound.len() / 3, sound.len() * 2 / 3] {
            e.ahead(&sound[..part]).unwrap();
        }
        let mut w = e.first(sound).unwrap();
        assert_eq!(e.finish(&mut w).unwrap(), plain, "{seconds} s heard ahead");
        assert!(w.done() && w.text() == plain);
        words += plain.len();
    }
    assert!(words > 100, "only {words} pieces for {} s of speech", 75);
    // The checks put any guess right, so a layer that guesses nonsense only shows in the steps
    assert!(known > 25, "only {known} of 33 texts have a known gain");
    println!("steps in parts, with guesses, with spoilt ones: {steps:?}, {words} pieces");
    assert!(!guesses || steps[1] * 4 < steps[0] * 3, "the guesses are no help: {steps:?}");
    assert!(!guesses || steps[2] < words / 2, "spoilt guesses are not mended: {steps:?}");

    // With it, the same sound still gives the same text, and one close to the model's own
    e.loose = loose;
    let sound = &speech[32000..192_000];
    let (text, plain) = (e.clip(sound).unwrap(), e.plain(sound).unwrap());
    assert_eq!(e.clip(sound).unwrap(), text);
    let (gain, fit) = (e.gain(), e.fit(&[&text, &PROMPT[..1]]).unwrap());
    assert!(gain.is_nan() || (gain - fit[0] + fit[1]).abs() < 0.3, "{gain}, not {fit:?}");
    let fit = e.fit(&[&text, &plain]).unwrap();
    assert!(fit[0] > fit[1] - 3.0, "far less likely: {fit:?}");
    e.loose = 0.0;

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

    // Speech passes the guard, and silence has no text
    assert_eq!(e.spoken(sound).unwrap(), text);
    assert!(!e.made_up(sound, &text).unwrap() && !e.made_up(sound, &[]).unwrap());
    assert!(e.spoken(&vec![0.0; 40_000]).unwrap().is_empty());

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
            for guess in [false, guesses] {
                e.guesses = guess;
                assert_eq!(e.clip(&sound).unwrap(), plain, "kind {k}, {samples} samples");
            }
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
        for guess in [false, guesses] {
            e.guesses = guess;
            assert_eq!(e.clip(sound).unwrap(), plain, "{seconds} s without end");
        }
    }
    e.end = end;

    // And the engine still works
    assert_eq!(e.clip(sound).unwrap(), text);
}
