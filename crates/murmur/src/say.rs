//! What the program says. A reader that is gone, such as `more` that was closed or a program that
//! stopped reading, is no reason to end badly, as println! and eprintln! would: the work goes on, and
//! the exit code stays the right one.

use crate::end::Stop;
use live::system::Output;
use serde_json::Value;
use std::fmt::Display;
use std::io::Write;

/// A line on the standard output: what was asked for.
pub fn out(text: impl Display) {
    let mut to = Output;
    let _ = to.write_all(format!("{text}\n").as_bytes()).and_then(|()| to.flush());
}

/// A line on the standard error: everything else.
pub fn err(text: impl Display) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

/// The same without an end of the line.
pub fn err_open(text: impl Display) {
    let mut to = std::io::stderr();
    let _ = write!(to, "{text}").and_then(|()| to.flush());
}

/// A line of JSON in plain ASCII. Windows PowerShell 5.1 reads what programs write in the console's
/// old alphabet, so that any other letter would arrive as a wrong one.
pub fn json(value: &Value) -> String {
    let text = value.to_string();
    if text.is_ascii() {
        return text;
    }
    let mut out = String::with_capacity(text.len() + 32);
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            // JSON knows only 16 bits; what needs more is written as two
            c.encode_utf16(&mut [0; 2]).iter().for_each(|u| out += &format!("\\u{u:04x}"));
        }
    }
    out
}

/// A mistake in Murmur itself also ends with one of the promised numbers.
pub fn mistakes_end_with_1(as_json: bool) {
    std::panic::set_hook(Box::new(move |about| {
        let text = about.payload_as_str().unwrap_or("no reason is known");
        let place = about.location().map(|l| format!(" ({}:{})", l.file(), l.line()));
        let what = format!("a mistake in Murmur: {text}{}", place.unwrap_or_default());
        let next = "tell us: https://github.com/PranavDharanipathy/Murmur/issues";
        let stop = Stop::new(crate::end::Code::Unexpected, what, next);
        if as_json {
            out(json(&stop.json()));
        }
        err(&stop);
        crate::system::end_now(stop.code as u8);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json as value;

    #[test]
    fn json_is_plain_ascii_and_means_the_same() {
        let all =
            value!({"text": "Zo\u{eb} \u{4e2d} \u{1f600} \"a\\b\"\n", "n": 1.5, "\u{e9}": null});
        let line = json(&all);
        assert!(line.is_ascii() && !line.contains('\n'), "{line}");
        assert!(line.contains(r"Zo\u00eb \u4e2d \ud83d\ude00 "), "{line}");
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), all);
    }
}
