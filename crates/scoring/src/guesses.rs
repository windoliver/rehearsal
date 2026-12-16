//! Your own guesses beside the simulation (#257; design, Vaccaro 2024: track whether
//! you or the app did better).
//!
//! With the Ledger's switch on, Compare asks how likely you think the goal of a yes or no
//! question is before it shows the shares. When you take a choice, the simulation's
//! forecast for that question is committed to the ledger; your guess is kept beside it,
//! never in the ledger, so it never feeds an anchor, a baseline or a track record.
//!
//! When the question settles, the guess is scored by the same rule as the forecast, on
//! the row that stands now: a correction rescores it. From [`ENOUGH`] scored guesses on,
//! [`tally`] puts your mean score beside the simulation's and your past frequency's, over
//! the same questions.

use std::collections::BTreeSet;

use kernel::ledger::{Loss, score};
use kernel::nouns::ForecastId;
use kernel::questions::Distribution;

use crate::ledger::{Ledger, PAST_FREQUENCY, is_live};

/// From this many scored guesses on, the Ledger shows them side by side.
pub const ENOUGH: usize = 10;

/// Your guess, paired with the forecast the simulation committed for the same question.
#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    pub forecast: ForecastId,
    /// What you said, over the question's outcomes.
    pub said: Distribution,
}

/// Your scored guesses.
#[derive(Clone, Debug, PartialEq)]
pub struct Tally {
    /// Guesses whose question settled and was scored with its past-frequency baseline.
    pub scored: usize,
    /// The mean scores over those guesses, once there are [`ENOUGH`].
    pub side_by_side: Option<SideBySide>,
}

/// Mean scores over the same questions, by the rule the simulation was scored on. Lower
/// is closer to what happened.
#[derive(Clone, Debug, PartialEq)]
pub struct SideBySide {
    pub you: f64,
    pub simulation: f64,
    pub past_frequency: f64,
}

/// Each guess's score, the simulation's and the past frequency's on the same row, for the
/// guesses whose question has settled and been scored. A forecast counts once.
fn scores(ledger: &Ledger, guesses: &[Guess]) -> Vec<(f64, f64, f64)> {
    let mut seen = BTreeSet::new();
    guesses
        .iter()
        .filter(|g| seen.insert(&g.forecast))
        .filter_map(|g| {
            let f = ledger.forecasts().iter().find(|f| f.id == g.forecast)?;
            if !is_live(f) {
                return None;
            }
            let (_, value, Some(s)) = ledger.valued(&g.forecast)? else {
                return None;
            };
            let (rule, Loss::Number(you)) = score(&g.said, value)? else {
                return None;
            };
            if rule != s.rule {
                return None;
            }
            Some((
                you,
                s.value.as_number()?,
                s.baselines.get(PAST_FREQUENCY)?.as_number()?,
            ))
        })
        .collect()
}

/// Your guesses scored, and from [`ENOUGH`] on, side by side with the simulation and
/// your past frequency.
pub fn tally(ledger: &Ledger, guesses: &[Guess]) -> Tally {
    let scored = scores(ledger, guesses);
    let n = scored.len();
    let mean = |f: fn(&(f64, f64, f64)) -> f64| scored.iter().map(f).sum::<f64>() / n as f64;
    Tally {
        scored: n,
        side_by_side: (n >= ENOUGH).then(|| SideBySide {
            you: mean(|s| s.0),
            simulation: mean(|s| s.1),
            past_frequency: mean(|s| s.2),
        }),
    }
}
