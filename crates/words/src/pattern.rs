//! Small regular expressions with the meaning they have in Python's `re`.
//!
//! The rules in this crate come from Python and use look-behind and back references. Keeping the
//! patterns letter for letter is the safest way to keep their results, so this reads just the
//! syntax they use. Only single characters can be repeated; groups can only be optional.

use std::borrow::Cow;

use crate::unicode::{is_digit, is_space, is_word};

/// Start and end of the whole match, then of each group, in bytes.
pub type Spans = [Option<(usize, usize)>; 5];

#[derive(Default)]
struct Set {
    ascii: u128,
    others: Vec<char>,
    word: bool,
    space: bool,
    digit: bool,
    not: bool,
}

impl Set {
    fn add(&mut self, from: char, to: char) {
        for c in from..=to {
            if c.is_ascii() { self.ascii |= 1 << c as u32 } else { self.others.push(c) }
        }
    }

    fn add_class(&mut self, class: char) {
        let test = match class {
            'w' => is_word,
            's' => is_space,
            'd' => is_digit,
            _ => return self.add(class, class),
        };
        (0..128u8).filter(|&b| test(b as char)).for_each(|b| self.ascii |= 1 << b);
        match class {
            'w' => self.word = true,
            's' => self.space = true,
            _ => self.digit = true,
        }
    }

    fn has(&self, c: char) -> bool {
        if c.is_ascii() {
            return (self.ascii >> c as u32 & 1 == 1) != self.not;
        }
        let listed = self.others.contains(&c)
            || self.word && is_word(c)
            || self.space && is_space(c)
            || self.digit && is_digit(c);
        listed != self.not
    }
}

enum Node {
    One(Set),
    Repeat { set: Set, min: usize, max: usize, lazy: bool },
    Group { slot: Option<usize>, ways: Vec<Vec<Node>>, optional: bool },
    Look { ways: Vec<Vec<Node>>, behind: bool, not: bool },
    Same(usize),
    Start,
    End,
    Edge,
}

pub struct Pattern {
    ways: Vec<Vec<Node>>,
    /// ASCII characters a match can start with, to skip most places quickly.
    first: u128,
    at_start: bool,
}

struct Reader<'a> {
    rest: std::iter::Peekable<std::str::Chars<'a>>,
    groups: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> char {
        self.rest.next().expect("pattern ends too early")
    }

    fn eat(&mut self, c: char) -> bool {
        self.rest.next_if_eq(&c).is_some()
    }

    fn ways(&mut self) -> Vec<Vec<Node>> {
        let mut ways = vec![vec![]];
        while let Some(&c) = self.rest.peek() {
            match c {
                ')' => break,
                '|' => {
                    self.next();
                    ways.push(vec![]);
                }
                _ => {
                    let node = self.node();
                    ways.last_mut().unwrap().push(node);
                }
            }
        }
        ways
    }

    fn node(&mut self) -> Node {
        let mut set = Set::default();
        match self.next() {
            '^' => return Node::Start,
            '$' => return Node::End,
            '(' => return self.group(),
            '[' => self.set(&mut set),
            '.' => {
                set.add('\n', '\n');
                set.not = true;
            }
            '\\' => match self.next() {
                'b' => return Node::Edge,
                c if c.is_ascii_digit() => {
                    return Node::Same(c as usize - '0' as usize);
                }
                c => set.add_class(c),
            },
            c @ ('*' | '+' | '?' | '{') => panic!("{c} after something that can't be repeated"),
            c => set.add(c, c),
        }
        let (min, max) = match self.rest.peek() {
            Some('*') => (0, usize::MAX),
            Some('+') => (1, usize::MAX),
            Some('?') => (0, 1),
            Some('{') => {
                self.next();
                let mut number = || {
                    let n = self.next().to_digit(10).expect("one digit") as usize;
                    self.next();
                    n
                };
                let limits = (number(), number());
                return Node::Repeat { set, min: limits.0, max: limits.1, lazy: false };
            }
            _ => return Node::One(set),
        };
        self.next();
        Node::Repeat { set, min, max, lazy: self.eat('?') }
    }

    fn group(&mut self) -> Node {
        let mut slot = None;
        let mut look = None;
        if self.eat('?') {
            match (self.next(), self.rest.peek()) {
                (':', _) => {}
                ('<', _) => look = Some((true, self.next() == '!')),
                (c, _) => look = Some((false, c == '!')),
            }
        } else {
            self.groups += 1;
            slot = Some(self.groups);
        }
        let ways = self.ways();
        self.next();
        match look {
            Some((behind, not)) => Node::Look { ways, behind, not },
            None => Node::Group { slot, ways, optional: self.eat('?') },
        }
    }

    fn set(&mut self, set: &mut Set) {
        set.not = self.eat('^');
        loop {
            match self.next() {
                ']' => return,
                '\\' => {
                    let c = self.next();
                    set.add_class(c);
                }
                c if self.eat('-') => match self.next() {
                    // a dash at the end stands for itself
                    ']' => {
                        set.add(c, c);
                        return set.add('-', '-');
                    }
                    to => set.add(c, to),
                },
                c => set.add(c, c),
            }
        }
    }
}

/// Adds the characters these nodes can start with; false if they can match nothing.
fn first(nodes: &[Node], out: &mut u128) -> bool {
    for node in nodes {
        match node {
            Node::One(set) | Node::Repeat { set, .. } => {
                *out |= if set.not { !set.ascii } else { set.ascii };
                if !matches!(node, Node::Repeat { min: 0, .. }) {
                    return true;
                }
            }
            Node::Group { ways, optional, .. } => {
                let mut sure = !optional;
                for way in ways {
                    sure &= first(way, out);
                }
                if sure {
                    return true;
                }
            }
            Node::Same(_) => *out = !0,
            _ => {}
        }
    }
    false
}

type Then<'a> = &'a mut dyn FnMut(usize, &mut Spans) -> bool;

/// Matches the nodes at a place, and then what `then` checks.
fn go(nodes: &[Node], text: &str, at: usize, spans: &mut Spans, then: Then) -> bool {
    let Some((node, rest)) = nodes.split_first() else { return then(at, spans) };
    let here = |at: usize| text[at..].chars().next();
    match node {
        Node::One(set) => match here(at) {
            Some(c) if set.has(c) => go(rest, text, at + c.len_utf8(), spans, then),
            _ => false,
        },
        Node::Repeat { set, min, max, lazy } => {
            let mut ends = vec![at];
            let mut end = at;
            while ends.len() <= *max {
                match here(end) {
                    Some(c) if set.has(c) => end += c.len_utf8(),
                    _ => break,
                }
                ends.push(end);
            }
            let Some(ends) = ends.get(*min..) else { return false };
            let mut try_at = |&end: &usize| go(rest, text, end, spans, then);
            if *lazy { ends.iter().any(try_at) } else { ends.iter().rev().any(&mut try_at) }
        }
        Node::Group { slot, ways, optional } => {
            for way in ways {
                let found = go(way, text, at, spans, &mut |end, spans| {
                    let before = *spans;
                    if let Some(slot) = slot {
                        spans[*slot] = Some((at, end));
                    }
                    let found = go(rest, text, end, spans, then);
                    if !found {
                        *spans = before;
                    }
                    found
                });
                if found {
                    return true;
                }
            }
            *optional && go(rest, text, at, spans, then)
        }
        Node::Look { ways, behind, not } => {
            let found = ways.iter().any(|way| {
                if !behind {
                    return go(way, text, at, spans, &mut |_, _| true);
                }
                let mut before = text[..at].char_indices().rev();
                let from = match way.len() {
                    0 => Some(at),
                    n => before.nth(n - 1).map(|(i, _)| i),
                };
                from.is_some_and(|i| go(way, text, i, spans, &mut |end, _| end == at))
            });
            found != *not && go(rest, text, at, spans, then)
        }
        Node::Same(slot) => {
            let Some((a, b)) = spans[*slot] else { return false };
            text[at..].starts_with(&text[a..b]) && go(rest, text, at + b - a, spans, then)
        }
        Node::Start => at == 0 && go(rest, text, at, spans, then),
        Node::End => matches!(&text[at..], "" | "\n") && go(rest, text, at, spans, then),
        Node::Edge => {
            let before = text[..at].chars().next_back().is_some_and(is_word);
            before != here(at).is_some_and(is_word) && go(rest, text, at, spans, then)
        }
    }
}

impl Pattern {
    /// Panics on syntax this module does not know: patterns are part of the program.
    pub fn new(pattern: &str) -> Pattern {
        let mut reader = Reader { rest: pattern.chars().peekable(), groups: 0 };
        let ways = reader.ways();
        assert!(reader.rest.next().is_none(), "unbalanced pattern {pattern}");
        let mut start = 0;
        for way in &ways {
            if !first(way, &mut start) {
                start = !0;
            }
        }
        let at_start = ways.iter().all(|w| matches!(w.first(), Some(Node::Start)));
        Pattern { ways, first: start, at_start }
    }

    /// A match that starts exactly here.
    pub fn match_at(&self, text: &str, at: usize) -> Option<Spans> {
        let mut spans = Spans::default();
        let found = self.ways.iter().any(|way| {
            go(way, text, at, &mut spans, &mut |end, spans| {
                spans[0] = Some((at, end));
                true
            })
        });
        found.then_some(spans)
    }

    /// The first match at or after a place.
    pub fn find(&self, text: &str, from: usize) -> Option<Spans> {
        let bytes = text.as_bytes();
        for at in from..=text.len() {
            if at > 0 && self.at_start {
                return None;
            }
            let possible = match bytes.get(at) {
                Some(b) if b.is_ascii() => self.first >> b & 1 == 1,
                _ => text.is_char_boundary(at),
            };
            if possible && let Some(spans) = self.match_at(text, at) {
                return Some(spans);
            }
        }
        None
    }

    /// Replaces every match with what `new` makes of its groups.
    pub fn replace_with<'a>(
        &self,
        text: &'a str,
        mut new: impl FnMut(&dyn Fn(usize) -> &'a str) -> String,
    ) -> Cow<'a, str> {
        let mut out = String::new();
        let mut done = 0;
        while let Some(spans) = self.find(text, done) {
            let (start, end) = spans[0].unwrap();
            assert!(end > start, "an empty match can't be replaced");
            out.push_str(&text[done..start]);
            out.push_str(&new(&|slot| spans[slot].map_or("", |(a, b)| &text[a..b])));
            done = end;
        }
        if done == 0 {
            return Cow::Borrowed(text);
        }
        out.push_str(&text[done..]);
        Cow::Owned(out)
    }

    /// Replaces every match; `\1` and `\2` stand for the groups.
    pub fn replace<'a>(&self, text: &'a str, new: &str) -> Cow<'a, str> {
        self.replace_with(text, |group| {
            if !new.contains('\\') {
                return new.to_string();
            }
            new.replace("\\1", group(1)).replace("\\2", group(2))
        })
    }
}

/// Replacements made one after the other over the whole text.
pub struct Rules(Vec<(Pattern, &'static str)>);

impl Rules {
    pub fn new(rules: &[(&str, &'static str)]) -> Rules {
        Rules(rules.iter().map(|&(pattern, new)| (Pattern::new(pattern), new)).collect())
    }

    pub fn apply(&self, text: String) -> String {
        self.0.iter().fold(text, |text, (pattern, new)| match pattern.replace(&text, new) {
            Cow::Borrowed(_) => text,
            Cow::Owned(changed) => changed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sub(pattern: &str, new: &str, text: &str) -> String {
        Pattern::new(pattern).replace(text, new).into_owned()
    }

    #[test]
    fn follows_python() {
        assert_eq!(sub(r"(?<=[aeiou])gh(?=t|$)", "", "night eigh ghost"), "nit eigh ghost");
        assert_eq!(sub(r"c(?![eiyh])", "k", "cat city c"), "kat city k");
        assert_eq!(sub(r"([a-c])\1", r"\1", "aaabbccdd"), "aabcdd");
        assert_eq!(sub(r"\(([^)]+?)\)", "", "a (b) () c)"), "a  () c)");
        assert_eq!(sub(r"\.([^0-9]|$)", r" \1", "a. b 1.5 c."), "a  b 1.5 c ");
        assert_eq!(sub(r"[€£$]0.([0-9]{1,2})\b", "<\\1>", "$0.07 $0.123 €0x5"), "<07> $0.123 <5>");
        assert_eq!(sub(r"[a-c -]", "", "a-b c d_Z"), "d_Z");
        assert_eq!(sub(r"^kn|^gn", "n", "knkn"), "nkn");
        assert_eq!(sub(r"\bst\b", "saint", "st élst st_ st"), "saint élst st_ saint");
    }

    #[test]
    #[should_panic(expected = "can't be repeated")]
    fn refuses_unknown_syntax() {
        Pattern::new(r"(.)\1+");
    }

    #[test]
    fn a_text_end_is_also_before_the_last_line_break() {
        assert_eq!(sub(r"s$", "", "as\n"), "a\n");
        assert_eq!(sub(r"s$", "", "as\n\n"), "as\n\n");
    }
}
