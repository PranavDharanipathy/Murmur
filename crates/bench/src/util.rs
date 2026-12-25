//! Small things that Python brings along: its way to write JSON, SHA-256, dates and rounding.

use serde_json::Value;
use std::fmt::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Fallible<T> = Result<T, String>;

/// Fields in the order they are written.
pub type Fields = Vec<(&'static str, Value)>;

/// JSON as Python's `json.dumps(value, sort_keys=True)` writes it.
pub fn python_json(value: &Value, ascii: bool) -> String {
    let mut out = String::new();
    write_json(value, ascii, &mut out);
    out
}

/// One line for a log, with the fields in their own order.
pub fn python_line(fields: &Fields) -> String {
    let field = |(name, value): &(&str, Value)| {
        format!("{}: {}", python_json(&Value::from(*name), false), python_json(value, false))
    };
    format!("{{{}}}", fields.iter().map(field).collect::<Vec<_>>().join(", "))
}

fn write_json(value: &Value, ascii: bool, out: &mut String) {
    match value {
        Value::String(text) => write_text(text, ascii, out),
        Value::Number(n) if n.is_f64() => *out += &python_float(n.as_f64().unwrap()),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                *out += if i > 0 { ", " } else { "" };
                write_json(item, ascii, out);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|f| f.0);
            out.push('{');
            for (i, (name, item)) in fields.into_iter().enumerate() {
                *out += if i > 0 { ", " } else { "" };
                write_text(name, ascii, out);
                *out += ": ";
                write_json(item, ascii, out);
            }
            out.push('}');
        }
        other => write!(out, "{other}").unwrap(),
    }
}

fn write_text(text: &str, ascii: bool, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => *out += "\\\"",
            '\\' => *out += "\\\\",
            '\n' => *out += "\\n",
            '\r' => *out += "\\r",
            '\t' => *out += "\\t",
            '\u{8}' => *out += "\\b",
            '\u{c}' => *out += "\\f",
            c if c < ' ' || ascii && !(' '..='~').contains(&c) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(out, "\\u{unit:04x}").unwrap();
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn python_float(x: f64) -> String {
    let text = format!("{x:e}");
    let (digits, power) = text.split_once('e').unwrap();
    let power: i32 = power.parse().unwrap();
    if x == 0.0 || (0..16).contains(&power) {
        return format!("{x:?}");
    }
    if (-4..0).contains(&power) {
        return format!("{x}");
    }
    let sign = if power < 0 { '-' } else { '+' };
    format!("{digits}e{sign}{:02}", power.abs())
}

/// Rounds as Python's `round` does.
pub fn round(x: f64, digits: usize) -> f64 {
    format!("{x:.digits$}").parse().unwrap()
}

pub fn sha256(data: &[u8]) -> String {
    // The constants are the first 32 bits behind the point of cube and square roots of primes.
    let is_prime = |n: &u64| (2..*n).take_while(|d| d * d <= *n).all(|d| !n.is_multiple_of(d));
    let primes: Vec<u64> = (2..).filter(is_prime).take(64).collect();
    let k: Vec<u32> = primes.iter().map(|&p| root(p, 3)).collect();
    let mut state: Vec<u32> = primes[..8].iter().map(|&p| root(p, 2)).collect();
    let mut data = data.to_vec();
    let bits = data.len() as u64 * 8;
    data.push(0x80);
    data.resize((data.len() + 8).next_multiple_of(64) - 8, 0);
    data.extend(bits.to_be_bytes());
    for block in data.as_chunks::<64>().0 {
        let mut w: Vec<u32> =
            block.as_chunks::<4>().0.iter().map(|b| u32::from_be_bytes(*b)).collect();
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let a = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let b = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
            w.push(w[i - 16].wrapping_add(a).wrapping_add(w[i - 7]).wrapping_add(b));
        }
        let mut s = state.clone();
        for i in 0..64 {
            let turn = s[4].rotate_right(6) ^ s[4].rotate_right(11) ^ s[4].rotate_right(25);
            let pick = (s[4] & s[5]) ^ (!s[4] & s[6]);
            let one = [turn, pick, k[i], w[i]].iter().fold(s[7], |a, &b| a.wrapping_add(b));
            let turn = s[0].rotate_right(2) ^ s[0].rotate_right(13) ^ s[0].rotate_right(22);
            let most = (s[0] & s[1]) ^ (s[0] & s[2]) ^ (s[1] & s[2]);
            s.rotate_right(1);
            s[4] = s[4].wrapping_add(one);
            s[0] = one.wrapping_add(turn).wrapping_add(most);
        }
        state.iter_mut().zip(s).for_each(|(a, b)| *a = a.wrapping_add(b));
    }
    state.iter().map(|x| format!("{x:08x}")).collect()
}

/// The first 32 bits behind the point of a square or cube root.
fn root(n: u64, degree: u32) -> u32 {
    // the largest x with x^degree <= n * 2^(32 * degree)
    let (mut low, mut high) = (0u128, 1u128 << 37);
    let wanted = u128::from(n) << (32 * degree);
    while high - low > 1 {
        let middle = (low + high) / 2;
        if middle.pow(degree) <= wanted {
            low = middle;
        } else {
            high = middle;
        }
    }
    low as u32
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

/// An error as it may go into the log, which is public: short and without folder names.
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
    use serde_json::json;

    #[test]
    fn json_as_python_writes_it() {
        let value = json!({"b": [1, 2.0, 1e-5, 1e16, 0.0001, 0.62, true, null], "a": "é\n\"😀"});
        let numbers = "[1, 2.0, 1e-05, 1e+16, 0.0001, 0.62, true, null]";
        let text = "\\u00e9\\n\\\"\\ud83d\\ude00";
        assert_eq!(python_json(&value, true), format!("{{\"a\": \"{text}\", \"b\": {numbers}}}"));
        assert!(python_json(&value, false).contains("é\\n"));
        assert_eq!(python_line(&vec![("z", json!(1)), ("a", json!("x"))]), r#"{"z": 1, "a": "x"}"#);
    }

    /// Without serde_json's `float_roundtrip` some come back changed, and a plan's hash too.
    #[test]
    fn numbers_come_back_as_they_were() {
        for text in ["957107078894274.8", "7.786328329263263e-08", "9767540.930874163"] {
            let value: Value = serde_json::from_str(text).unwrap();
            assert_eq!(python_json(&value, true), text);
        }
    }

    #[test]
    fn hashes() {
        let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc"), known);
        assert_eq!(&sha256(b"")[..16], "e3b0c44298fc1c14");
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
