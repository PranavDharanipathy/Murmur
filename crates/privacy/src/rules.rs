//! What must never be published, and how often it stands in a text.
//!
//! The kinds and their counts are those of the Python scan this program replaces. Each rule is
//! written by hand instead of as a regular expression, so that one pass over the text serves all
//! of them: two small tables tell from two bytes which rules could start here.
//!
//! Everything runs on folded text (see `fold`), because no rule looks at upper and lower case.
//! Text outside ASCII is read twice, as Python reads it and once more widely, and the higher count
//! is taken.
//!
//! Some strings here are cut in pieces, or the program would report its own source.
use crate::settings::Settings;

pub const KINDS: [&str; 18] = [
    "my email",
    "other gmail-type email",
    "windows username",
    "computer name",
    "my real name",
    "user folder path",
    "short 8.3 path",
    "github token",
    "hf token",
    "openai/anthropic key",
    "aws/google/slack key",
    "private key block",
    "jwt",
    "url with login",
    "assigned secret",
    "ip / mac / uuid",
    "claude session id",
    "other token", // not in the old scan
];
pub type Counts = [u32; KINDS.len()];

const MAILBOXES: [&str; 14] = [
    "gmail",
    "outlook",
    "hotmail",
    "yahoo",
    "icloud",
    "proton",
    // not in the old scan:
    "protonmail",
    "googlemail",
    "ymail",
    "aol",
    "gmx",
    "live",
    "msn",
    "fastmail",
];
/// A word, and what follows it after an optional _ or -
const SECRETS: [(&str, &str); 6] = [
    ("password", ""),
    ("passwd", ""),
    ("secret", ""),
    ("api", "key"),
    ("access", "token"),
    ("auth", "token"),
];
const DRIVE_USERS: &str = concat!("/c/", "users/");
const APP_DATA: &str = concat!("app", "data");
const KEY_START: &str = concat!("-----", "begin");
const KEY_END: &str = concat!("private", " key");
const SESSION: &str = concat!("session", "_01");
const SESSION_URL: &str = concat!("claude", ".ai/", "code");

/// The zero of every row of ten decimal digits outside ASCII
const ZEROS: [u32; 75] = [
    0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6,
    0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90, 0x1b50,
    0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x10d40, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0,
    0x11650, 0x116c0, 0x116d0, 0x116da, 0x11730, 0x118e0, 0x11950, 0x11bf0, 0x11c50, 0x11d50,
    0x11da0, 0x11f50, 0x16130, 0x16a60, 0x16ac0, 0x16b50, 0x16d70, 0x1ccf0, 0x1d7ce, 0x1d7d8,
    0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e5f1, 0x1e950, 0x1fbf0,
];

/// Lower case, one character for one. The letters that Python's `re.IGNORECASE` takes for ASCII
/// ones (dotted and dotless i, long s, Kelvin sign) become ASCII too.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars().map(fold_char).collect()
}

fn fold_char(c: char) -> char {
    match c {
        _ if c.is_ascii() => c.to_ascii_lowercase(),
        '\u{130}' | '\u{131}' => 'i',
        '\u{17f}' => 's',
        _ => {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        }
    }
}

/// `\d`
fn digit(c: char) -> bool {
    c.is_ascii_digit() || !c.is_ascii() && ZEROS.iter().any(|z| (*z..z + 10).contains(&(c as u32)))
}

/// `\w` inside a match
fn wordy(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn alnum(b: u8) -> bool {
    b.is_ascii_alphanumeric()
}

/// A text to look at. Most functions answer "the place after it, if it is here".
struct Text<'a> {
    text: &'a str,
    bytes: &'a [u8],
    /// Whether letters outside ASCII are no letters next to a match. Python takes them for some,
    /// and so misses a key right after one.
    wide: bool,
}

impl Text<'_> {
    /// Whether there is no `\b` between this neighbour and a letter or digit
    fn joins(&self, c: Option<char>) -> bool {
        c.is_some_and(|c| wordy(c) && (c.is_ascii() || !self.wide || digit(c)))
    }

    fn next(&self, i: usize) -> Option<char> {
        match *self.bytes.get(i)? {
            b if b.is_ascii() => Some(b as char),
            _ => self.text.get(i..)?.chars().next(),
        }
    }

    fn before(&self, i: usize) -> Option<char> {
        match self.bytes[i.checked_sub(1)?] {
            b if b.is_ascii() => Some(b as char),
            _ => self.text.get(..i)?.chars().next_back(),
        }
    }

    fn word(&self, i: usize, word: &str) -> Option<usize> {
        self.bytes.get(i..)?.starts_with(word.as_bytes()).then_some(i + word.len())
    }

    fn any(&self, i: usize, words: &[String]) -> Option<usize> {
        words.iter().find_map(|w| self.word(i, w))
    }

    /// As many bytes of a kind as there are, up to `most`, if they are at least `least`
    fn run(&self, i: usize, least: usize, most: usize, is: impl Fn(u8) -> bool) -> Option<usize> {
        let n = self.bytes.get(i..)?.iter().take(most).take_while(|b| is(**b)).count();
        (n >= least).then_some(i + n)
    }

    /// The same for characters
    fn chars(
        &self,
        mut i: usize,
        least: usize,
        most: usize,
        is: impl Fn(char) -> bool,
    ) -> Option<usize> {
        let mut n = 0;
        while n < most
            && let Some(c) = self.next(i)
            && is(c)
        {
            i += c.len_utf8();
            n += 1;
        }
        (n >= least).then_some(i)
    }

    /// `at` is the @, and nothing before `free` may be used
    fn mailbox(&self, at: usize, free: usize) -> Option<usize> {
        let c = self.before(at)?;
        if at - c.len_utf8() < free || !(wordy(c) || ".+-".contains(c)) {
            return None;
        }
        MAILBOXES.iter().find_map(|m| {
            let end = self.word(self.word(at + 1, m)?, ".")?;
            self.chars(end, 1, usize::MAX, wordy)
        })
    }

    fn drive(&self, i: usize) -> Option<usize> {
        let slash = |b| b == b'/' || b == b'\\';
        let colon = self.run(i, 1, 1, |b| b.is_ascii_alphabetic())?;
        let slashes = self.run(self.word(colon, ":")?, 1, usize::MAX, slash)?;
        self.run(self.word(slashes, "users")?, 1, 1, slash)
    }

    fn user_folder(&self, i: usize, folders: &[String]) -> Option<usize> {
        self.drive(i)
            .or_else(|| self.word(i, DRIVE_USERS))
            .or_else(|| self.chars(self.word(i, "/home/")?, 1, 1, wordy))
            .or_else(|| self.word(i, APP_DATA))
            .or_else(|| self.any(i, folders))
    }

    /// `at` is the ~ after the four to six letters, and nothing before `free` may be used
    fn short_path(&self, at: usize, free: usize) -> Option<usize> {
        let before = self.bytes[free..at].iter().rev().take(4);
        if before.take_while(|b| b.is_ascii_alphabetic()).count() < 4 {
            return None;
        }
        self.chars(at + 1, 1, 1, digit)
    }

    fn github(&self, i: usize) -> Option<usize> {
        if let Some(start) = self.word(i, "github_pat_") {
            return self.chars(start, 20, usize::MAX, wordy);
        }
        let kind = self.run(self.word(i, "gh")?, 1, 1, |b| b"pousr".contains(&b))?;
        self.run(self.word(kind, "_")?, 20, usize::MAX, alnum)
    }

    fn cloud(&self, i: usize) -> Option<usize> {
        let dashed = |c| c == '-' || wordy(c);
        if let Some(start) = self.word(i, "akia") {
            return self.run(start, 16, 16, alnum);
        }
        // Not in the old scan. It has to stand alone, because this one is also a word.
        if let Some(start) = self.word(i, "asia") {
            let end = self.run(start, 16, 16, alnum)?;
            return (!self.joins(self.before(i)) && !self.joins(self.next(end))).then_some(end);
        }
        if let Some(start) = self.word(i, "aiza") {
            return self.chars(start, 35, 35, dashed);
        }
        let kind = self.run(self.word(i, "xox")?, 1, 1, |b| b"abprs".contains(&b))?;
        self.chars(self.word(kind, "-")?, 10, usize::MAX, dashed)
    }

    fn private_key(&self, i: usize) -> Option<usize> {
        let start = self.word(self.word(i, KEY_START)?, " ")?;
        let end = self.run(start, 0, usize::MAX, |b| b == b' ' || b.is_ascii_alphabetic())?;
        Some(start + self.text[start..end].rfind(KEY_END)? + KEY_END.len())
    }

    fn jwt(&self, i: usize) -> Option<usize> {
        let part = |i| self.chars(self.word(i, "eyj")?, 10, usize::MAX, |c| c == '-' || wordy(c));
        part(self.word(part(i)?, ".")?)
    }

    fn login(&self, i: usize) -> Option<usize> {
        let http = self.word(i, "http")?;
        let start = self.word(self.word(http, "s").unwrap_or(http), "://")?;
        let space = |c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c);
        let user = self.chars(start, 1, usize::MAX, |c| !space(c) && !"/:@".contains(c))?;
        let password = self.word(user, ":")?;
        self.word(self.chars(password, 1, usize::MAX, |c| !space(c) && !"/@".contains(c))?, "@")
    }

    fn secret(&self, i: usize) -> Option<usize> {
        SECRETS.iter().find_map(|(word, second)| {
            let mut end = self.word(i, word)?;
            if !second.is_empty() {
                end = self.run(end, 0, 1, |b| b == b'_' || b == b'-')?;
                end = self.word(end, second)?;
            }
            self.assigned(end)
        })
    }

    /// `\W{0,3}[=:]\W{0,3}['"]?[A-Za-z0-9_\-/+]{8,}`, trying the longest first as a regex does
    fn assigned(&self, i: usize) -> Option<usize> {
        let token = |i| self.run(i, 8, usize::MAX, |b| alnum(b) || b"_-/+".contains(&b));
        self.gaps(i).into_iter().rev().flatten().find_map(|sign| {
            let value = self.run(sign, 1, 1, |b| b == b'=' || b == b':')?;
            self.gaps(value).into_iter().rev().flatten().find_map(|start| {
                let quote = self.run(start, 1, 1, |b| b == b'\'' || b == b'"');
                quote.and_then(token).or_else(|| token(start))
            })
        })
    }

    /// The places after none to three characters that are no letters or digits
    fn gaps(&self, i: usize) -> [Option<usize>; 4] {
        let mut gaps = [Some(i), None, None, None];
        for n in 1..4 {
            let other = |c| !wordy(c) || self.wide && !c.is_ascii();
            gaps[n] = gaps[n - 1].and_then(|i| self.chars(i, 1, 1, other));
        }
        gaps
    }

    fn ip(&self, mut i: usize) -> Option<usize> {
        for part in 0..4 {
            if part > 0 {
                i = self.word(i, ".")?;
            }
            i = self.chars(i, 1, 3, digit)?;
        }
        (!self.joins(self.next(i))).then_some(i)
    }

    fn mac(&self, mut i: usize) -> Option<usize> {
        for part in 0..6 {
            if part > 0 {
                i = self.run(i, 1, 1, |b| b == b':' || b == b'-')?;
            }
            i = self.run(i, 2, 2, |b| b.is_ascii_hexdigit())?;
        }
        (!self.joins(self.next(i))).then_some(i)
    }

    /// Not in the old scan, which only knows the short form for graphics cards
    fn uuid(&self, mut i: usize) -> Option<usize> {
        for (part, digits) in [8, 4, 4, 4, 12].into_iter().enumerate() {
            if part > 0 {
                i = self.word(i, "-")?;
            }
            i = self.run(i, digits, digits, |b| b.is_ascii_hexdigit())?;
        }
        (!self.joins(self.next(i))).then_some(i)
    }

    fn address(&self, i: usize) -> Option<usize> {
        if !self.joins(self.before(i))
            && let Some(end) = self.ip(i).or_else(|| self.mac(i)).or_else(|| self.uuid(i))
        {
            return Some(end);
        }
        self.run(self.word(i, "gpu-")?, 8, 8, |b| b.is_ascii_hexdigit())
    }

    /// Not in the old scan: keys of GitLab, npm and Stripe
    fn other(&self, i: usize) -> Option<usize> {
        if let Some(start) = self.word(i, "glpat-") {
            return self.run(start, 20, usize::MAX, |b| alnum(b) || b == b'-' || b == b'_');
        }
        if let Some(start) = self.word(i, "npm_") {
            return self.run(start, 36, usize::MAX, alnum);
        }
        let live = self.word(i, "sk_live_").or_else(|| self.word(i, "rk_live_"))?;
        self.run(live, 16, usize::MAX, alnum)
    }
}

/// A name that does not count right after `before` or right before `after`, if they are given:
/// the parts of a public account name are no secret as long as they stand together.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub before: String,
    pub name: String,
    pub after: String,
}

pub struct Rules {
    emails: Vec<String>,
    users: Vec<String>,
    computers: Vec<String>,
    names: Vec<Name>,
    folders: Vec<String>,
    /// Which rules a first and a second byte allow, one bit per kind
    first: [u32; 256],
    second: [u32; 256],
}

impl Rules {
    pub fn new(settings: &Settings, users: &[String], computers: &[String]) -> Rules {
        let all = |words: &[String]| words.iter().map(|w| fold(w)).collect::<Vec<_>>();
        let name =
            |n: &Name| Name { before: fold(&n.before), name: fold(&n.name), after: fold(&n.after) };
        let mut rules = Rules {
            emails: all(&settings.emails),
            users: all(users),
            computers: all(&[computers, &settings.computers].concat()),
            names: settings.names.iter().map(name).collect(),
            folders: all(&settings.folders),
            first: [0; 256],
            second: [0; 256],
        };
        rules.fill_tables();
        rules
    }

    /// Has to know every way in which a rule can start.
    fn fill_tables(&mut self) {
        let mut starts: Vec<(usize, String)> = Vec::new();
        for (kind, words) in
            [(0, &self.emails), (2, &self.users), (3, &self.computers), (5, &self.folders)]
        {
            starts.extend(words.iter().map(|w| (kind, w.clone())));
        }
        starts.extend(self.names.iter().map(|n| (4, n.name.clone())));
        starts.extend(MAILBOXES.iter().map(|m| (1, format!("@{m}"))));
        starts.extend(SECRETS.iter().map(|(word, _)| (14, word.to_string())));
        let fixed: [(usize, &[&str]); 11] = [
            (5, &[DRIVE_USERS, "/home/", APP_DATA]),
            (7, &["gh", "github_pat_"]),
            (8, &["hf_"]),
            (9, &["sk-"]),
            (10, &["akia", "asia", "aiza", "xox"]),
            (11, &[KEY_START]),
            (12, &["eyj"]),
            (13, &["http"]),
            (15, &["gpu-"]),
            (16, &[SESSION, SESSION_URL]),
            (17, &["glpat-", "npm_", "sk_live_", "rk_live_"]),
        ];
        for (kind, words) in fixed {
            starts.extend(words.iter().map(|w| (kind, w.to_string())));
        }
        for (kind, word) in starts {
            let word = word.as_bytes();
            self.first[word[0] as usize] |= 1 << kind;
            match word.get(1) {
                Some(b) => self.second[*b as usize] |= 1 << kind,
                None => self.second.iter_mut().for_each(|s| *s |= 1 << kind),
            }
        }
        for b in 0..=255u8 {
            let (i, strange) = (b as usize, !b.is_ascii());
            // a drive letter before its colon
            if b.is_ascii_alphabetic() {
                self.first[i] |= 1 << 5;
            }
            // the digit after the ~ of a short path
            if b.is_ascii_digit() || strange {
                self.second[i] |= 1 << 6;
            }
            // the start of an address
            if b.is_ascii_hexdigit() || strange {
                self.first[i] |= 1 << 15;
                self.second[i] |= 1 << 15;
            }
        }
        self.second[b'.' as usize] |= 1 << 15;
        self.second[b':' as usize] |= 1 << 5;
        self.first[b'~' as usize] |= 1 << 6;
    }

    fn user(&self, t: &Text, i: usize) -> Option<usize> {
        let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphabetic());
        self.users.iter().find_map(|user| {
            let end = t.word(i, user)?;
            (!letter(t.before(i)) && !letter(t.next(end))).then_some(end)
        })
    }

    fn name(&self, t: &Text, i: usize) -> Option<usize> {
        self.names.iter().find_map(|n| {
            let end = t.word(i, &n.name)?;
            let before = !n.before.is_empty() && t.bytes[..i].ends_with(n.before.as_bytes());
            let after = !n.after.is_empty() && t.word(end, &n.after).is_some();
            (!before && !after).then_some(end)
        })
    }

    fn find(&self, kind: usize, t: &Text, i: usize, free: usize) -> Option<usize> {
        match kind {
            0 => t.any(i, &self.emails),
            1 => t.mailbox(i, free),
            2 => self.user(t, i),
            3 => t.any(i, &self.computers),
            4 => self.name(t, i),
            5 => t.user_folder(i, &self.folders),
            6 => t.short_path(i, free),
            7 => t.github(i),
            8 | 9 | 17 if t.joins(t.before(i)) => None,
            8 => t.run(t.word(i, "hf_")?, 20, usize::MAX, alnum),
            9 => t.run(t.word(i, "sk-")?, 20, usize::MAX, |b| alnum(b) || b == b'_' || b == b'-'),
            10 => t.cloud(i),
            11 => t.private_key(i),
            12 => t.jwt(i),
            13 => t.login(i),
            14 => t.secret(i),
            15 => t.address(i),
            16 => match t.word(i, SESSION) {
                Some(start) => t.chars(start, 1, usize::MAX, wordy),
                None => t.word(i, SESSION_URL),
            },
            17 => t.other(i),
            _ => unreachable!("the tables hold no other kind"),
        }
    }

    /// How often each kind stands in folded text, counted as a regex would: from the left, and
    /// never twice for the same characters.
    fn count_folded(&self, text: &str) -> Counts {
        let mut counts = self.count_once(text, false);
        if !text.is_ascii() {
            for (n, wide) in counts.iter_mut().zip(self.count_once(text, true)) {
                *n = wide.max(*n);
            }
        }
        counts
    }

    fn count_once(&self, text: &str, wide: bool) -> Counts {
        let t = Text { text, bytes: text.as_bytes(), wide };
        let mut counts = [0; KINDS.len()];
        let mut free = [0; KINDS.len()];
        for i in 0..t.bytes.len() {
            let next = t.bytes.get(i + 1).copied().unwrap_or(0);
            let mut possible = self.first[t.bytes[i] as usize] & self.second[next as usize];
            while possible != 0 {
                let kind = possible.trailing_zeros() as usize;
                possible &= possible - 1;
                if i >= free[kind]
                    && let Some(end) = self.find(kind, &t, i, free[kind])
                {
                    counts[kind] += 1;
                    free[kind] = end;
                }
            }
        }
        counts
    }

    /// Counts in bytes from anywhere: as UTF-8, and if there are zero bytes also as UTF-16.
    pub fn count(&self, bytes: &[u8]) -> Counts {
        let mut counts = self.count_folded(&fold(&String::from_utf8_lossy(bytes)));
        if bytes.contains(&0) {
            for text in utf16(bytes) {
                for (sum, n) in counts.iter_mut().zip(self.count_folded(&fold(&text))) {
                    *sum += n;
                }
            }
        }
        counts
    }
}

/// Little-endian from the first byte, and from the second. The latter also shows the ASCII part
/// of big-endian text. Text that says it is big-endian is read as such instead.
fn utf16(bytes: &[u8]) -> [String; 2] {
    let read = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units = bytes.chunks(2).map(|c| unit([c[0], c.get(1).copied().unwrap_or(0)]));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect::<String>()
    };
    let second = match bytes {
        [0xfe, 0xff, rest @ ..] => read(rest, u16::from_be_bytes),
        _ => read(&bytes[1..], u16::from_le_bytes),
    };
    [read(bytes, u16::from_le_bytes), second]
}
