//! What a built program does, by its content. Two builds of the same code differ in the times and
//! names of its debug information, which no program reads about itself; those count as zeros.
//! So a change that never reaches a test program does not make it run again.

use crate::sha::{Id, Sha, sha};

fn number(b: &[u8], at: usize, size: usize) -> Option<usize> {
    let bytes = b.get(at..at.checked_add(size)?)?;
    Some(bytes.iter().rev().fold(0, |n, &x| n << 8 | x as usize))
}

/// The places to blank in a Windows program: (from, size).
fn places(b: &[u8]) -> Option<Vec<(usize, usize)>> {
    let pe = number(b, 0x3c, 4)?;
    if b.get(..2)? != b"MZ" || b.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let sections = number(b, pe + 6, 2)?;
    let optional = pe + 24;
    let table = optional + number(b, pe + 20, 2)?;
    // only 64-bit programs
    if number(b, optional, 2)? != 0x20b || number(b, optional + 108, 4)? < 7 {
        return None;
    }
    let mut out = vec![(pe + 8, 4), (optional + 64, 4)]; // time, checksum
    let (debug, size) = (number(b, optional + 160, 4)?, number(b, optional + 164, 4)?);
    if size == 0 {
        return Some(out);
    }
    let offset = (0..sections).find_map(|i| {
        let s = table + 40 * i;
        let (length, from) = (number(b, s + 16, 4)?, number(b, s + 12, 4)?);
        let inside = (from..from + length).contains(&debug);
        inside.then_some(debug - from + number(b, s + 20, 4)?)
    })?;
    for entry in (offset..offset + size).step_by(28) {
        out.push((entry + 4, 4)); // time
        out.push((number(b, entry + 24, 4)?, number(b, entry + 16, 4)?));
    }
    out.iter().all(|&(from, n)| from + n <= b.len()).then_some(out)
}

pub fn id(bytes: &[u8]) -> Id {
    let Some(mut blank) = places(bytes) else { return sha(bytes) };
    blank.sort();
    let (mut s, mut at) = (Sha::new(), 0);
    for (from, size) in blank {
        if from >= at {
            s.add(&bytes[at..from]);
            s.add(&vec![0; size]);
            at = from + size;
        }
    }
    s.add(&bytes[at..]);
    s.end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_debug_information_is_ignored() {
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let blank = places(&own).expect("this test is a Windows program");
        assert!(blank.len() >= 4, "no debug information found: {blank:?}");
        let small: usize = blank.iter().map(|p| p.1).sum();
        assert!(small < 5000, "{small} bytes are too many to ignore");
        let whole = id(&own);
        for &(from, size) in &blank {
            for at in from..from + size {
                let mut other = own.clone();
                other[at] ^= 1;
                assert_eq!(id(&other), whole);
                if size > 64 {
                    break; // one byte of the large ones is enough
                }
            }
        }
        let ignored = |at: usize| blank.iter().any(|&(f, n)| (f..f + n).contains(&at));
        for at in (0..own.len()).step_by(own.len() / 40).filter(|&at| !ignored(at)) {
            let mut other = own.clone();
            other[at] ^= 1;
            assert_ne!(id(&other), whole, "byte {at} counts");
        }
    }

    #[test]
    fn other_files_count_whole() {
        for b in [&b""[..], b"MZ", b"text", &[0xff; 100]] {
            assert_eq!(id(b), sha(b));
        }
    }
}
