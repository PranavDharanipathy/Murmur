//! SHA-256 of files that are too large to read at once. Processors that know it do it themselves.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

type Block = [u8; 64];

#[derive(Clone)]
pub struct Sha {
    state: [u32; 8],
    block: Block,
    pub size: u64,
    mix: fn(&mut [u32; 8], &[Block]),
}

impl Default for Sha {
    fn default() -> Sha {
        Sha::new()
    }
}

impl Sha {
    pub fn new() -> Sha {
        #[cfg(target_arch = "x86_64")]
        if is_x86_feature_detected!("sha") && is_x86_feature_detected!("sse4.1") {
            return Sha::by(fast);
        }
        Sha::by(slow)
    }

    fn by(mix: fn(&mut [u32; 8], &[Block])) -> Sha {
        let state = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        Sha { state, block: [0; 64], size: 0, mix }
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
            (self.mix)(&mut self.state, &[self.block]);
        }
        let (blocks, rest) = bytes.as_chunks::<64>();
        (self.mix)(&mut self.state, blocks);
        self.block[..rest.len()].copy_from_slice(rest);
    }

    pub fn hex(mut self) -> String {
        let bits = self.size * 8;
        self.add(&[0x80]);
        while self.size % 64 != 56 {
            self.add(&[0]);
        }
        self.add(&bits.to_be_bytes());
        self.state.iter().map(|word| format!("{word:08x}")).collect()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    let mut sha = Sha::new();
    sha.add(bytes);
    sha.hex()
}

/// Reads to the end.
pub fn read(sha: &mut Sha, mut from: impl std::io::Read) -> std::io::Result<()> {
    let mut part = vec![0; 1 << 20];
    loop {
        match from.read(&mut part)? {
            0 => return Ok(()),
            n => sha.add(&part[..n]),
        }
    }
}

fn slow(state: &mut [u32; 8], blocks: &[Block]) {
    for block in blocks {
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(block.as_chunks().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let a = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let b = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
            w[i] = w[i - 16].wrapping_add(a).wrapping_add(w[i - 7]).wrapping_add(b);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ (!e & g);
            let x = h.wrapping_add(s).wrapping_add(choice).wrapping_add(K[i]).wrapping_add(w[i]);
            let s = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let y = s.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(x), c, b, a, x.wrapping_add(y));
        }
        for (s, x) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(x);
        }
    }
}

#[cfg(target_arch = "x86_64")]
fn fast(state: &mut [u32; 8], blocks: &[Block]) {
    // SAFETY: only used where `new` found that the processor knows these instructions.
    unsafe { with_the_processor(state, blocks) }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sha,sse2,ssse3,sse4.1")]
unsafe fn with_the_processor(state: &mut [u32; 8], blocks: &[Block]) {
    use std::arch::x86_64::*;
    let [a, b, c, d, e, f, g, h] = state.map(|x| x as i32);
    // the order in which the processor wants the eight numbers
    let (mut abef, mut cdgh) = (_mm_set_epi32(a, b, e, f), _mm_set_epi32(c, d, g, h));
    let turned = _mm_set_epi64x(0x0c0d_0e0f_0809_0a0b, 0x0405_0607_0001_0203);
    for block in blocks {
        let (abef_before, cdgh_before) = (abef, cdgh);
        let mut w = [_mm_setzero_si128(); 4];
        for (w, bytes) in w.iter_mut().zip(block.as_chunks::<16>().0) {
            // SAFETY: 16 bytes are there, and they may lie anywhere.
            *w = _mm_shuffle_epi8(unsafe { _mm_loadu_si128(bytes.as_ptr().cast()) }, turned);
        }
        for (i, k) in K.as_chunks::<4>().0.iter().enumerate() {
            if i >= 4 {
                let sum = _mm_sha256msg1_epu32(w[0], w[1]);
                let sum = _mm_add_epi32(sum, _mm_alignr_epi8(w[3], w[2], 4));
                w = [w[1], w[2], w[3], _mm_sha256msg2_epu32(sum, w[3])];
            }
            let now = if i < 4 { w[i] } else { w[3] };
            let k = k.map(|k| k as i32);
            let sum = _mm_add_epi32(now, _mm_set_epi32(k[3], k[2], k[1], k[0]));
            cdgh = _mm_sha256rnds2_epu32(cdgh, abef, sum);
            abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32(sum, 0x0e));
        }
        abef = _mm_add_epi32(abef, abef_before);
        cdgh = _mm_add_epi32(cdgh, cdgh_before);
    }
    let (mut x, mut y) = ([0u32; 4], [0u32; 4]);
    // SAFETY: both have room for 16 bytes.
    unsafe {
        _mm_storeu_si128(x.as_mut_ptr().cast(), abef);
        _mm_storeu_si128(y.as_mut_ptr().cast(), cdgh);
    }
    *state = [x[3], x[2], y[3], y[2], x[1], x[0], y[1], y[0]];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        for by in [slow, Sha::new().mix] {
            let hex = |bytes: &[u8], part: usize| {
                let mut sha = Sha::by(by);
                bytes.chunks(part).for_each(|p| sha.add(p));
                sha.hex()
            };
            assert_eq!(
                hex(b"", 1),
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
            );
            assert_eq!(
                hex(b"abc", 2),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            );
            let many = vec![b'a'; 1_000_000];
            for part in [1_000_000, 64, 63, 1, 4097] {
                assert_eq!(
                    hex(&many, part),
                    "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
                );
            }
        }
    }
}
