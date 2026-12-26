//! The live path with a stand-in for the engine and a clock that only moves when told to: exact
//! times, no waiting, the same on any computer.

use live::awake::AwakeRules;
use live::path::{BLOCK, BLOCK_S, Counts, Event, Path, RATE, Rules, Show, Shown};
use live::work::{Engine, Worker};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// Writes one word for every 0.4 s of "speech": a word is a sound of its own loudness. Every
/// call takes `cost` seconds, and more if the graphics card fell asleep.
struct Fake {
    clock: Rc<Cell<f64>>,
    plan: Rc<Plan>,
    worked: f64,
    calls: usize,
    draft: String,
}

type Fails = dyn Fn(usize, &str) -> bool;
type Writes = dyn Fn(&[f32], &str) -> String;

struct Plan {
    cost: Cell<f64>,
    awake: f64,
    /// Seconds without work after which the card sleeps, and what the next call takes then.
    sleeps: f64,
    waking: f64,
    /// Whether a call fails, by its number and name.
    fails: Box<Fails>,
    /// The text for a sound, by the name of the call.
    text: Box<Writes>,
    /// First texts are not checked to the end when in a hurry.
    unchecked: bool,
    log: RefCell<Vec<(&'static str, f64, usize)>>,
}

impl Default for Plan {
    fn default() -> Plan {
        Plan {
            cost: Cell::new(0.01),
            awake: 0.002,
            sleeps: f64::INFINITY,
            waking: 0.0,
            fails: Box::new(|_, _| false),
            text: Box::new(|sound, _| words(sound)),
            unchecked: false,
            log: RefCell::default(),
        }
    }
}

impl Fake {
    fn call(&mut self, name: &'static str, sound: &[f32], cost: f64) -> Result<String, String> {
        let (now, asleep) = (self.clock.get(), self.clock.get() - self.worked > self.plan.sleeps);
        self.plan.log.borrow_mut().push((name, now, sound.len()));
        self.clock.set(now + if asleep { self.plan.waking } else { cost });
        self.worked = self.clock.get();
        self.calls += 1;
        assert!(sound.len() <= 16 * RATE, "longer than the engine can hear");
        if (self.plan.fails)(self.calls, name) {
            Err("broken".into())
        } else {
            Ok((self.plan.text)(sound, name))
        }
    }
}

impl Engine for Fake {
    fn ahead(&mut self, sound: &[f32]) -> Result<String, String> {
        self.call("ahead", sound, self.plan.cost.get())
    }
    fn first(&mut self, sound: &[f32], hurry: bool) -> Result<(String, bool), String> {
        // one check is quicker than a whole text
        let part = if hurry && self.plan.unchecked { 0.5 } else { 1.0 };
        let text = self.call("first", sound, part * self.plan.cost.get())?;
        self.draft = (self.plan.text)(sound, "finish");
        Ok((text, !(hurry && self.plan.unchecked)))
    }
    fn finish(&mut self) -> Result<String, String> {
        self.call("finish", &[], self.plan.cost.get())?;
        Ok(self.draft.clone())
    }
    fn settle(&mut self, sound: &[f32]) -> Result<String, String> {
        self.call("settle", sound, self.plan.cost.get())
    }
    fn awake(&mut self) -> Result<(), String> {
        self.call("awake", &[], self.plan.awake).map(|_| ())
    }
}

const WORD: usize = 13 * BLOCK; // about 0.4 s
const GAP: usize = 2 * BLOCK; // the end of a word is silent

fn name(i: usize) -> String {
    let (a, b) = (b"bdfgklmnprstvz"[i % 14] as char, ["ab", "ek", "im", "ot", "ul"][i / 14 % 5]);
    format!("{a}{b}{}", ["", "o", "a"][i / 70])
}

fn words(sound: &[f32]) -> String {
    let ids: Vec<usize> =
        sound.iter().step_by(32).map(|&x| (x * 1000.0).round() as usize).collect();
    let new =
        |(i, &id): (usize, &usize)| (id > 0 && (i == 0 || ids[i - 1] != id)).then(|| name(id - 1));
    ids.iter().enumerate().filter_map(new).collect::<Vec<_>>().join(" ")
}

/// Sound with the detector's value for each block.
#[derive(Clone, Default)]
struct Talk(Vec<(Vec<f32>, f32)>);

impl Talk {
    /// `count` words, beginning with this one.
    fn say(mut self, first: usize, count: usize) -> Talk {
        for i in first..first + count {
            let loud = |k: usize| if k < WORD - GAP { (i + 1) as f32 / 1000.0 } else { 0.0 };
            let sound: Vec<f32> = (0..WORD).map(loud).collect();
            self.0.extend(sound.chunks(BLOCK).map(|b| (b.to_vec(), 0.9)));
        }
        self
    }
    fn quiet(self, blocks: usize) -> Talk {
        self.values(&vec![0.1; blocks])
    }
    fn values(mut self, speech: &[f32]) -> Talk {
        self.0.extend(speech.iter().map(|&v| (vec![0.0; BLOCK], v)));
        self
    }
}

const PAUSE: usize = 14;

struct Played {
    shown: Vec<Shown>,
    trouble: usize,
    counts: Counts,
    plan: Rc<Plan>,
}

impl Played {
    /// What was shown and how many milliseconds after the last sound.
    fn kinds(&self) -> Vec<(Show, u64)> {
        self.shown.iter().map(|s| (s.kind, (1e3 * (s.at - s.last)).round() as u64)).collect()
    }
    fn texts(&self, kind: Show) -> Vec<&str> {
        self.shown.iter().filter(|s| s.kind == kind).map(|s| s.text.as_str()).collect()
    }
    fn calls(&self, name: &str) -> Vec<f64> {
        self.plan.log.borrow().iter().filter(|c| c.0 == name).map(|c| c.1).collect()
    }
}

/// Plays sound at normal speed. `each` sees the block number before it arrives.
fn play_with(plan: Plan, rules: Rules, talk: Talk, each: impl Fn(usize, &Plan)) -> Played {
    let (clock, plan) = (Rc::new(Cell::new(0.0)), Rc::new(plan));
    let fake = Fake {
        clock: clock.clone(),
        plan: plan.clone(),
        worked: 0.0,
        calls: 0,
        draft: String::new(),
    };
    let time = clock.clone();
    let mut worker = Worker::new(fake, move || time.get());
    let mut path = Path::new(rules, 0.0);
    let (mut shown, mut trouble) = (vec![], 0);
    let mut answers = VecDeque::new();
    let (mut next, mut turns, mut now) = (0, 0, 0.0f64);
    let mut closed = false;
    loop {
        turns += 1;
        assert!(turns < 200_000, "the path never comes to rest");
        let sound = (next < talk.0.len()).then_some((next + 1) as f64 * BLOCK_S);
        let answer = answers.front().map(|a: &live::path::Answer| a.ended);
        let wake = path.wake_at(answers.is_empty());
        let Some(at) = [sound, answer, wake].into_iter().flatten().min_by(f64::total_cmp) else {
            if closed {
                break;
            }
            closed = true;
            path.close(now);
            if let Some(job) = path.job(now) {
                clock.set(now);
                worker.run(&job, |a| answers.push_back(a));
            }
            continue;
        };
        now = now.max(at);
        if sound == Some(at) {
            each(next, &plan);
            let (block, speech) = &talk.0[next];
            let stirs = *speech > 0.2;
            path.sound(block, *speech, stirs, now);
            next += 1;
        } else if answer == Some(at) {
            path.answer(answers.pop_front().unwrap());
        }
        if !closed && next == talk.0.len() && answers.is_empty() {
            closed = true;
            path.close(now);
        }
        path.time(now);
        if answers.is_empty()
            && let Some(job) = path.job(now)
        {
            clock.set(now);
            worker.run(&job, |a| answers.push_back(a));
        }
        for event in path.events.drain(..) {
            match event {
                Event::Text(s) => shown.push(s),
                Event::Trouble(_) => trouble += 1,
            }
        }
    }
    assert!(path.is_idle(), "a phrase was never finished");
    Played { shown, trouble, counts: path.counts, plan }
}

/// Without captions, as on battery.
fn sparse() -> Rules {
    Rules { captions: false, ..Rules::murmur() }
}

fn play(plan: Plan, talk: Talk) -> Played {
    play_with(plan, sparse(), talk, |_, _| {})
}

/// With captions and without: the final texts must not depend on them.
fn both() -> [Rules; 2] {
    [Rules::murmur(), sparse()]
}

/// Without showing a draft before the text that is written after the last sound.
fn patient() -> Rules {
    Rules { instant: 0, ..sparse() }
}

fn costs(seconds: f64) -> Plan {
    Plan { cost: Cell::new(seconds), ..Plan::default() }
}

fn say(count: usize) -> Talk {
    Talk::default().quiet(5).say(0, count)
}

fn all(words: std::ops::Range<usize>) -> String {
    words.map(name).collect::<Vec<_>>().join(" ")
}

// From test_murmur_live.py

#[test]
fn quick_passes_answer_soon_after_the_last_sound() {
    let p = play_with(costs(0.01), patient(), say(4).quiet(PAUSE), |_, _| {});
    let kinds = p.kinds();
    assert_eq!(kinds.iter().map(|k| k.0).collect::<Vec<_>>(), [Show::First, Show::Final]);
    // one quiet block, at most one draft in the way, and the work
    assert!((42..=52).contains(&kinds[0].1), "{kinds:?}");
    // shown when the pause is certain: it was written before
    assert_eq!(kinds[1].1, 320);
    assert_eq!(p.texts(Show::Final), [all(0..4)]);
}

#[test]
fn slow_passes_are_covered_by_the_deadline() {
    let p = play(costs(0.15), say(4).quiet(PAUSE));
    assert_eq!(p.kinds()[0], (Show::Late, 70));
    assert_eq!(p.texts(Show::Final), [all(0..4)]);
}

#[test]
fn talking_on_drops_the_early_text() {
    let p = play(costs(0.01), say(3).quiet(4).say(3, 3).quiet(PAUSE));
    assert_eq!(p.texts(Show::First), [all(0..3), all(0..6)]);
    assert_eq!(p.texts(Show::Final), [all(0..6)]);
    assert_eq!(p.counts.resumed, 1);
}

#[test]
fn a_late_text_is_put_right_as_soon_as_a_newer_pass_disagrees() {
    let counting = Plan {
        cost: Cell::new(0.12),
        text: Box::new(|sound, _| format!("heard {}", sound.len())),
        ..Plan::default()
    };
    let p = play(counting, say(4).quiet(PAUSE));
    let kinds = p.kinds();
    assert_eq!(
        kinds.iter().map(|k| k.0).collect::<Vec<_>>(),
        [Show::Late, Show::Fixed, Show::Final]
    );
    assert!(kinds[0].1 < kinds[1].1 && kinds[1].1 < kinds[2].1);
}

#[test]
fn a_late_text_that_was_right_is_not_shown_again() {
    let same =
        Plan { cost: Cell::new(0.15), text: Box::new(|_, _| "same".into()), ..Plan::default() };
    let kinds = play(same, say(4).quiet(PAUSE)).kinds();
    assert_eq!(kinds.iter().map(|k| k.0).collect::<Vec<_>>(), [Show::Late, Show::Final]);
}

#[test]
fn a_timely_text_is_never_fixed() {
    let counting = Plan { text: Box::new(|s, _| format!("heard {}", s.len())), ..Plan::default() };
    let p = play_with(counting, patient(), say(4).quiet(PAUSE), |_, _| {});
    assert!(p.texts(Show::Fixed).is_empty() && p.texts(Show::Late).is_empty());
}

// From test_corrector.py

#[test]
fn quick_early_work_waits_for_the_pause() {
    let p = play(costs(0.001), say(4).quiet(PAUSE));
    assert_eq!(p.kinds().last(), Some(&(Show::Final, 320)));
    // and it began after 6 quiet blocks
    let settle = p.calls("settle");
    assert_eq!(settle.len(), 1);
    assert!((settle[0] - (5.0 + 4.0 * 13.0 + 6.0) * BLOCK_S).abs() < 1e-9);
}

#[test]
fn talking_on_throws_the_early_work_away() {
    for rules in both() {
        let talk = say(3).quiet(7).say(3, 3).quiet(PAUSE);
        let p = play_with(costs(0.01), rules, talk, |_, _| {});
        assert_eq!(p.calls("settle").len(), 2);
        assert_eq!(p.texts(Show::Final), [all(0..6)]);
    }
}

#[test]
fn an_answer_from_before_the_person_talked_on_is_not_shown() {
    // the final text takes so long that the person talks again before it is there
    let p = play_with(costs(0.01), sparse(), say(3).quiet(8).say(3, 3).quiet(PAUSE), |i, plan| {
        plan.cost.set(if (48..52).contains(&i) { 0.3 } else { 0.01 });
    });
    assert_eq!(p.texts(Show::Final), [all(0..6)]);
    assert!(p.shown.iter().filter(|s| s.last > 2.0).all(|s| s.text == all(0..6)));
}

#[test]
fn the_draft_stays_when_the_final_text_loops_or_fails() {
    let looping = |_: &[f32], call: &str| match call {
        "settle" => "and so and so and so and so on".to_string(),
        _ => "the draft".to_string(),
    };
    for rules in both() {
        let plan = Plan { text: Box::new(looping), ..Plan::default() };
        let p = play_with(plan, rules.clone(), say(4).quiet(PAUSE), |_, _| {});
        assert_eq!(p.texts(Show::Final), ["the draft"]);
        let plan = Plan { fails: Box::new(|_, c| c == "settle"), ..Plan::default() };
        let p = play_with(plan, rules, say(4).quiet(PAUSE), |_, _| {});
        assert_eq!(p.texts(Show::Final), [all(0..4)]);
        assert_eq!(p.trouble, 4);
    }
}

#[test]
fn a_person_may_repeat_a_word() {
    let p = play(
        Plan { text: Box::new(|_, _| "no no no no".into()), ..Plan::default() },
        say(4).quiet(PAUSE),
    );
    assert_eq!(p.texts(Show::Final), ["no no no no"]);
}

// From test_draft.py

#[test]
fn long_phrases_come_out_whole() {
    for count in [10, 17, 18, 25, 36, 37, 38, 80, 180] {
        let p = play(costs(0.01), say(count).quiet(PAUSE));
        assert_eq!(p.texts(Show::Final), [all(0..count)], "{count} words");
        let kinds = p.kinds();
        let first = kinds.iter().find(|k| k.0 == Show::First).unwrap();
        assert!(first.1 <= 62, "{count} words: {} ms", first.1);
        // finished parts are never changed again
        for part in p.texts(Show::Part) {
            assert!(all(0..count).starts_with(part));
        }
        assert_eq!(p.texts(Show::Part).is_empty(), count < 36, "{count} words");
    }
}

#[test]
fn a_long_phrase_survives_failing_calls() {
    for rules in both() {
        for every in [2, 3, 5] {
            let plan = Plan { fails: Box::new(move |n, _| n % every == 0), ..Plan::default() };
            let p = play_with(plan, rules.clone(), say(80).quiet(PAUSE), |_, _| {});
            assert_eq!(p.texts(Show::Final), [all(0..80)], "every {every}. call fails");
        }
        // the part that was cut off can never be written: the draft of it stays
        let plan = Plan { fails: Box::new(|_, c| c == "settle"), ..Plan::default() };
        let p = play_with(plan, rules, say(50).quiet(PAUSE), |_, _| {});
        let text = p.texts(Show::Final)[0].to_string();
        let missing = (0..50).filter(|&i| !text.split(' ').any(|w| w == name(i))).count();
        assert!(missing <= 1, "{text}");
    }
}

// From test_live.py: tiny work

#[test]
fn tiny_work_only_when_there_was_no_other() {
    let p = play(costs(0.01), say(8).quiet(PAUSE + 60));
    let log = p.plan.log.borrow();
    for pair in log.windows(2) {
        let gap = pair[1].1 - pair[0].1;
        assert!(gap < 0.16, "{gap} s without work");
        // Only waking up, here from the start on, may come sooner
        assert!(pair[1].0 != "awake" || gap > 0.09 || pair[1].1 < 0.7, "{pair:?}");
    }
}

fn sleepy() -> Plan {
    Plan { sleeps: 0.9, waking: 0.2, ..Plan::default() }
}

#[test]
fn the_card_stays_awake_through_a_pause_of_minutes() {
    let one =
        |p: &Played| p.kinds().iter().filter(|k| k.0 != Show::Final).map(|k| k.1).max().unwrap();
    let talk = Talk::default().quiet(31 * 60 * 5).say(0, 1).quiet(PAUSE);
    let p = play(sleepy(), talk.clone());
    assert!(one(&p) <= 52, "{:?}", p.kinds());
    // without tiny work, a short word waits for the card
    let rules = Rules { awake: None, ..sparse() };
    let cold = play_with(sleepy(), rules, talk.clone(), |_, _| {});
    assert!(cold.calls("awake").is_empty());
    // to save power the card may rest after a minute: then the first sound wakes it
    let rest = Rules { awake: Some(AwakeRules { rest: 60.0, every: 0.2 }), ..sparse() };
    let p = play_with(sleepy(), rest, talk, |_, _| {});
    assert!(one(&p) <= 52, "{:?}", p.kinds());
    let log = p.calls("awake");
    assert!(log.iter().all(|&t| t < 60.5 || t > 290.0));
    // 300 times in the first minute, and steadily for 0.6 s at the start and at the first sound
    assert!(log.len() < 900, "{} times", log.len());
    assert!(log.iter().filter(|&&t| t > 290.0).count() > 100);
}

#[test]
fn a_rustle_before_the_word_wakes_the_card() {
    // The card needs three calls in a row before it is quick again
    let talk = Talk::default().quiet(31 * 100).values(&[0.3; 8]).say(0, 1).quiet(PAUSE);
    let rest = Rules { awake: Some(AwakeRules { rest: 30.0, every: 0.2 }), ..sparse() };
    let p = play_with(sleepy(), rest, talk, |_, _| {});
    let began = 100.0 * 31.0 * BLOCK_S;
    assert!(p.calls("awake").iter().any(|&t| t > began && t < began + 2.0 * BLOCK_S));
    assert!(p.kinds()[0].1 <= 52);
}

#[test]
fn tiny_work_comes_more_often_when_the_card_sleeps_early() {
    let p =
        play(Plan { sleeps: 0.08, waking: 0.03, ..Plan::default() }, Talk::default().quiet(600));
    let calls = p.calls("awake");
    let last = &calls[calls.len() - 20..];
    assert!(last.windows(2).all(|w| w[1] - w[0] < 0.08), "{last:?}");
}

// The goal, and what may get in its way

#[test]
fn every_first_text_is_in_time_whatever_the_moment() {
    // Phrases end at every place between two drafts; calls take 8 to 14 ms
    for cost in [0.008, 0.012, 0.014] {
        for blocks in 1..60 {
            let speech = vec![0.9; blocks];
            let text = Plan {
                cost: Cell::new(cost),
                text: Box::new(|_, _| "yes".into()),
                ..Plan::default()
            };
            let talk = Talk::default().quiet(3).values(&speech).quiet(PAUSE);
            let p = play(text, talk);
            let (kind, ms) = p.kinds()[0];
            assert!(kind == Show::First && ms <= 61, "{blocks} blocks, {cost}: {kind:?} {ms}");
        }
    }
}

#[test]
fn a_fading_voice_gets_a_draft_before_the_end() {
    let p = play(costs(0.01), say(4).values(&[0.6, 0.1]).quiet(PAUSE));
    let fade = (5 + 4 * 13 + 1) as f64 * BLOCK_S;
    assert!(p.calls("ahead").iter().any(|&t| (t - fade).abs() < 0.011));
}

#[test]
fn a_fresh_draft_is_shown_at_once_and_then_checked() {
    let talk = || say(4).values(&[0.6]).quiet(PAUSE);
    let kinds = |p: &Played| p.kinds().iter().map(|k| k.0).collect::<Vec<_>>();
    let p = play(costs(0.01), talk());
    assert_eq!(p.kinds()[0], (Show::First, 32));
    assert_eq!(kinds(&p), [Show::First, Show::Final]); // it was right
    assert_eq!(p.calls("first").len(), 1);
    // a wrong one is put right as soon as the whole phrase is written
    let hasty = |sound: &[f32], call: &str| match call {
        "ahead" => format!("{} what", words(sound)),
        _ => words(sound),
    };
    let p = play(Plan { text: Box::new(hasty), ..Plan::default() }, talk());
    assert_eq!(kinds(&p), [Show::First, Show::Fixed, Show::Final]);
    assert!(p.kinds()[1].1 <= 52, "{:?}", p.kinds());
    assert_eq!(p.texts(Show::Fixed), [all(0..4)]);
    // one that misses more of the end is not shown
    let slow = Plan { cost: Cell::new(0.12), ..Plan::default() };
    assert!(play(slow, say(4).quiet(PAUSE)).kinds()[0].1 > 32);
}

#[test]
fn a_first_text_can_wait_a_block_longer_and_hear_more_quiet() {
    let later = Rules { first: 2, deadline: 0.09, ..patient() };
    let p = play_with(costs(0.01), later, say(4).quiet(PAUSE), |_, _| {});
    assert_eq!(p.kinds()[0], (Show::First, 74));
    let padded = Rules { pad: 5, ..patient() };
    let p = play_with(costs(0.01), padded, say(4).quiet(PAUSE), |_, _| {});
    let log = p.plan.log.borrow();
    let heard = |name: &str| log.iter().find(|c| c.0 == name).unwrap().2;
    assert_eq!(heard("first"), heard("settle")); // both hear 6 quiet blocks
    assert_eq!(p.texts(Show::First), [all(0..4)]);
}

#[test]
fn two_phrases_close_together() {
    let p = play(costs(0.01), say(3).quiet(11).say(3, 3).quiet(PAUSE));
    assert_eq!(p.texts(Show::Final), [all(0..3), all(3..6)]);
    assert!(p.kinds().iter().all(|k| k.0 == Show::Final || k.1 <= 52));
    // Even when the first one is slow to finish, the texts come in order
    let p = play_with(costs(0.01), sparse(), say(3).quiet(11).say(3, 3).quiet(PAUSE), |i, plan| {
        plan.cost.set(if (49..55).contains(&i) { 0.8 } else { 0.01 });
    });
    assert_eq!(p.texts(Show::Final), [all(0..3), all(3..6)]);
}

#[test]
fn noise_without_words_shows_nothing() {
    for rules in both() {
        let blank = Plan { text: Box::new(|_, _| "  ".into()), ..Plan::default() };
        let p = play_with(blank, rules.clone(), say(4).quiet(PAUSE), |_, _| {});
        assert!(p.shown.is_empty());
        // A text that turns out to be nothing is taken back
        let text = |_: &[f32], c: &str| if c == "settle" { String::new() } else { "hm".into() };
        let plan = Plan { text: Box::new(text), ..Plan::default() };
        let p = play_with(plan, rules, say(4).quiet(PAUSE), |_, _| {});
        assert_eq!(p.texts(Show::Final), [""]);
    }
}

#[test]
fn a_caption_that_was_nothing_does_not_stay() {
    // The first drafts of a cough have a word, the later ones and all other texts have none
    let cough = |sound: &[f32], call: &str| {
        if call == "ahead" && sound.len() < 20 * BLOCK { "hm".to_string() } else { String::new() }
    };
    let plan = || Plan { text: Box::new(cough), ..Plan::default() };
    let p = play_with(plan(), Rules::murmur(), say(4).quiet(PAUSE), |_, _| {});
    let captions = p.texts(Show::Caption);
    assert!(captions[0] == "hm" && captions.last() == Some(&""), "{captions:?}");
    assert_eq!(p.shown.last().map(|s| (s.kind, s.text.as_str())), Some((Show::Final, "")));
    // The person stops the program while the word stands there
    let p = play_with(plan(), Rules::murmur(), say(1), |_, _| {});
    assert_eq!(p.texts(Show::Caption).last(), Some(&"hm"));
    assert_eq!(p.shown.last().map(|s| (s.kind, s.text.as_str())), Some((Show::Final, "")));
}

#[test]
fn a_failing_first_call_is_tried_again() {
    let done = Rc::new(Cell::new(false));
    let once = move |_: usize, call: &str| call == "first" && !done.replace(true);
    let p = play(Plan { fails: Box::new(once), ..Plan::default() }, say(4).quiet(PAUSE));
    assert_eq!(p.trouble, 1);
    assert!(p.kinds()[0].1 <= 62, "{:?}", p.kinds());
    assert_eq!(p.texts(Show::Final), [all(0..4)]);
}

#[test]
fn an_engine_that_hangs_for_a_while_loses_nothing() {
    // One call takes 40 s while the person goes on talking without a pause
    for rules in both() {
        let p = play_with(costs(0.01), rules, say(150).quiet(PAUSE), |i, plan| {
            plan.cost.set(if (100..110).contains(&i) { 40.0 } else { 0.01 });
        });
        assert_eq!(p.texts(Show::Final), [all(0..150)]);
    }
}

#[test]
fn a_text_in_a_hurry_is_checked_after_it_is_shown() {
    let text = |sound: &[f32], call: &str| match call {
        "first" => format!("{} maybe", words(sound)),
        _ => words(sound),
    };
    let plan =
        Plan { cost: Cell::new(0.03), unchecked: true, text: Box::new(text), ..Plan::default() };
    let p = play_with(plan, Rules { deadline: 0.06, ..sparse() }, say(4).quiet(PAUSE), |_, _| {});
    let kinds: Vec<Show> = p.kinds().iter().map(|k| k.0).collect();
    assert_eq!(kinds, [Show::First, Show::Fixed, Show::Final]);
    assert_eq!(p.texts(Show::Final), [all(0..4)]);
}

#[test]
fn stopping_in_the_middle_of_a_phrase_writes_it() {
    for rules in both() {
        let play = |talk| play_with(costs(0.01), rules.clone(), talk, |_, _| {});
        assert_eq!(play(say(4)).texts(Show::Final), [all(0..4)]);
        assert_eq!(play(say(4).quiet(3)).texts(Show::Final), [all(0..4)]);
        assert!(play(Talk::default()).shown.is_empty());
    }
}

// Other engines, each with its own rule. From test_early.py: values in the middle continue a
// pause but do not start one

#[test]
fn an_engine_that_needs_the_pause_gets_it() {
    let p = play_with(costs(0.2), Rules::pause(), say(4).quiet(PAUSE), |_, _| {});
    assert_eq!(p.kinds(), [(Show::Final, 520)]);
    assert_eq!(p.plan.log.borrow().len(), 1);
}

#[test]
fn middle_values_continue_a_pause_but_do_not_start_one() {
    // The pause begins at the first value under 0.35
    let p = play_with(
        costs(0.2),
        Rules::pause(),
        say(4).values(&[0.4, 0.3]).values(&[0.4; 13]),
        |_, _| {},
    );
    assert_eq!(p.kinds(), [(Show::Final, 520)]);
    let last = (5 + 4 * 13 + 1) as f64 * BLOCK_S;
    assert!((p.shown[0].last - last).abs() < 1e-9);
    // 0.5 ends a pause
    let p = play_with(
        costs(0.2),
        Rules::pause(),
        say(4).quiet(9).values(&[0.5]).quiet(PAUSE),
        |_, _| {},
    );
    assert_eq!(p.shown.len(), 1);
}

#[test]
fn the_old_python_rules_accept_a_draft_of_the_fading_voice() {
    let p = play_with(costs(0.02), Rules::python(), say(4).values(&[0.6]).quiet(PAUSE), |_, _| {});
    assert_eq!(p.kinds()[0], (Show::First, 32));
    assert!(p.calls("first").is_empty() && p.calls("awake").is_empty());
    // It is still being written when the voice stops
    let p = play_with(costs(0.05), Rules::python(), say(4).values(&[0.6]).quiet(PAUSE), |_, _| {});
    assert_eq!(p.kinds()[0].0, Show::First);
    assert!(p.kinds()[0].1 <= 95 && p.calls("first").is_empty());
}

/// Talk nobody chose: phrases of any length, pauses of any length, and calls of any length.
fn chance(seed: u64) -> impl FnMut(u64) -> u64 {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) + 1;
    move |below| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) % below
    }
}

/// The engine makes no mistakes here, so every text on the screen must be right as far as it
/// goes, and no text may take away words that were shown before.
fn check_texts(p: &Played, count: usize) {
    assert_eq!(p.texts(Show::Final).join(" "), all(0..count));
    let mut before: Option<&Shown> = None;
    for s in &p.shown {
        let from = (0..count).find(|&i| s.text.split(' ').next() == Some(&name(i)[..])).unwrap();
        assert_eq!(s.text, all(from..from + s.text.split(' ').count()), "{s:?}");
        if let Some(b) = before.filter(|b| b.phrase == s.phrase) {
            assert!(s.text.starts_with(&b.text), "{b:?} then {s:?}");
        }
        before = Some(s);
    }
}

/// The most time from the last sound before a pause to a text that heard it all.
fn slowest_caption(p: &Played) -> u64 {
    let ends = p.shown.iter().filter(|s| s.kind == Show::First);
    let time = |end: &Shown| {
        let whole = |s: &&Shown| s.phrase == end.phrase && s.to == end.to;
        let first = p.shown.iter().find(whole).unwrap();
        (1e3 * (first.at - end.last)).round() as u64
    };
    ends.map(time).max().unwrap()
}

#[test]
fn a_caption_has_the_whole_text_before_the_pause_is_noticed() {
    for cost in [0.008, 0.012, 0.015] {
        for blocks in 1..60 {
            let talk = Talk::default().quiet(3).values(&vec![0.9; blocks]).quiet(PAUSE);
            let yes = Plan {
                cost: Cell::new(cost),
                text: Box::new(|_, _| "yes".into()),
                ..Plan::default()
            };
            let p = play_with(yes, Rules::murmur(), talk, |_, _| {});
            let slowest = slowest_caption(&p);
            assert!(slowest as f64 <= 2e3 * cost, "{blocks} blocks, {cost}: {slowest} ms");
        }
    }
    let p = play_with(costs(0.01), Rules::murmur(), say(6).quiet(PAUSE), |_, _| {});
    assert_eq!(slowest_caption(&p), 10);
    // the words come one after the other, and nothing is written while nobody talks
    let captions = p.texts(Show::Caption);
    assert!(captions.iter().any(|t| *t == all(0..3)) && captions.last() == Some(&&*all(0..6)));
    assert!(p.calls("ahead").iter().all(|&t| t < (5.0 + 6.0 * 13.0 + 1.0) * BLOCK_S));
}

#[test]
fn captions_do_not_make_the_first_text_late() {
    for cost in [0.03, 0.05, 0.08, 0.15] {
        let p = play_with(costs(cost), Rules::murmur(), say(4).quiet(PAUSE), |_, _| {});
        let first = p.shown.iter().find(|s| matches!(s.kind, Show::First | Show::Late)).unwrap();
        assert!(first.at - first.last <= 0.0705, "{cost}: {:?}", first.kind);
        assert_eq!(p.texts(Show::Final), [all(0..4)]);
    }
}

#[test]
fn a_draft_from_before_a_cut_is_not_shown_twice() {
    // The person stops just after the cut at 15 s, while the engine is slow
    let mut late = 0;
    for slow in 10..40 {
        for rules in both() {
            let p = play_with(costs(0.01), rules, say(36).quiet(PAUSE), |i, plan| {
                plan.cost.set(if i > 455 { 0.01 * f64::from(slow) } else { 0.01 });
            });
            check_texts(&p, 36);
            late += p.texts(Show::Late).len();
        }
    }
    assert!(late > 10, "{late}");
}

#[test]
fn whatever_is_said_no_word_is_lost_doubled_or_taken_back() {
    // sixty people, on a few threads: each has a clock of its own
    let mut worst = vec![];
    std::thread::scope(|s| {
        let some = |first| move || (first..=60).step_by(6).map(whatever_is_said).collect();
        let threads: Vec<_> = (1..=6).map(|first| s.spawn(some(first))).collect();
        let all = threads.into_iter().map(|t| t.join().unwrap());
        worst.extend(all.flat_map(|part: Vec<Option<[u64; 2]>>| part));
    });
    assert_eq!(worst.len(), 60);
    let hangs = worst.iter().filter(|w| w.is_none()).count();
    let most = |k: usize| worst.iter().flatten().map(|w| w[k]).max().unwrap();
    let (worst, late) = (most(0), most(1));
    assert!(hangs == 20 && worst <= 62, "{worst} ms");
    // a call may be in the way, and then its own: 13 ms at most each
    assert!(late <= 26, "{late} ms");
}

/// The slowest first text without captions and the slowest caption, in milliseconds. None for an
/// engine that sometimes takes very long.
fn whatever_is_said(seed: u64) -> Option<[u64; 2]> {
    let mut next = chance(seed);
    let (mut talk, mut word) = (Talk::default().quiet(3), 0);
    while word < 150 {
        let most = [3, 20, 60][next(3) as usize];
        let count = 1 + next(most) as usize;
        talk = talk.say(word, count);
        word += count;
        talk = match next(4) {
            0 => talk.values(&[0.6]).quiet(1 + next(9) as usize),
            1 => talk.values(&[0.1, 0.4, 0.4]),
            _ => talk.quiet(1 + next(20) as usize),
        };
    }
    // one laptop in three has an engine that sometimes takes very long
    let slow = seed.is_multiple_of(3);
    let costs: Vec<f64> = (0..4000)
        .map(|_| {
            if slow && next(60) == 0 {
                0.1 * next(40) as f64
            } else {
                0.004 + 0.001 * next(10) as f64
            }
        })
        .collect();
    let play = |rules, talk| {
        let p = play_with(Plan::default(), rules, talk, |i, plan| plan.cost.set(costs[i]));
        check_texts(&p, word);
        p
    };
    let talk = talk.quiet(PAUSE);
    let with = play(Rules::murmur(), talk.clone());
    let without = play(sparse(), talk);
    assert!(without.texts(Show::Caption).is_empty());
    let kinds = without.kinds().into_iter();
    let first = kinds.filter(|k| matches!(k.0, Show::First | Show::Late)).map(|k| k.1);
    (!slow).then(|| [first.max().unwrap(), slowest_caption(&with)])
}
