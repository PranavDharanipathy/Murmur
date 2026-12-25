//! SHA-1, because git names file contents by it: one hash serves the proofs and the comparison
//! with what is staged. It guards against mistakes, not against an attacker.

pub type Id = [u8; 20];

#[derive(Clone)]
pub struct Sha {
    state: [u32; 5],
    block: [u8; 64],
    size: u64,
}

impl Sha {
    pub fn new() -> Sha {
        let state = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
        Sha { state, block: [0; 64], size: 0 }
    }

    pub fn add(&mut self, mut bytes: &[u8]) {
        let used = (self.size % 64) as usize;
        self.size += bytes.len() as u64;
        if used > 0 {
            let n = bytes.len().min(64 - used);
            self.block[used..used + n].copy_from_slice(&bytes[..n]);
            bytes = &bytes[n..];
            if used + n < 64 {
                return;
            }
            let block = self.block;
            self.mix(&block);
        }
        let (blocks, rest) = bytes.as_chunks::<64>();
        blocks.iter().for_each(|b| self.mix(b));
        self.block[..rest.len()].copy_from_slice(rest);
    }

    /// A piece with its length, so that "ab" + "c" differs from "a" + "bc".
    pub fn piece(&mut self, bytes: impl AsRef<[u8]>) {
        let bytes = bytes.as_ref();
        self.add(&(bytes.len() as u64).to_le_bytes());
        self.add(bytes);
    }

    fn mix(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 80];
        for (w, b) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *w = u32::from_be_bytes(*b);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = self.state;
        for (i, w) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((b & c) | (!b & d), 0x5a82_7999),
                1 => (b ^ c ^ d, 0x6ed9_eba1),
                2 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t.wrapping_add(*w));
        }
        for (s, x) in self.state.iter_mut().zip([a, b, c, d, e]) {
            *s = s.wrapping_add(x);
        }
    }

    pub fn end(mut self) -> Id {
        let bits = self.size * 8;
        self.add(&[0x80]);
        while self.size % 64 != 56 {
            self.add(&[0]);
        }
        self.add(&bits.to_be_bytes());
        let mut id = [0; 20];
        for (to, s) in id.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *to = s.to_be_bytes();
        }
        id
    }
}

pub fn sha(bytes: &[u8]) -> Id {
    let mut s = Sha::new();
    s.add(bytes);
    s.end()
}

/// The name git gives to an object.
pub fn object(kind: &str, bytes: &[u8]) -> Id {
    let mut s = Sha::new();
    s.add(format!("{kind} {}\0", bytes.len()).as_bytes());
    s.add(bytes);
    s.end()
}

pub fn hex(id: &Id) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(text: &str) -> Option<Id> {
    let mut id = [0; 20];
    if text.len() != 40 || !text.is_ascii() {
        return None;
    }
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_back() {
        let id = sha(b"x");
        assert_eq!(from_hex(&hex(&id)), Some(id));
        assert!(from_hex("12").is_none() && from_hex(&"zz".repeat(20)).is_none());
    }

    #[test]
    fn known_answers() {
        assert_eq!(hex(&sha(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&sha(&vec![b'a'; 1_000_000])), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
        // git hash-object of a file with "hello\n"
        assert_eq!(hex(&object("blob", b"hello\n")), "ce013625030ba8dba906f756967f9e9ca394464a");
    }

    #[test]
    fn parts_give_the_same_as_the_whole() {
        let bytes: Vec<u8> = (0..1000u32).map(|i| (i * 7) as u8).collect();
        for size in [1, 3, 55, 56, 63, 64, 65, 127, 999] {
            let mut s = Sha::new();
            bytes.chunks(size).for_each(|c| s.add(c));
            assert_eq!(s.end(), sha(&bytes), "{size}");
        }
    }

    #[test]
    fn pieces_stay_apart() {
        let h = |parts: &[&str]| {
            let mut s = Sha::new();
            parts.iter().for_each(|p| s.piece(p));
            s.end()
        };
        assert_ne!(h(&["ab", "c"]), h(&["a", "bc"]));
        assert_ne!(h(&["a"]), h(&["a", ""]));
        assert_eq!(h(&["a", "b"]), h(&["a", "b"]));
    }
}
