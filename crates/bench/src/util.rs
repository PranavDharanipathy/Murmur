//! Reading result files, dates, rounding, and errors that may be shown.

use serde_json::Value;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Fallible<T> = Result<T, String>;

/// Rounds the exact value, so that 2.675 becomes 2.67, as in Python.
pub fn round(x: f64, digits: usize) -> f64 {
    format!("{x:.digits$}").parse().unwrap()
}

/// Date and time in UTC, such as 2026-01-31T12:00:00+00:00.
pub fn now(milliseconds: bool) -> String {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let part = if milliseconds { format!(".{:03}", t.subsec_millis()) } else { String::new() };
    let (days, s) = (t.as_secs() / 86400, t.as_secs() % 86400);
    format!("{}T{:02}:{:02}:{:02}{part}+00:00", date(days), s / 3600, s / 60 % 60, s % 60)
}

fn date(mut days: u64) -> String {
    let leap = |y: u64| y.is_multiple_of(4) && !y.is_multiple_of(100) || y.is_multiple_of(400);
    let mut year = 1970;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    for length in [31, 28 + u64::from(leap(year)), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!("{year}-{month:02}-{:02}", days + 1)
}

/// An error as it may stand in a published result: short and without folder names.
pub fn clean(error: &str) -> String {
    let word = |w: &str| {
        let is_path = w.contains('\\') || w.contains(":/") || w.matches('/').count() > 1;
        if is_path { "(path)" } else { w }.to_string()
    };
    let line = error.trim().lines().last().unwrap_or("no message");
    line.split_whitespace().map(word).collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

pub fn read_lines(path: &Path) -> Fallible<Vec<Value>> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lines = text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty());
    let read = |(i, line): (usize, &str)| {
        let error = |e| format!("{} line {}: {e}", path.display(), i + 1);
        serde_json::from_str(line).map_err(error)
    };
    lines.map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without serde_json's `float_roundtrip` some come back changed.
    #[test]
    fn numbers_come_back_as_they_were() {
        for text in ["957107078894274.8", "7.786328329263263e-8", "9767540.930874163"] {
            let value: Value = serde_json::from_str(text).unwrap();
            assert_eq!(value.to_string(), text);
        }
    }

    #[test]
    fn dates_and_rounding() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(19_782), "2024-02-29");
        assert_eq!(date(20_818), "2026-12-31");
        assert_eq!((round(0.125, 2), round(2.675, 2), round(-1.04, 1)), (0.12, 2.67, -1.0));
    }

    #[test]
    fn errors_lose_their_folders() {
        let error = "Traceback\nFileNotFoundError: C:\\some\\where\\x.bin is gone";
        assert_eq!(clean(error), "FileNotFoundError: (path) is gone");
        assert_eq!(clean(""), "no message");
    }
}
