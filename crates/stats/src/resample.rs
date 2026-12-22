//! Resampling, by the percentile method, on the kernel's seeded generator: the same seed
//! gives the same interval (§08 "Interval": 80% from resampling the runs plus the
//! calibration error; "Promotion": the paired gap in Brier score clear of zero at 90%).

use kernel::engine::Rng;
use kernel::questions::quantile;
use statrs::distribution::{ContinuousCDF, Normal};

/// The share an interval on a choice's outcome is meant to hold.
pub const INTERVAL_LEVEL: f64 = 0.8;
/// The share the paired-gap interval for promotion is meant to hold.
pub const PROMOTION_LEVEL: f64 = 0.9;
/// Resamples drawn when a caller has no reason to pick another number.
pub const RESAMPLES: usize = 4_000;

/// A central interval around an estimate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub low: f64,
    pub estimate: f64,
    pub high: f64,
}

impl Interval {
    /// Zero lies outside it.
    pub fn clear_of_zero(&self) -> bool {
        self.low > 0.0 || self.high < 0.0
    }
}

/// The percentile interval of a statistic over `resamples` resamples of `n` items drawn
/// with replacement. The statistic is given the indices of one resample.
pub fn percentile_interval(
    n: usize,
    statistic: impl Fn(&mut dyn Iterator<Item = usize>) -> f64,
    level: f64,
    resamples: usize,
    seed: u64,
) -> Result<Interval, String> {
    if n == 0 || resamples == 0 {
        return Err("resampling needs at least one item and one resample".into());
    }
    if !(level > 0.0 && level < 1.0) {
        return Err("an interval's level is between 0 and 1".into());
    }
    let mut rng = Rng::new(seed, 0);
    let mut values: Vec<f64> = (0..resamples)
        .map(|_| {
            let mut draws = (0..n).map(|_| ((rng.unit() * n as f64) as usize).min(n - 1));
            statistic(&mut draws)
        })
        .collect();
    values.sort_by(f64::total_cmp);
    Ok(Interval {
        low: quantile(&values, (1.0 - level) / 2.0),
        estimate: statistic(&mut (0..n)),
        high: quantile(&values, (1.0 + level) / 2.0),
    })
}

/// The interval on a mean.
pub fn mean_interval(
    values: &[f64],
    level: f64,
    resamples: usize,
    seed: u64,
) -> Result<Interval, String> {
    let n = values.len();
    percentile_interval(
        n,
        |idx| idx.map(|i| values[i]).sum::<f64>() / n as f64,
        level,
        resamples,
        seed,
    )
}

/// The interval on the share of runs that ended one way, widened on each side by the
/// calibration error on past forecasts, and kept within 0 to 1.
pub fn share_interval(
    hits: &[bool],
    calibration_error: f64,
    level: f64,
    resamples: usize,
    seed: u64,
) -> Result<Interval, String> {
    let values: Vec<f64> = hits.iter().map(|h| f64::from(u8::from(*h))).collect();
    let mut i = mean_interval(&values, level, resamples, seed)?;
    // Resampling a unanimous batch can only repeat the same observation.
    // At either boundary use the limit for zero observations of the other
    // outcome.
    if i.estimate == 0.0 || i.estimate == 1.0 {
        let width = upper_limit(0.0, hits.len() as f64, level);
        if i.estimate == 0.0 {
            i.high = width;
        } else {
            i.low = 1.0 - width;
        }
    }
    Ok(Interval {
        low: (i.low - calibration_error).max(0.0),
        estimate: i.estimate,
        high: (i.high + calibration_error).min(1.0),
    })
}

/// The interval on a share counted in `n` tries, `hits` of which came out one way: the
/// Wilson limits with continuity correction (Newcombe 1998), which hold for few tries.
pub fn counted_interval(hits: u32, n: u32, level: f64) -> Result<Interval, String> {
    if n == 0 || hits > n {
        return Err("a share is counted in at least one try, and no more hits than tries".into());
    }
    let (hits, n) = (f64::from(hits), f64::from(n));
    Ok(Interval {
        low: 1.0 - upper_limit(n - hits, n, level),
        estimate: hits / n,
        high: upper_limit(hits, n, level),
    })
}

/// The upper Wilson limit with continuity correction: the upper root p of
/// (n*p - hits - 1/2)^2 = z^2 * n*p*(1-p), and 1 when every try was a hit.
fn upper_limit(hits: f64, n: f64, level: f64) -> f64 {
    if hits >= n {
        return 1.0;
    }
    let z = -Normal::standard().inverse_cdf((1.0 - level) / 2.0);
    let z2 = z * z;
    let root = z * (z2 + 2.0 - 1.0 / n + 4.0 * hits * (n - hits - 1.0) / n).sqrt();
    ((2.0 * hits + 1.0 + z2 + root) / (2.0 * (n + z2))).min(1.0)
}

/// The paired gap: the interval on the mean of `a - b` over the same forecasts,
/// resampling forecasts, not scores. With Brier scores of the step below as `a` and of
/// the step above as `b`, a gap clear of zero and above it means the step above scores
/// better.
pub fn paired_gap(
    a: &[f64],
    b: &[f64],
    level: f64,
    resamples: usize,
    seed: u64,
) -> Result<Interval, String> {
    if a.len() != b.len() {
        return Err("a paired gap needs both scores for every forecast".into());
    }
    let gaps: Vec<f64> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    mean_interval(&gaps, level, resamples, seed)
}
