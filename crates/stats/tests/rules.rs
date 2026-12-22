//! The rules around the numbers: resampling replays from its seed, the interval on a
//! share is widened by the calibration error, and shrinking always narrows the gaps
//! between choices (§08 "Interval", "Shrinking").

use std::collections::BTreeMap;

use kernel::questions::{Distribution, Quantile};
use proptest::prelude::*;
use stats::resample::{counted_interval, mean_interval, paired_gap, share_interval};
use stats::shrink::{shrink, shrink_distribution, weight};

#[test]
fn the_same_seed_gives_the_same_interval() {
    let values: Vec<f64> = (0..30).map(|i| ((i * 37) % 11) as f64).collect();
    let a = mean_interval(&values, 0.8, 500, 42).unwrap();
    assert_eq!(a, mean_interval(&values, 0.8, 500, 42).unwrap());
    assert_ne!(
        a,
        mean_interval(&values, 0.8, 500, 43).unwrap(),
        "the seed is used"
    );
    assert!(a.low < a.estimate && a.estimate < a.high);
}

#[test]
fn a_share_interval_is_widened_by_the_calibration_error_and_kept_within_0_and_1() {
    let hits: Vec<bool> = (0..40).map(|i| i % 4 != 0).collect();
    let plain = share_interval(&hits, 0.0, 0.8, 2_000, 1).unwrap();
    let wide = share_interval(&hits, 0.06, 0.8, 2_000, 1).unwrap();
    assert_eq!(plain.estimate, 0.75);
    assert!((wide.low - (plain.low - 0.06)).abs() < 1e-12);
    assert!((wide.high - (plain.high + 0.06)).abs() < 1e-12);
    let all = share_interval(&[true; 40], 0.06, 0.8, 2_000, 1).unwrap();
    let yes = share_interval(&[true; 40], 0.0, 0.8, 2_000, 1).unwrap();
    let no = share_interval(&[false; 40], 0.0, 0.8, 2_000, 1).unwrap();
    assert_eq!((yes.high, no.low), (1.0, 0.0));
    assert!((0.05..0.07).contains(&no.high), "{no:?}");
    assert!((1.0 - yes.low - no.high).abs() < 1e-12);
    assert!((all.low - (yes.low - 0.06)).abs() < 1e-12);
    assert_eq!(all.high, 1.0);
}

/// Whatever the true share is, the interval on a count holds it, with a single try too:
/// summed exactly over every count that many tries can give. At 99% it is short by two
/// points at most, for a share near 0 or 1.
#[test]
fn the_interval_on_a_count_holds_the_true_share_with_few_tries() {
    for n in [1_u32, 2, 5, 20, 30] {
        for percent in 1..100 {
            let p = f64::from(percent) / 100.0;
            let (mut chance, mut held) = ((1.0 - p).powi(n as i32), 0.0);
            for hits in 0..=n {
                let i = counted_interval(hits, n, 0.99).unwrap();
                if (i.low..=i.high).contains(&p) {
                    held += chance;
                }
                chance *= f64::from(n - hits) / f64::from(hits + 1) * p / (1.0 - p);
            }
            assert!(held > 0.969, "{n} tries at {p}: held {held}");
        }
    }
    // And it is no wider than that takes.
    let most = counted_interval(19, 20, 0.99).unwrap();
    assert_eq!(most.estimate, 0.95);
    assert!((0.65..0.651).contains(&most.low), "{most:?}");
    assert!((0.998..1.0).contains(&most.high), "{most:?}");
    assert!(counted_interval(0, 0, 0.99).is_err());
}

#[test]
fn a_gap_that_is_noise_is_not_clear_of_zero() {
    let a: Vec<f64> = (0..60).map(|i| ((i * 7) % 13) as f64 / 13.0).collect();
    let b: Vec<f64> = a.iter().rev().copied().collect();
    let gap = paired_gap(&a, &b, 0.9, 4_000, 3).unwrap();
    assert!(!gap.clear_of_zero(), "{gap:?}");
}

#[test]
fn shrinking_weighs_the_anchor_by_20_over_20_plus_scored() {
    assert_eq!(weight(0), 1.0);
    assert_eq!(weight(20), 0.5);
    assert_eq!(weight(60), 0.25);
    assert_eq!(shrink(0.9, 0.5, 20), 0.7);
}

fn outcomes(yes: f64) -> Distribution {
    Distribution::Outcomes(BTreeMap::from([
        ("yes".to_owned(), yes),
        ("no".to_owned(), 1.0 - yes),
    ]))
}

proptest! {
    #[test]
    fn shrinking_narrows_every_gap_between_choices(
        a in 0.0f64..1.0, b in 0.0f64..1.0, anchor in 0.0f64..1.0, scored in 0usize..10_000,
    ) {
        let gap = (shrink(a, anchor, scored) - shrink(b, anchor, scored)).abs();
        prop_assert!(gap <= (a - b).abs() + 1e-15);
        prop_assert!(gap <= (a - b).abs() * (1.0 - weight(scored)) + 1e-12);
    }

    #[test]
    fn a_shrunk_forecast_is_still_a_forecast(yes in 0.0f64..1.0, anchor in 0.0f64..1.0, scored in 0usize..500) {
        let Distribution::Outcomes(p) = shrink_distribution(&outcomes(yes), &outcomes(anchor), scored).unwrap() else {
            unreachable!()
        };
        prop_assert!((p.values().sum::<f64>() - 1.0).abs() < 1e-12);
    }
}

#[test]
fn shrinking_refuses_an_anchor_of_another_shape() {
    let days = |v: f64| Distribution::Quantiles {
        unit: "days".into(),
        points: vec![Quantile {
            level: 0.5,
            value: v,
        }],
    };
    assert!(shrink_distribution(&outcomes(0.5), &days(3.0), 4).is_err());
    let shrunk = shrink_distribution(&days(9.0), &days(3.0), 20).unwrap();
    assert_eq!(shrunk, days(6.0));
}
