//! Does the engine write only what was said? No words for sounds without any, no words lost to the
//! guard, and never a "yes" for a "no". Needs the model and a card, like tests/engine.rs.

mod common;

use nano::engine::Engine;
use nano::tokenizer::Tokenizer;
use std::f32::consts::TAU;

/// Even noise from -1 to 1, the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

const SECONDS: [f32; 6] = [0.3, 0.6, 1.0, 2.0, 5.0, 12.0];

/// Sounds without words, by kind.
fn wordless() -> Vec<(&'static str, Vec<f32>)> {
    let mut dice = Dice(0x5eed_2026_1225);
    let mut out = vec![];
    for seconds in SECONDS {
        let count = (seconds * 16000.0) as usize;
        let time = |i: usize| i as f32 / 16000.0;
        let wave = |f: f32, i: usize| (TAU * f * time(i)).sin();
        out.push(("silence", vec![0.0; count]));
        for loud in [0.0005, 0.005, 0.05] {
            out.push(("white noise", (0..count).map(|_| loud * dice.roll()).collect()));
            let mut slow = 0.0;
            let mut brown = |_| {
                slow = 0.98 * slow + 0.1 * dice.roll();
                4.0 * loud * slow
            };
            out.push(("brown noise", (0..count).map(&mut brown).collect()));
            let hum = |i| loud * (wave(50.0, i) + 0.5 * wave(100.0, i) + 0.3 * wave(150.0, i));
            out.push(("hum", (0..count).map(hum).collect()));
        }
        for f in [220.0, 1000.0, 3000.0] {
            out.push(("tone", (0..count).map(|i| 0.1 * wave(f, i)).collect()));
        }
        for every in [1600, 5600] {
            let click = |i: usize| if i % every < 24 { 0.4 * dice.roll() } else { 0.0 };
            out.push(("clicks", (0..count).map(click).collect()));
        }
        for root in [131.0, 196.0] {
            // a new chord every half second, each note fading
            let chord = |i: usize| {
                let (bar, since) = (i / 8000 % 4, (i % 8000) as f32 / 16000.0);
                let base = root * [1.0, 1.335, 1.5, 1.122][bar];
                let note = |k: f32| wave(base * k, i) + 0.4 * wave(2.0 * base * k, i);
                0.06 * (-3.0 * since).exp() * (note(1.0) + note(1.26) + note(1.5))
            };
            out.push(("music", (0..count).map(chord).collect()));
        }
    }
    out
}

/// Whether a text agrees, and whether it denies something.
fn meaning(text: &str) -> (bool, bool) {
    const YES: [&str; 7] = ["yes", "yeah", "yep", "ok", "okay", "sure", "right"];
    const NO: [&str; 8] = ["no", "nope", "not", "never", "nobody", "none", "cannot", "disagree"];
    let text = text.to_lowercase().replace('’', "'");
    let words = || text.split(|c: char| !c.is_alphanumeric() && c != '\'');
    let no = words().any(|w| NO.contains(&w) || w.ends_with("n't"));
    (words().any(|w| YES.contains(&w)), no)
}

#[test]
fn meanings() {
    assert_eq!(meaning("Yes, please."), (true, false));
    assert_eq!(meaning("No."), (false, true));
    assert_eq!(meaning("I can’t do it"), (false, true));
    assert_eq!(meaning("I can do it, note that."), (false, false));
}

struct Said {
    voice: String,
    text: String,
    sound: Vec<f32>,
}

/// Short answers and pairs of opposite sentences, spoken by tests/replies.ps1.
fn replies() -> Option<Vec<Said>> {
    let other = std::env::var_os("MURMUR_REPLIES").map(std::path::PathBuf::from);
    let folder = other.unwrap_or_else(|| common::repository().join("../speech/replies"));
    let index = std::fs::read_to_string(folder.join("index.txt")).ok()?;
    let sound = common::samples(&std::fs::read(folder.join("audio.pcm")).ok()?);
    let line = |l: &str| {
        let mut parts = l.trim_start_matches('\u{feff}').splitn(4, '\t');
        let mut next = || parts.next().unwrap();
        let (at, n): (usize, usize) = (next().parse().unwrap(), next().parse().unwrap());
        Said { voice: next().into(), text: next().into(), sound: sound[at..at + n].to_vec() }
    };
    Some(index.lines().filter(|l| !l.is_empty()).map(line).collect())
}

fn check_wordless(e: &mut Engine, t: &Tokenizer) {
    let (mut all, mut before, mut wrong) = (0, 0, vec![]);
    let has_words = |text: &str| text.contains(char::is_alphanumeric);
    for (kind, sound) in wordless() {
        all += 1;
        before += has_words(&t.decode(&e.clip(&sound).unwrap(), true)) as usize;
        let text = t.decode(&e.spoken(&sound).unwrap(), true);
        if has_words(&text) {
            wrong.push((kind, sound.len() as f32 / 16000.0, text));
        }
    }
    println!("words on {before} of {all} wordless sounds, with the guard on {}", wrong.len());
    assert!(wrong.is_empty(), "words that nobody said: {wrong:?}");
}

fn check_silence_around(e: &mut Engine, t: &Tokenizer) {
    let words = |text: String| -> Vec<String> {
        let text = text.to_lowercase();
        let words = text.split(|c: char| !c.is_alphanumeric() && c != '\'');
        words.filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let speech = common::speech();
    for from in (32_000..600_000).step_by(80_000) {
        let sound = &speech[from..from + 64_000];
        let text = e.clip(sound).unwrap();
        assert_eq!(e.spoken(sound).unwrap(), text, "the guard changed speech at {from}");
        assert!(!text.is_empty());
        let plain = words(t.decode(&text, true));
        let silence = vec![0.0; 64_000];
        for sound in [[&silence, sound].concat(), [sound, &silence].concat()] {
            let around = words(t.decode(&e.spoken(&sound).unwrap(), true));
            // the cut words at both ends may be heard in another way
            assert!(around.len() <= plain.len() + 2, "{plain:?} became {around:?}");
        }
    }
}

/// Whether a text says the opposite: a yes for a no, or a sentence with its "not" lost or added.
fn is_opposite(said: &str, heard: &str) -> bool {
    let ((yes, no), (heard_yes, heard_no)) = (meaning(said), meaning(heard));
    let sentence = said.split(' ').count() > 1 && heard.split(' ').count() > 1;
    (yes && !no && heard_no) || (no && heard_yes && !heard_no) || (sentence && no != heard_no)
}

#[test]
fn opposites() {
    for (said, heard) in
        [("Yes.", "No."), ("No.", "Yeah."), ("I can.", "I can't."), ("I don't.", "I do.")]
    {
        assert!(is_opposite(said, heard), "{said} {heard}");
    }
    for (said, heard) in
        [("Yes.", "Yeah."), ("Yep.", "Yab."), ("Don't.", "Yo."), ("I can.", "I can")]
    {
        assert!(!is_opposite(said, heard), "{said} {heard}");
    }
}

fn check_replies(e: &mut Engine, t: &Tokenizer, said: &[Said]) {
    let mut dice = Dice(0x0dd5);
    let (mut lost, mut opposite, mut garbled) = (vec![], vec![], vec![]);
    let mut all = 0;
    for s in said {
        let power = s.sound.iter().map(|x| x * x).sum::<f32>() / s.sound.len() as f32;
        // even noise from -1 to 1 has a power of a third; 10 dB below the voice
        let noise = (power * 3.0 / 10.0).sqrt();
        let ways: [(&str, Vec<f32>); 3] = [
            ("clean", s.sound.clone()),
            ("quiet", s.sound.iter().map(|x| x * 0.03).collect()),
            ("noisy", s.sound.iter().map(|x| x + noise * dice.roll()).collect()),
        ];
        for (way, sound) in ways {
            all += 1;
            let ids = e.spoken(&sound).unwrap();
            let text = t.decode(&ids, true);
            let what = format!("{} {way}: \"{}\" became \"{text}\"", s.voice, s.text);
            if text.trim().is_empty() {
                lost.push(what);
            } else if is_opposite(&s.text, &text) {
                opposite.push(what);
            } else if meaning(&text) != meaning(&s.text) {
                garbled.push(what);
            }
        }
    }
    println!("{all} replies: {} lost, {} opposite", lost.len(), opposite.len());
    println!("{} garbled: {garbled:#?}", garbled.len());
    assert!(lost.is_empty(), "no text for: {lost:#?}");
    assert!(opposite.is_empty(), "the opposite: {opposite:#?}");
    // The model itself mishears a few single words. More than 1 in 100 would be a step back
    assert!(garbled.len() * 100 <= all, "too many garbled: {garbled:#?}");
}

/// One test, because loading the model takes seconds and the card should have one user.
#[test]
fn writes_only_what_was_said() {
    let Some(mut e) = common::open() else { return };
    let model = std::env::var_os("MURMUR_MODEL").map(std::path::PathBuf::from);
    let model = model.unwrap_or_else(|| common::repository().join("../models/nano"));
    let t = Tokenizer::load(&model.join("tokenizer.json")).unwrap();
    check_wordless(&mut e, &t);
    check_silence_around(&mut e, &t);
    match replies() {
        Some(said) => check_replies(&mut e, &t, &said),
        None => common::skipped("no spoken replies; make them with crates/nano/tests/replies.ps1"),
    }
}
