//! Percentiles, and how far a result could be off by chance.

/// As numpy's: between two values it takes a part of both. NaN without values.
pub fn percentile(values: &[f64], percent: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let Some(last) = sorted.len().checked_sub(1) else { return f64::NAN };
    let at = last as f64 * percent / 100.0;
    let (low, part) = (at as usize, at.fract());
    let (a, b) = (sorted[low], sorted[(low + 1).min(last)]);
    if part >= 0.5 { b - (b - a) * (1.0 - part) } else { a + (b - a) * part }
}

pub fn median(values: &[f64]) -> f64 {
    percentile(values, 50.0)
}

pub fn largest(values: &[f64]) -> f64 {
    values.iter().copied().fold(f64::NAN, f64::max)
}

/// Whether two series go up and down together: 1 always, -1 the opposite, 0 not at all.
pub fn link(a: &[f64], b: &[f64]) -> f64 {
    let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len() as f64;
    let (ma, mb) = (mean(a), mean(b));
    let sum = |f: &dyn Fn(f64, f64) -> f64| -> f64 {
        a.iter().zip(b).map(|(x, y)| f(x - ma, y - mb)).sum()
    };
    let spread = (sum(&|x, _| x * x) * sum(&|_, y| y * y)).sqrt();
    if spread > 0.0 { sum(&|x, y| x * y) / spread } else { 0.0 }
}

/// Fewer groups than this say nothing about chance.
pub const FEW: usize = 5;
const DRAWS: usize = 2000;

/// Draws whole groups (speakers or recordings) again and again, and returns the range that holds
/// 95% of the outcomes for each number `measure` gives. Phrases of one speaker are alike, so
/// drawing phrases would make the range too small. None: too few groups.
pub fn ranges<const N: usize>(
    groups: usize,
    measure: impl Fn(&[usize]) -> [f64; N],
) -> Option<[(f64, f64); N]> {
    if groups < FEW {
        return None;
    }
    let mut state = 1u64; // always the same draws, so a report can be repeated
    let mut draw = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let x = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ (x >> 31)) % groups as u64) as usize
    };
    let mut outcomes = vec![];
    for _ in 0..DRAWS {
        let picked: Vec<usize> = (0..groups).map(|_| draw()).collect();
        outcomes.push(measure(&picked));
    }
    let range = |i: usize| {
        let all: Vec<f64> = outcomes.iter().map(|o| o[i]).collect();
        (percentile(&all, 2.5), percentile(&all, 97.5))
    };
    Some(std::array::from_fn(range))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_as_numpy() {
        let x = [30.0, 10.0, 20.0, 40.0];
        assert_eq!((median(&x), percentile(&x, 0.0), percentile(&x, 100.0)), (25.0, 10.0, 40.0));
        assert!((percentile(&x, 95.0) - 38.5).abs() < 1e-12);
        assert!(median(&[]).is_nan() && largest(&[]).is_nan());
    }

    #[test]
    fn links() {
        assert!((link(&[1.0, 2.0, 3.0], &[6.0, 4.0, 2.0]) + 1.0).abs() < 1e-12);
        assert_eq!(link(&[1.0, 2.0], &[3.0, 3.0]), 0.0);
    }

    #[test]
    fn ranges_come_from_groups() {
        let mean = |values: [f64; 10]| {
            ranges(10, move |g| [g.iter().map(|&i| values[i]).sum::<f64>() / 10.0]).unwrap()[0]
        };
        assert_eq!(mean([3.0; 10]), (3.0, 3.0));
        let (low, high) = mean([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        assert!((2.4..3.1).contains(&low) && (5.9..6.6).contains(&high), "{low} {high}");
        assert!(ranges(4, |_| [0.0]).is_none());
    }
}
