//! Keeps the graphics card from falling asleep. Some seconds without work, and its memory slows
//! down from 9000 to 405 MHz; the next phrase then takes 150 to 210 ms instead of 20.
//!
//! While the program listens, tiny work is done whenever nothing else was done for `every`
//! seconds. That alone is not enough: now and then the card falls asleep all the same. So the
//! first sound after a quiet moment, and the start of every phrase, are followed by tiny work
//! without breaks for `WAKING` seconds, and the card wakes up while the person still talks.
//! How long tiny work takes does not tell whether the card is awake: it is quick in either case.
//! After `rest` seconds without any sound the work stops, to save power.

#[derive(Clone, Copy, Debug)]
pub struct AwakeRules {
    pub every: f64,
    pub rest: f64,
}

impl Default for AwakeRules {
    fn default() -> AwakeRules {
        AwakeRules { every: 0.1, rest: f64::INFINITY }
    }
}

/// Never more often than this, however slow the card seems.
const LEAST: f64 = 0.05;
/// How long a first sound keeps the card busy. 0.3 s were not always enough to wake it.
const WAKING: f64 = 0.6;
/// A sound after this many seconds without any is a first one.
const QUIET: f64 = 1.0;
/// After this many quick ones in a row it is tried less often again.
const CALM: usize = 300;

pub struct Awake {
    rules: AwakeRules,
    /// Like the rule, but shorter once the card was seen falling asleep in between.
    pub every: f64,
    worked: f64,
    stirred: f64,
    /// Waking up until then.
    waking: Option<f64>,
    /// The quickest tiny work so far, in seconds.
    quickest: f64,
    /// Whether the last tiny work was slow, and how many were quick since.
    slow: bool,
    calm: usize,
}

impl Awake {
    pub fn new(rules: AwakeRules, now: f64) -> Awake {
        let waking = Some(now + WAKING); // the card slept until now
        let quickest = f64::INFINITY;
        Awake {
            rules,
            every: rules.every,
            worked: now,
            stirred: now,
            waking,
            quickest,
            slow: false,
            calm: 0,
        }
    }

    /// Something can be heard.
    pub fn stirred(&mut self, now: f64) {
        if now - self.stirred > QUIET {
            self.wake(now);
        }
        self.stirred = now;
    }

    /// Someone begins to talk, perhaps after minutes of other noise.
    pub fn wake(&mut self, now: f64) {
        self.waking = self.waking.or(Some(now + WAKING));
        self.stirred = now;
    }

    /// When the next tiny work is due. None: the card may sleep.
    pub fn due(&self) -> Option<f64> {
        if self.waking.is_some() {
            return Some(self.worked);
        }
        let due = self.worked + self.every;
        (due - self.stirred <= self.rules.rest).then_some(due)
    }

    /// The engine worked until `now`, `tiny` if only to stay awake.
    pub fn worked(&mut self, tiny: bool, spent: f64, now: f64) {
        self.worked = now;
        if self.waking.is_some_and(|end| now >= end) {
            self.waking = None;
        }
        if !tiny {
            return;
        }
        self.quickest = self.quickest.min(spent);
        let slow = spent > 2.0 * self.quickest + 0.001;
        if slow {
            // Once may be a busy computer. A card that falls asleep in between is slow every time
            if self.waking.is_none() && self.slow {
                self.every = (self.every * 0.7).max(LEAST.min(self.rules.every));
            }
            (self.slow, self.calm) = (self.waking.is_none(), 0);
            return;
        }
        (self.slow, self.calm) = (false, self.calm + 1);
        if self.calm == CALM {
            (self.every, self.calm) = ((self.every / 0.7).min(self.rules.every), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_sound_is_followed_by_steady_work() {
        let mut awake = Awake::new(AwakeRules::default(), 0.0);
        // tiny work of 2 ms until then, and how much of it there was
        let until = |awake: &mut Awake, from: f64, to: f64| {
            let (mut now, mut count) = (from, 0);
            while let Some(due) = awake.due().filter(|&due| due < to) {
                now = due.max(now) + 0.002;
                awake.worked(true, 0.002, now);
                count += 1;
            }
            count
        };
        assert!(until(&mut awake, 0.0, 1.0) > 250, "the card slept until now");
        assert!(until(&mut awake, 1.0, 10.0) < 100);
        awake.stirred(10.0);
        assert!(until(&mut awake, 10.0, 10.6) > 250, "quick work is no reason to stop");
        // sound that goes on is nothing new, a phrase that begins is
        for i in 0..30 {
            awake.stirred(10.6 + f64::from(i) * 0.1);
        }
        assert!(until(&mut awake, 13.6, 14.6) < 15);
        awake.wake(14.6);
        assert!(until(&mut awake, 14.6, 15.2) > 250);
    }

    #[test]
    fn a_busy_computer_is_not_taken_for_a_sleeping_card() {
        let mut awake = Awake::new(AwakeRules { every: 0.2, rest: f64::INFINITY }, 0.0);
        let mut now = 0.0;
        let mut tiny = |awake: &mut Awake, spent: f64| {
            now = awake.due().unwrap() + spent;
            awake.worked(true, spent, now);
            awake.every
        };
        // for an hour, every tenth one is held up
        for i in 0..18_000 {
            assert_eq!(tiny(&mut awake, if i % 10 == 9 { 0.03 } else { 0.002 }), 0.2);
        }
        for _ in 0..20 {
            tiny(&mut awake, 0.03);
        }
        assert_eq!(awake.every, LEAST);
        for _ in 0..5 * CALM {
            tiny(&mut awake, 0.002);
        }
        assert_eq!(awake.every, 0.2);
    }
}
