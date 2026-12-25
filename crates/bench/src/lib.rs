//! Times Murmur against faster-whisper on the same speech, scores the texts, and keeps the rules.

pub mod engines;
pub mod first;
pub mod load;
pub mod old;
pub mod report;
pub mod rounds;
pub mod rules;
pub mod score;
pub mod session;
pub mod sets;
pub mod stats;
pub mod util;
pub mod watch;
pub mod worker;
