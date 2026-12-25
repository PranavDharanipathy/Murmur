//! SHA-256, so that the cache needs no other crate.
const K: [u32; 64] = constants();

/// The fractional parts of the cube roots of the first 64 primes
const fn constants() -> [u32; 64] {
    let mut k = [0; 64];
    let (mut n, mut number) = (0, 2);
    while n < 64 {
        let mut d = 2;
        while d * d <= number && number % d != 0 {
            d += 1;
        }
        if d * d > number {
            k[n] = root(number << 96, 3);
            n += 1;
        }
        number += 1;
    }
    k
}

/// The last 32 bits of the whole part of the square or cube root
const fn root(x: u128, power: u32) -> u32 {
    let (mut low, mut high) = (0u128, 1 << 42);
    while high - low > 1 {
        let middle = (low + high) / 2;
        if middle.pow(power) <= x { low = middle } else { high = middle }
    }
    low as u32
}

pub fn hex(data: &[u8]) -> String {
    let mut state = [2u128, 3, 5, 7, 11, 13, 17, 19].map(|prime| root(prime << 64, 2));
    let (blocks, rest) = data.as_chunks::<64>();
    let mut tail = rest.to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend((data.len() as u64 * 8).to_be_bytes());
    for block in blocks.iter().chain(tail.as_chunks().0) {
        add_block(&mut state, block);
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

fn add_block(state: &mut [u32; 8], block: &[u8; 64]) {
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

#[cfg(test)]
mod tests {
    #[test]
    fn known_values() {
        let start = |data: &[u8]| super::hex(data)[..16].to_string();
        assert_eq!(start(b""), "e3b0c44298fc1c14");
        assert_eq!(start(b"abc"), "ba7816bf8f01cfea");
        let two_blocks = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(start(two_blocks), "248d6a61d20638b8");
        assert_eq!(start(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb92");
    }
}
