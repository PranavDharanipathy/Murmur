//! What Enter means in the console. The microphone must never start by itself, so an Enter only
//! counts as a start if it came after the question, and only the first one does.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

pub struct Keys {
    /// False while the program waits for Enter to start.
    on: AtomicBool,
    pub stop: AtomicBool,
}

impl Default for Keys {
    /// Until the first question every line is ignored.
    fn default() -> Keys {
        Keys { on: AtomicBool::new(true), stop: AtomicBool::new(false) }
    }
}

impl Keys {
    /// Call this just before the question.
    pub fn ask(&self) {
        self.stop.store(false, SeqCst);
        self.on.store(false, SeqCst);
    }

    /// A line was typed. True: it answers the question. Otherwise it stops the microphone.
    pub fn typed(&self, line: &str) -> bool {
        let answers = !self.on.load(SeqCst);
        if !answers {
            self.stop.store(true, SeqCst);
        } else if line.trim().is_empty() {
            self.on.store(true, SeqCst);
        }
        answers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_enter_after_the_question_starts_the_microphone() {
        let keys = Keys::default();
        assert!(!keys.typed("") && !keys.typed("")); // typed while the model is loaded
        keys.ask();
        assert!(!keys.stop.load(SeqCst));
        assert!(keys.typed("what") && keys.typed(""));
        assert!(!keys.stop.load(SeqCst));
        // the second Enter of a pair stops, and the next ones do not start it again
        assert!(!keys.typed("") && !keys.typed(""));
        assert!(keys.stop.load(SeqCst));
        keys.ask();
        assert!(keys.typed("q"));
    }
}
