//! The model's weights: read from a safetensors file and laid out as kernels.cu wants them.

use crate::gpu::{Error, Result, fail};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Rounds to the nearest bfloat16, as the graphics card does.
pub fn round16(x: f32) -> u16 {
    let b = x.to_bits();
    ((b as u64 + 0x7fff + (b >> 16 & 1) as u64) >> 16) as u16
}

pub fn wide(x: u16) -> f32 {
    f32::from_bits((x as u32) << 16)
}

/// Rows of bfloat16 numbers.
pub struct Matrix {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<u16>,
}

impl Matrix {
    pub fn row(&self, i: usize) -> &[u16] {
        &self.data[i * self.cols..][..self.cols]
    }

    pub fn iter(&self) -> impl Iterator<Item = &[u16]> {
        self.data.chunks_exact(self.cols)
    }

    pub fn wide(&self) -> Vec<f32> {
        self.data.iter().map(|&x| wide(x)).collect()
    }
}

/// Where a number lies in a matrix of tiles that is `across` tiles wide (see kernels.cu).
pub fn place(row: usize, col: usize, across: usize) -> usize {
    let tile = (row / 16 * across + col / 16) * 32 + (row % 8) * 4 + col % 8 / 2;
    (tile * 4 + row % 16 / 8 + col % 16 / 8 * 2) * 2 + col % 2
}

/// Rows, from any number of matrices, as tiles of 16 x 16.
pub fn tiled<'a>(rows: impl IntoIterator<Item = &'a [u16]>) -> Vec<u16> {
    let rows: Vec<&[u16]> = rows.into_iter().collect();
    let across = rows[0].len().div_ceil(16);
    let mut out = vec![0; rows.len().div_ceil(16) * across * 256];
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let part = rows.len().div_ceil(16).div_ceil(workers);
    std::thread::scope(|s| {
        for (out, rows) in out.chunks_mut(part * across * 256).zip(rows.chunks(part * 16)) {
            s.spawn(move || {
                for (i, row) in rows.iter().enumerate() {
                    for (j, x) in row.iter().enumerate() {
                        out[place(i, j, across)] = *x;
                    }
                }
            });
        }
    });
    out
}

/// Two matrices in turns of 8 rows: what decides, then what is let through.
pub fn in_turns<'a>(gate: &'a [u16], value: &'a [u16], cols: usize) -> Vec<&'a [u16]> {
    let rows = gate.len() / cols;
    let row = |of: &'a [u16], i: usize| &of[i * cols..][..cols];
    (0..rows)
        .step_by(8)
        .flat_map(|at| {
            let rows = at..at + 8;
            rows.clone().map(move |i| row(gate, i)).chain(rows.map(move |i| row(value, i)))
        })
        .collect()
}

pub struct Weights {
    file: File,
    start: u64,
    list: HashMap<String, (Vec<usize>, u64)>,
}

impl Weights {
    pub fn open(path: &Path) -> Result<Weights> {
        let say = |e: String| Error(format!("{}: {e}", path.display()));
        let mut file = File::open(path).map_err(|e| say(e.to_string()))?;
        let bytes = file.metadata()?.len();
        let mut size = [0; 8];
        file.read_exact(&mut size).map_err(|e| say(e.to_string()))?;
        let size = u64::from_le_bytes(size);
        if size > bytes.saturating_sub(8) || size > 100 << 20 {
            return Err(say("not a safetensors file".into()));
        }
        let mut head = vec![0; size as usize];
        file.read_exact(&mut head)?;
        let head: Value = serde_json::from_slice(&head).map_err(|e| say(e.to_string()))?;
        let (mut list, start) = (HashMap::new(), 8 + size);
        for (name, x) in head.as_object().into_iter().flatten() {
            if x["dtype"] != "BF16" {
                continue;
            }
            let shape: Option<Vec<usize>> = x["shape"].as_array().and_then(|s| {
                s.iter().map(|n| n.as_u64().and_then(|n| usize::try_from(n).ok())).collect()
            });
            let ends = (x["data_offsets"][0].as_u64(), x["data_offsets"][1].as_u64());
            let (Some(shape), (Some(a), Some(b))) = (shape, ends) else {
                return Err(say(format!("{name} is damaged")));
            };
            let count = shape.iter().try_fold(2u64, |n, &m| n.checked_mul(m as u64));
            if b.checked_sub(a) != count || b > bytes - start {
                return Err(say(format!("{name} is damaged")));
            }
            list.insert(name.clone(), (shape, a));
        }
        Ok(Weights { file, start, list })
    }

    /// The tensor `name`, which must have this many rows and as many numbers in each.
    pub fn get(&mut self, name: &str, rows: usize, cols: usize) -> Result<Matrix> {
        let Some((shape, at)) = self.list.get(name) else {
            return fail(format!("the model has no {name}"));
        };
        let there: usize = shape.iter().product();
        if there != rows * cols || shape.first().is_some_and(|&n| n != rows && rows != 1) {
            return fail(format!("{name} is {shape:?}, not {rows} x {cols}"));
        }
        let mut bytes = vec![0; there * 2];
        self.file.seek(SeekFrom::Start(self.start + at))?;
        self.file.read_exact(&mut bytes)?;
        let data = bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        Ok(Matrix { rows, cols, data })
    }

    /// A tensor as one row of float32 numbers.
    pub fn floats(&mut self, name: &str, count: usize) -> Result<Vec<f32>> {
        Ok(self.get(name, 1, count)?.wide())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::io::Write;
    use std::path::PathBuf;

    // Each case owns a tiny fixture, removed even when an assertion fails.
    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str, bytes: &[u8]) -> Self {
            let path = std::env::temp_dir()
                .join(format!("murmur-weights-{}-{name}.safetensors", std::process::id()));
            let mut file = File::create_new(&path).unwrap();
            let fixture = Self(path);
            let written = file.write_all(bytes);
            drop(file);
            written.unwrap();
            fixture
        }

        fn refused(&self) -> String {
            let error = Weights::open(&self.0).err().expect("damaged file was accepted");
            let message = error.to_string();
            assert!(message.starts_with(&format!("{}: ", self.0.display())), "{message}");
            message
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn encoded(head: &str, data: &[u8]) -> Vec<u8> {
        let mut bytes = (head.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(head.as_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn names_an_empty_file() {
        Fixture::new("empty", &[]).refused();
    }

    #[test]
    fn names_a_short_size_word() {
        Fixture::new("short", &[1, 2, 3]).refused();
    }

    #[test]
    fn refuses_header_past_end() {
        let file = Fixture::new("length", &20u64.to_le_bytes());
        assert!(file.refused().contains("not a safetensors file"));
    }

    #[test]
    fn refuses_non_json_header() {
        Fixture::new("not-json", &encoded("not JSON", &[])).refused();
    }

    #[test]
    fn refuses_offsets_past_end() {
        let head = r#"{"x":{"dtype":"BF16","shape":[1,2],"data_offsets":[0,4]}}"#;
        let file = Fixture::new("offsets", &encoded(head, &[0, 1]));
        assert!(file.refused().contains("x is damaged"));
    }

    #[test]
    fn refuses_a_shape_that_does_not_match_offsets() {
        let head = r#"{"x":{"dtype":"BF16","shape":[1,3],"data_offsets":[0,4]}}"#;
        let file = Fixture::new("shape", &encoded(head, &[0, 1, 2, 3]));
        assert!(file.refused().contains("x is damaged"));
    }

    #[test]
    fn opens_a_valid_tensor() {
        let head = r#"{"x":{"dtype":"BF16","shape":[1,2],"data_offsets":[0,4]}}"#;
        let file = Fixture::new("valid", &encoded(head, &[0x80, 0x3f, 0, 0x40]));
        let mut weights = Weights::open(&file.0).unwrap();
        assert_eq!(weights.floats("x", 2).unwrap(), [1.0, 2.0]);
    }

    #[test]
    fn rounds_to_even() {
        for (x, y) in
            [(1.0, 1.0), (1.0 + 1.0 / 256.0, 1.0), (1.0 + 3.0 / 256.0, 1.015625), (-3.1, -3.09375)]
        {
            assert_eq!(wide(round16(x)), y);
        }
        assert_eq!(wide(round16(f32::INFINITY)), f32::INFINITY);
    }

    #[test]
    fn every_number_has_its_own_place() {
        let rows: Vec<Vec<u16>> = (0..32).map(|i| (0..48).map(|j| i * 48 + j).collect()).collect();
        let mut t = tiled(rows.iter().map(|r| &r[..]));
        assert_eq!(t[place(17, 35, 3)], 17 * 48 + 35);
        t.sort();
        assert_eq!(t, (0..32 * 48).collect::<Vec<u16>>());
    }

    #[test]
    fn gates_and_values_take_turns() {
        let (g, v): (Vec<u16>, Vec<u16>) = ((0..16).collect(), (100..116).collect());
        let order: Vec<u16> = in_turns(&g, &v, 1).iter().map(|r| r[0]).collect();
        assert_eq!(order[..9], [0, 1, 2, 3, 4, 5, 6, 7, 100]);
        assert_eq!(order[15..18], [107, 8, 9]);
    }
}
