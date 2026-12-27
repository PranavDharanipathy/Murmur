//! Takes single files out of a zip archive, such as a Python wheel.

use std::io::{Read, Seek, SeekFrom, Write};

type Fallible<T> = Result<T, String>;

const DAMAGED: &str = "the archive is damaged";

/// The codes of one Huffman table: how many there are of each length, and their values in order.
struct Codes {
    counts: [u16; 16],
    values: Vec<u16>,
    /// The next 9 bits, turned round, tell the value and the length of short codes.
    short: Vec<u16>,
}

const SHORT: u32 = 9;

impl Codes {
    fn new(lengths: &[u8]) -> Fallible<Codes> {
        let mut counts = [0u16; 16];
        lengths.iter().for_each(|&l| counts[l as usize] += 1);
        counts[0] = 0;
        let mut left = 1i32;
        for &count in &counts[1..] {
            left = 2 * left - i32::from(count);
            if left < 0 {
                return Err(DAMAGED.into());
            }
        }
        let (mut starts, mut codes) = ([0u16; 16], [0u32; 16]);
        for i in 1..15 {
            starts[i + 1] = starts[i] + counts[i];
            codes[i + 1] = (codes[i] + u32::from(counts[i])) << 1;
        }
        let all: usize = counts.iter().map(|&c| usize::from(c)).sum();
        let (mut values, mut short) = (vec![0; all], vec![0; 1 << SHORT]);
        for (value, &length) in lengths.iter().enumerate().filter(|(_, l)| **l > 0) {
            let (l, value) = (length as usize, value as u16);
            values[starts[l] as usize] = value;
            starts[l] += 1;
            let code = codes[l];
            codes[l] += 1;
            if l as u32 <= SHORT {
                let first = (code.reverse_bits() >> (32 - l)) as usize;
                for at in (first..1 << SHORT).step_by(1 << l) {
                    short[at] = value << 4 | l as u16;
                }
            }
        }
        Ok(Codes { counts, values, short })
    }
}

struct Bits<R> {
    from: R,
    part: Vec<u8>,
    at: usize,
    end: usize,
    bits: u64,
    count: u32,
    /// Bytes made up after the end, so that the last codes can be looked up.
    beyond: u32,
}

impl<R: Read> Bits<R> {
    /// At least 32 bits, if need be with zeros after the end.
    fn fill(&mut self) -> Fallible<()> {
        while self.count <= 56 {
            if self.at == self.end {
                (self.at, self.end) = (0, 0);
                if self.beyond == 0 {
                    self.end = self.from.read(&mut self.part).map_err(|e| e.to_string())?;
                }
                if self.end == 0 {
                    self.beyond += 1;
                    self.count += 8;
                    continue;
                }
            }
            self.bits |= u64::from(self.part[self.at]) << self.count;
            self.at += 1;
            self.count += 8;
        }
        // more was used than is there
        if self.beyond * 8 > self.count { Err(DAMAGED.into()) } else { Ok(()) }
    }

    fn drop(&mut self, count: u32) {
        self.bits >>= count;
        self.count -= count;
    }

    fn take(&mut self, count: u32) -> Fallible<u32> {
        if self.count < count {
            self.fill()?;
        }
        let value = (self.bits & ((1 << count) - 1)) as u32;
        self.drop(count);
        Ok(value)
    }

    fn code(&mut self, codes: &Codes) -> Fallible<u16> {
        if self.count < 15 {
            self.fill()?;
        }
        let short = codes.short[(self.bits & ((1 << SHORT) - 1)) as usize];
        if short > 0 {
            self.drop(u32::from(short & 15));
            return Ok(short >> 4);
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for length in 1..16 {
            code |= (self.bits >> (length - 1) & 1) as i32;
            let count = i32::from(codes.counts[length]);
            if code - count < first {
                self.drop(length as u32);
                return Ok(codes.values[(index + code - first) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(DAMAGED.into())
    }
}

/// What was written, of which the last 32 kB may be used again.
struct Window<W> {
    to: W,
    kept: Vec<u8>,
    written: u64,
    most: u64,
}

const BACK: usize = 32 << 10;

impl<W: Write> Window<W> {
    fn room(&mut self, more: usize) -> Fallible<()> {
        if self.written + (self.kept.len() + more) as u64 > self.most + BACK as u64 {
            return Err(DAMAGED.into()); // longer than the archive says
        }
        if self.kept.len() + more > self.kept.capacity() {
            self.flush(BACK)?;
        }
        Ok(())
    }

    /// Writes all but the last bytes, which are kept.
    fn flush(&mut self, keep: usize) -> Fallible<()> {
        let done = self.kept.len().saturating_sub(keep);
        self.to.write_all(&self.kept[..done]).map_err(|e| e.to_string())?;
        self.written += done as u64;
        self.kept.drain(..done);
        Ok(())
    }
}

const LENGTHS: [(u16, u32); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];

/// Writes what the packed bytes stand for, which must be `size` bytes.
pub fn inflate(from: impl Read, to: impl Write, size: u64) -> Fallible<()> {
    let part = vec![0; 1 << 16];
    let mut b = Bits { from, part, at: 0, end: 0, bits: 0, count: 0, beyond: 0 };
    let mut w = Window { to, kept: Vec::with_capacity(1 << 20), written: 0, most: size };
    loop {
        let last = b.take(1)? == 1;
        match b.take(2)? {
            0 => {
                b.drop(b.count % 8);
                let length = b.take(16)?;
                if length != !b.take(16)? & 0xffff {
                    return Err(DAMAGED.into());
                }
                for _ in 0..length {
                    w.room(1)?;
                    w.kept.push(b.take(8)? as u8);
                }
            }
            1 => {
                let mut lengths = [8u8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                texts(&mut b, &mut w, &Codes::new(&lengths)?, &Codes::new(&[5; 30])?)?;
            }
            2 => {
                let (many, far) = (b.take(5)? as usize + 257, b.take(5)? as usize + 1);
                let mut lengths = [0u8; 19];
                const ORDER: [usize; 19] =
                    [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                for i in 0..b.take(4)? as usize + 4 {
                    lengths[ORDER[i]] = b.take(3)? as u8;
                }
                let codes = Codes::new(&lengths)?;
                let mut lengths: Vec<u8> = vec![];
                while lengths.len() < many + far {
                    let (value, count) = match b.code(&codes)? {
                        16 => {
                            let before = *lengths.last().ok_or(DAMAGED)?;
                            (before, 3 + b.take(2)?)
                        }
                        17 => (0, 3 + b.take(3)?),
                        18 => (0, 11 + b.take(7)?),
                        length => (length as u8, 1),
                    };
                    lengths.extend((0..count).map(|_| value));
                }
                if lengths.len() > many + far || many > 286 {
                    return Err(DAMAGED.into());
                }
                let (many, far) = lengths.split_at(many);
                texts(&mut b, &mut w, &Codes::new(many)?, &Codes::new(far)?)?;
            }
            _ => return Err(DAMAGED.into()),
        }
        if last {
            w.flush(0)?;
            b.fill()?;
            return if w.written == size { Ok(()) } else { Err(DAMAGED.into()) };
        }
    }
}

fn texts<R: Read, W: Write>(
    b: &mut Bits<R>,
    w: &mut Window<W>,
    many: &Codes,
    far: &Codes,
) -> Fallible<()> {
    loop {
        let value = b.code(many)?;
        w.room(258)?;
        match value {
            0..256 => w.kept.push(value as u8),
            256 => return Ok(()),
            _ => {
                let (length, more) = *LENGTHS.get(value as usize - 257).ok_or(DAMAGED)?;
                let length = usize::from(length) + b.take(more)? as usize;
                let code = u32::from(b.code(far)?);
                let back = match code {
                    0..4 => code + 1,
                    4..30 => {
                        let more = code / 2 - 1;
                        ((2 + code % 2) << more) + 1 + b.take(more)?
                    }
                    _ => return Err(DAMAGED.into()),
                } as usize;
                let from = w.kept.len().checked_sub(back).ok_or(DAMAGED)?;
                if back >= length {
                    w.kept.extend_from_within(from..from + length);
                } else {
                    (0..length).for_each(|i| w.kept.push(w.kept[from + i]));
                }
            }
        }
    }
}

/// Finds `name` in a zip archive and writes it, without its size if that is wrong.
pub fn unpack(zip: &mut (impl Read + Seek), name: &str, to: impl Write) -> Fallible<()> {
    let io = |e: std::io::Error| e.to_string();
    let short = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let long = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    // the list of files is at the end, before a comment of at most 64 kB
    let size = zip.seek(SeekFrom::End(0)).map_err(io)?;
    let tail = size.min(22 + 65_535);
    zip.seek(SeekFrom::End(-(tail as i64))).map_err(io)?;
    let mut end = vec![0; tail as usize];
    zip.read_exact(&mut end).map_err(io)?;
    let at = end.windows(22).rposition(|w| w.starts_with(b"PK\x05\x06")).ok_or(DAMAGED)?;
    let end = &end[at..];
    let mut list = vec![0; (long(end, 12) as usize).min(64 << 20)];
    zip.seek(SeekFrom::Start(u64::from(long(end, 16)))).map_err(io)?;
    zip.read_exact(&mut list).map_err(io)?;
    let mut rest = &list[..];
    while rest.len() >= 46 && rest.starts_with(b"PK\x01\x02") {
        let [names, more, notes] = [28, 30, 32].map(|at| usize::from(short(rest, at)));
        let whole = 46 + names + more + notes;
        if rest.len() < whole {
            break;
        }
        if &rest[46..46 + names] != name.as_bytes() {
            rest = &rest[whole..];
            continue;
        }
        let (way, packed, size) = (short(rest, 10), long(rest, 20), long(rest, 24));
        let mut head = [0; 30];
        zip.seek(SeekFrom::Start(u64::from(long(rest, 42)))).map_err(io)?;
        zip.read_exact(&mut head).map_err(io)?;
        if !head.starts_with(b"PK\x03\x04") {
            break;
        }
        let skip = i64::from(short(&head, 26)) + i64::from(short(&head, 28));
        zip.seek(SeekFrom::Current(skip)).map_err(io)?;
        let mut from = zip.take(u64::from(packed));
        return match way {
            0 if packed == size => {
                let mut to = to;
                let count = std::io::copy(&mut from, &mut to).map_err(io)?;
                if count == u64::from(size) { Ok(()) } else { Err(DAMAGED.into()) }
            }
            8 => inflate(from, to, u64::from(size)),
            _ => Err("the archive is packed in an unknown way".into()),
        };
    }
    Err(format!("the archive has no {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha;

    /// Made by Python's zipfile: a file with every kind of block, and one that is not packed.
    const ZIP: &[u8] = include_bytes!("../data/test.zip");

    fn get(name: &str) -> Fallible<Vec<u8>> {
        let mut out = vec![];
        unpack(&mut std::io::Cursor::new(ZIP), name, &mut out).map(|()| out)
    }

    #[test]
    fn takes_files_out_of_an_archive() {
        assert_eq!(get("plain.txt").unwrap(), b"not packed");
        assert_eq!(get("empty.txt").unwrap(), b"");
        // numbers that repeat, near and far, and ones that do not
        let mut x = 1u32;
        let noise = (0..70_000).map(|i| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            if i / 5000 % 2 == 0 { (x >> 16) as u8 } else { (i / 7 % 251) as u8 }
        });
        let noise: Vec<u8> = noise.collect();
        let whole = [&noise[..], &noise[..40_000], b"the end"].concat();
        assert_eq!(sha::hex(&get("sub/packed.bin").unwrap()), sha::hex(&whole));
        assert_eq!(get("small.txt").unwrap(), b"aaaaaaaaaaaaaaaaaaaaaaaabc");
        assert!(get("none").is_err());
    }

    #[test]
    fn damage_ends_in_an_error_and_never_in_a_crash() {
        let whole = get("sub/packed.bin").unwrap();
        for at in (0..ZIP.len()).step_by(37) {
            let mut zip = ZIP.to_vec();
            zip[at] ^= 0x55;
            let mut out = vec![];
            let done = unpack(&mut std::io::Cursor::new(&zip), "sub/packed.bin", &mut out);
            assert!(done.is_err() || out.len() == whole.len(), "at {at}");
        }
        for end in (0..ZIP.len()).step_by(101) {
            let mut zip = std::io::Cursor::new(&ZIP[..end]);
            assert!(unpack(&mut zip, "small.txt", &mut vec![]).is_err());
        }
        assert!(inflate(&[][..], &mut vec![], 0).is_err());
    }
}
