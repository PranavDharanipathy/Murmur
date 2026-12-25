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

#[cfg(test)]
mod tests {
    use super::*;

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
