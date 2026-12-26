//! Texts in a console. A phrase is rewritten in place until it is final; then it stays, with a
//! note how soon its text was there.

use crate::path::{Show, Shown};

struct Line {
    phrase: u64,
    text: String,
    /// The end of the last sound this text is for, and how soon after it the first text came.
    to: usize,
    milliseconds: f64,
}

/// Rows of a phrase that is not final. More could not be erased once they scrolled away.
const ROWS: usize = 6;

#[derive(Default)]
pub struct Screen {
    open: Vec<Line>,
    /// Rows that are rewritten next time.
    rows: usize,
}

impl Screen {
    /// What to print for a text, in a console of this width.
    pub fn text(&mut self, new: &Shown, width: usize) -> String {
        // A caption that did not change needs no drawing, only the newer time
        if new.kind == Show::Caption
            && let Some(line) = self.open.iter_mut().find(|l| l.phrase == new.phrase)
            && line.text == new.text
        {
            (line.to, line.milliseconds) = (new.to, 1e3 * (new.at - new.last));
            return String::new();
        }
        let mut out = self.erase();
        let milliseconds = 1e3 * (new.at - new.last);
        match self.open.iter_mut().find(|l| l.phrase == new.phrase) {
            Some(line) => {
                line.text.clone_from(&new.text);
                if line.to != new.to {
                    (line.to, line.milliseconds) = (new.to, milliseconds);
                }
            }
            None => {
                let (phrase, text, to) = (new.phrase, new.text.clone(), new.to);
                self.open.push(Line { phrase, text, to, milliseconds });
            }
        }
        if new.kind == Show::Final {
            let is_done = |l: &mut Line| l.phrase == new.phrase;
            for line in self.open.extract_if(.., is_done).filter(|l| !l.text.is_empty()) {
                let note = format!("{:.0} ms after you stopped", line.milliseconds);
                out += &format!("{}\r\n\x1b[90m{note}\x1b[0m\r\n\r\n", line.text);
            }
        }
        out + &self.draw(width)
    }

    /// What to print for a message that is not a text.
    pub fn note(&mut self, note: &str, width: usize) -> String {
        format!("{}\x1b[90m{note}\x1b[0m\r\n{}", self.erase(), self.draw(width))
    }

    fn erase(&mut self) -> String {
        match std::mem::take(&mut self.rows) {
            0 => String::new(),
            1 => "\r\x1b[J".into(),
            rows => format!("\r\x1b[{}A\x1b[J", rows - 1),
        }
    }

    fn draw(&mut self, width: usize) -> String {
        let mut lines = vec![];
        for line in &self.open {
            let count = line.text.chars().count();
            let most = ROWS * width - 4;
            let end: String = line.text.chars().skip(count.saturating_sub(most)).collect();
            let text = if count > most { format!("... {end}") } else { end };
            self.rows += text.chars().count().div_ceil(width).max(1);
            lines.push(text);
        }
        lines.join("\r\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A console that knows only what is used here.
    struct Console {
        rows: Vec<String>,
        row: usize,
        width: usize,
    }

    impl Console {
        fn new(width: usize) -> Console {
            Console { rows: vec![String::new()], row: 0, width }
        }
        fn print(&mut self, text: &str) {
            let mut chars = text.chars();
            let mut col = self.rows[self.row].chars().count();
            while let Some(c) = chars.next() {
                match c {
                    '\r' => col = 0,
                    '\n' => {
                        self.row += 1;
                        self.rows.push(String::new());
                    }
                    '\x1b' => {
                        let mut code = String::new();
                        while !code.ends_with(char::is_alphabetic) {
                            code.extend(chars.next().filter(|&c| c != '['));
                        }
                        match code.as_bytes().last() {
                            Some(b'A') => {
                                self.row -= code[..code.len() - 1].parse::<usize>().unwrap()
                            }
                            Some(b'J') => {
                                assert_eq!(col, 0);
                                self.rows.truncate(self.row);
                                self.rows.push(String::new());
                            }
                            _ => {}
                        }
                    }
                    _ => {
                        if col == self.width {
                            self.row += 1;
                            self.rows.push(String::new());
                            col = 0;
                        }
                        self.rows[self.row].push(c);
                        col += 1;
                    }
                }
            }
        }
        fn text(&self) -> String {
            self.rows.join("|")
        }
    }

    fn shown(phrase: u64, kind: Show, text: &str, to: usize, at: f64) -> Shown {
        Shown { kind, phrase, text: text.into(), at, last: 1.0, from: 0, to, rested: 0.0 }
    }

    #[test]
    fn a_phrase_is_rewritten_until_it_is_final() {
        let (mut screen, mut console) = (Screen::default(), Console::new(10));
        let mut show = |new: Shown| {
            console.print(&screen.text(&new, 10));
            console.text()
        };
        assert_eq!(show(shown(1, Show::First, "one two three", 5, 1.04)), "one two th|ree");
        assert_eq!(show(shown(1, Show::First, "one", 9, 1.05)), "one");
        assert_eq!(show(shown(2, Show::First, "exactly 10", 20, 1.03)), "one|exactly 10");
        let text = show(shown(1, Show::Final, "one two", 9, 1.32));
        assert_eq!(text, "one two|50 ms afte|r you stop|ped||exactly 10");
        // a phrase that turns out to be nothing leaves nothing
        let text = show(shown(2, Show::Final, "", 20, 1.32));
        assert!(text.ends_with("||"), "{text}");
    }

    #[test]
    fn a_caption_is_drawn_only_when_it_changes() {
        let (mut screen, mut console) = (Screen::default(), Console::new(20));
        console.print(&screen.text(&shown(1, Show::Caption, "one", 5, 1.01), 20));
        assert_eq!(console.text(), "one");
        assert_eq!(screen.text(&shown(1, Show::Caption, "one", 9, 1.02), 20), "");
        console.print(&screen.text(&shown(1, Show::Caption, "one two", 12, 1.03), 20));
        assert_eq!(console.text(), "one two");
        // it was nothing after all
        console.print(&screen.text(&shown(1, Show::Caption, "", 14, 1.04), 20));
        assert_eq!(console.text(), "");
        // the note has the time of the caption that heard the end, though it was not drawn
        console.print(&screen.text(&shown(1, Show::Caption, "one", 16, 1.05), 20));
        assert_eq!(screen.text(&shown(1, Show::Caption, "one", 18, 1.007), 20), "");
        console.print(&screen.text(&shown(1, Show::Final, "one", 18, 1.32), 20));
        assert!(console.text().starts_with("one|7 ms after"), "{}", console.text());
    }

    #[test]
    fn a_very_long_phrase_shows_its_end() {
        let (mut screen, mut console) = (Screen::default(), Console::new(20));
        for n in [10, 40, 60, 20] {
            let text = "word ".repeat(n) + "end";
            console.print(&screen.text(&shown(1, Show::First, &text, n, 1.0), 20));
            assert!(console.rows.len() <= ROWS && console.text().replace('|', "").ends_with("end"));
        }
        console.print(&screen.note("a note", 20));
        assert!(console.text().starts_with("a note|word"), "{}", console.text());
    }
}
