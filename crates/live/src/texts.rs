//! Small rules about words.

fn key(word: &str) -> String {
    word.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Whether 1 to 8 words repeat 4 times in a row, as when a model is caught in a loop.
pub fn stuck(text: &str) -> bool {
    let words: Vec<String> =
        text.split_whitespace().map(key).filter(|w: &String| !w.is_empty()).collect();
    (1..=8).any(|size| words.windows(4 * size).any(|w| w[..3 * size] == w[size..]))
}

/// The first words of a text, about this share of it, and the others.
pub fn split_by_share(text: &str, share: f64) -> (String, String) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let at = ((words.len() as f64 * share).round() as usize).min(words.len());
    (words[..at].join(" "), words[at..].join(" "))
}

/// What follows in a text after its first part, which was written again as `head`: the words after
/// the place that ends like it, or if there is none, after about this share.
pub fn after(text: &str, head: &str, share: f64) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let end: Vec<String> = head.split_whitespace().rev().take(3).map(key).collect();
    let alike = |at: usize| {
        words[..at].iter().rev().zip(&end).take_while(|(word, end)| key(word) == **end).count()
    };
    let far = |at: usize| (at as f64 - words.len() as f64 * share).abs();
    let near = (0..=words.len()).filter(|&at| far(at) <= 4.0);
    let best = near.max_by(|&a, &b| alike(a).cmp(&alike(b)).then(far(b).total_cmp(&far(a))));
    words[best.unwrap_or(words.len())..].join(" ")
}

/// A text file as people have it: UTF-8, or UTF-16 with its mark, as Windows' Notepad calls
/// "Unicode" and as Windows PowerShell 5.1 writes files.
pub fn read_text(path: &std::path::Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks().0.iter().map(|b| of(*b)).collect();
        String::from_utf16(&units).map_err(|_| "this UTF-16 text is damaged".to_string())
    };
    match &bytes[..] {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        all if all.contains(&0) => Err("this is no plain text in UTF-8".into()),
        _ => String::from_utf8(bytes).map_err(|e| {
            let before = &e.as_bytes()[..e.utf8_error().valid_up_to()];
            let line = before.split(|b| *b == b'\n').count();
            format!(
                "line {line} has a letter that is not in UTF-8. An older Windows encoding (ANSI)?"
            )
        }),
    }
}

/// Names from a file, one per line. How a name is said comes after "=", several ways with commas
/// between them: `Caoimhe = kweeva, keeva`.
pub fn read_names(text: &str) -> (Vec<String>, Vec<(String, Vec<String>)>) {
    let (mut names, mut said) = (vec![], vec![]);
    for line in text.trim_start_matches('\u{feff}').lines() {
        let (name, ways) = line.split_once('=').unwrap_or((line, ""));
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        names.push(name.to_string());
        let ways: Vec<String> =
            ways.split(',').map(str::trim).filter(|w| !w.is_empty()).map(String::from).collect();
        if !ways.is_empty() {
            said.push((name.to_string(), ways));
        }
    }
    (names, said)
}

/// A name put in for what was heard at this place, in bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    pub at: usize,
    pub heard: String,
    pub name: String,
}

/// Puts names from an earlier text of the same phrase into a newer one, where the same words
/// still stand at about the same place.
pub fn put_again(text: &str, names: &[Put]) -> String {
    const NEAR: usize = 20;
    let mut out = text.to_string();
    for put in names.iter().rev().filter(|p| !p.heard.is_empty()) {
        let whole = |&at: &usize| {
            let (before, after) = (&out[..at], &out[at + put.heard.len()..]);
            !before.ends_with(char::is_alphanumeric) && !after.starts_with(char::is_alphanumeric)
        };
        let places = out.match_indices(&put.heard).map(|m| m.0).filter(whole);
        let best = places.min_by_key(|at| at.abs_diff(put.at));
        if let Some(at) = best.filter(|at| at.abs_diff(put.at) <= NEAR) {
            out.replace_range(at..at + put.heard.len(), &put.name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_a_text_that_goes_on() {
        let put = |at, heard: &str, name: &str| Put { at, heard: heard.into(), name: name.into() };
        let names = [put(5, "sure von", "Siobhan"), put(18, "new", "Niamh")];
        assert_eq!(put_again("Ask sure von, and new", &names), "Ask Siobhan, and Niamh");
        assert_eq!(
            put_again("Ask sure von and new to come", &names),
            "Ask Siobhan and Niamh to come"
        );
        // not inside another word, not far away, and not if it was heard in another way
        assert_eq!(put_again("Ask me about newer", &names), "Ask me about newer");
        let far = "Ask me and all the others to bring something new";
        assert_eq!(put_again(far, &names), far);
        assert_eq!(put_again("\u{e9}\u{e9}\u{e9} new", &names), "\u{e9}\u{e9}\u{e9} Niamh");
        assert_eq!(put_again("", &names), "");
    }

    /// A file that goes with this, also if the test fails.
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn text_files_in_their_usual_forms() {
        let file =
            std::env::temp_dir().join(format!("murmur-live-text-{}.txt", std::process::id()));
        let file = Gone(file);
        let read = |bytes: &[u8]| {
            std::fs::write(&file.0, bytes).unwrap();
            read_text(&file.0)
        };
        let text = "Zo\u{eb}\r\nCaoimhe = kweeva\r\n\u{1f600}";
        let wide = |of: fn(u16) -> [u8; 2]| -> Vec<u8> {
            ['\u{feff}']
                .into_iter()
                .chain(text.chars())
                .collect::<String>()
                .encode_utf16()
                .flat_map(of)
                .collect()
        };
        assert_eq!(read(text.as_bytes()).unwrap(), text);
        assert_eq!(read(&wide(u16::to_le_bytes)).unwrap(), text);
        assert_eq!(read(&wide(u16::to_be_bytes)).unwrap(), text);
        assert_eq!(read_names(&read(b"\xef\xbb\xbfAnn\n").unwrap()).0, ["Ann"]);
        assert!(read(b"Ann\nZo\xeb\n").unwrap_err().starts_with("line 2 "));
        assert!(read(&wide(u16::to_le_bytes)[2..]).is_err());
        std::fs::remove_file(&file.0).unwrap();
        assert!(read_text(&file.0).is_err());
    }

    #[test]
    fn stuck_texts() {
        assert!(stuck("no no no no"));
        assert!(stuck("and then I and then I and then I and then I went"));
        assert!(!stuck("no no no"));
        assert!(!stuck("the cat sat on the mat and the dog sat on the cat"));
        assert!(!stuck(""));
    }

    #[test]
    fn a_text_goes_on_after_its_first_part() {
        let text = "We went to the sea and then to the hills again";
        assert_eq!(after(text, "We went to the sea.", 0.3), "and then to the hills again");
        assert_eq!(after(text, "We went to the", 0.3), "sea and then to the hills again");
        assert_eq!(after(text, "We rent two", 0.27), "the sea and then to the hills again");
        assert_eq!(after(text, text, 1.0), "");
        assert_eq!(after("", "We", 0.5), "");
    }

    #[test]
    fn reads_names_and_pronunciations() {
        let (names, said) = read_names("Kaliko\n\n Caoimhe = kweeva, keeva \nSean=");
        assert_eq!(names, ["Kaliko", "Caoimhe", "Sean"]);
        assert_eq!(said, [("Caoimhe".into(), vec!["kweeva".into(), "keeva".into()])]);
    }
}
