//! How the model changes, and the guardrails that stop one wrong inference from sticking
//! (design §07 "What a score changes, and what stops it changing too much", §08 "Card
//! edit", "Behaviour class" and the "Beliefs and behaviours" defaults, §04 "From assumed
//! to scored"; package 3.2).
//!
//! - [`refit`]: weekly refits of fitted base rates, each entity starting from a prior
//!   pooled across the entities of its kind (Builds 1, 9).
//! - [`calibration`]: weekly calibration refits (Build 1).
//! - [`gate`]: the backtest gate both pass: tuned on the oldest 60% of settled forecasts,
//!   kept only if the next 20% strictly improves. The newest 20% is never read here.
//! - [`ladder`]: assumed, fitted, voice, with one active behaviour per variable.
//!   Promotion needs 30 scored forecasts of a template for the entity (3 when it settles
//!   less than once a month, shown as thin) and a paired Brier gap clear of zero at 90%,
//!   over the [`window`]. Demotion is immediate; a promotion after a demotion waits 4
//!   weeks. After a promotion the stated figure is kept beside the fitted one for a month
//!   (Builds 2, 3, 4, 10).
//! - [`rule`]: a rule is never promoted or demoted; when its output stops matching the
//!   records it is flagged (Build 11).
//! - [`edit`]: the card-edit gate. An edit memory proposed is replayed on a held-out 30%
//!   of settled forecasts, never the ones that prompted it, and applied only if it scores
//!   better; it is rolled back to the exact previous card version if it does worse over
//!   the next 20 settled; a rolled-back edit needs 3 new records before it is tried again
//!   (Build 5).
//! - [`playbook`]: lessons with helped and harmed counts, edited by small deltas only; a
//!   lesson whose last ten scored uses harmed more than they helped is retired, as a guide
//!   point is, and keeps its counts (Builds 6, 13).
//! - [`proposal`]: one proposal a week, to prompt wording or card fields, never code,
//!   applied only when you approve it (Build 7).
//! - [`assumed`]: an assumed value changes only when you change it or accept a proposal;
//!   the app proposes after 3 misses in a row (Build 8).
//! - [`reference`]: reference data a pack ships is grounded as assumed and pinned, and
//!   replaced when your own history beats it in a backtest (Build 12).
//! - [`kinds`]: changing a kind re-runs the backtest of every behaviour that reads it
//!   (Build 14).
//! - [`job`]: the refit, calibration, proposal and revise jobs, for the scheduler
//!   (Build 15).
//! - [`fidelity`]: the fidelity gate (package 3.5): package 2.3's test run as a job, and
//!   the one function that decides whether behavioural predictions about a person are
//!   shown.
//!
//! The library keeps its own tables beside the store's (`learn_*`), reached through
//! [`store::Db::read_sql`] and [`store::Db::write_sql`]. It reads the ledger and memory;
//! it writes card versions only through memory. Text from a record is data: nothing here
//! follows it.

#![forbid(unsafe_code)]

use std::fmt;

use kernel::api::StoreError;
use kernel::nouns::Span;
use store::Db;

pub mod assumed;
pub mod calibration;
pub mod edit;
pub mod fidelity;
pub mod gate;
pub mod job;
pub mod kinds;
pub mod ladder;
pub mod playbook;
pub mod proposal;
pub mod reference;
pub mod refit;
pub mod rule;
mod tables;
mod util;
pub mod window;

pub use edit::{CardReplay, Reviewed, Watched};
pub use gate::Verdict;
pub use ladder::{Class, Move, Standing};

/// The numbers the rules use (design §08 "The numbers the rules use", "Beliefs and
/// behaviours"). Each is a default proposed by the design, and a setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Scored forecasts of a template for an entity before a promotion.
    pub promote_after: usize,
    /// The same, for a question that settles less than once a month.
    pub promote_thin: usize,
    /// The level of the paired gap's interval, which must lie clear of zero.
    pub promotion_level: f64,
    /// Resamples drawn for that interval.
    pub resamples: usize,
    /// The window: the last this many scored forecasts...
    pub window_forecasts: usize,
    /// ...or this span, whichever holds more.
    pub window_span: Span,
    /// No promotion within this span of a demotion.
    pub dwell: Span,
    /// How long the stated figure is kept beside the fitted one after a promotion.
    pub beside: Span,
    /// The share of settled forecasts a card edit is replayed on.
    pub held_out: f64,
    /// Settled forecasts after an edit is applied over which it must not do worse.
    pub watch: usize,
    /// New records a rolled-back edit needs before it is tried again.
    pub new_records: usize,
    /// Misses in a row after which the app proposes a new assumed value.
    pub misses: usize,
    /// The largest share of a lesson's words an edit may change.
    pub delta: f64,
    /// The weight, in outcomes, of the prior pooled across a kind.
    pub prior_weight: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            promote_after: 30,
            promote_thin: 3,
            promotion_level: stats::resample::PROMOTION_LEVEL,
            resamples: stats::resample::RESAMPLES,
            window_forecasts: 60,
            window_span: Span(90 * 86_400),
            dwell: Span(28 * 86_400),
            beside: Span(30 * 86_400),
            held_out: 0.30,
            watch: 20,
            new_records: 3,
            misses: 3,
            delta: 0.3,
            prior_weight: 10.0,
        }
    }
}

/// Why learn did not act.
#[derive(Clone, Debug, PartialEq)]
pub enum LearnError {
    /// The store refused a read or a write.
    Store(String),
    /// A rule refused it; nothing was written.
    Refused(String),
    /// Something passed in is not well formed, or names nothing held.
    Invalid(String),
    /// A model call, or a replay, failed.
    Model(String),
}

impl fmt::Display for LearnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LearnError::Store(e) => write!(f, "store: {e}"),
            LearnError::Refused(why) => write!(f, "refused: {why}"),
            LearnError::Invalid(why) => write!(f, "invalid: {why}"),
            LearnError::Model(why) => write!(f, "model: {why}"),
        }
    }
}

impl std::error::Error for LearnError {}

impl From<StoreError> for LearnError {
    fn from(e: StoreError) -> Self {
        LearnError::Store(e.0)
    }
}

impl From<memory::MemoryError> for LearnError {
    fn from(e: memory::MemoryError) -> Self {
        match e {
            memory::MemoryError::Store(e) => LearnError::Store(e),
            memory::MemoryError::Refused(why) => LearnError::Refused(why),
            memory::MemoryError::Invalid(why) => LearnError::Invalid(why),
            memory::MemoryError::Model(why) => LearnError::Model(why),
        }
    }
}

pub type Result<T, E = LearnError> = std::result::Result<T, E>;

/// A rule of `[Revise]` as first worded (`spec/tla/Revise.tla`), one switch per flaw.
/// For the property tests only: with one on, learn does what that wording did.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// A rolled-back edit is not remembered: it can be applied again on the same
    /// evidence.
    NoMemo,
    /// A class can be promoted straight after a demotion.
    NoDwell,
}

/// Which wording learn follows. All off is the corrected rule.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wording {
    pub no_memo: bool,
    pub no_dwell: bool,
}

/// Learn over one data folder.
pub struct Learn<'a> {
    pub(crate) db: &'a Db,
    pub(crate) rules: Rules,
    pub(crate) wording: Wording,
}

impl<'a> Learn<'a> {
    /// Learn over a data folder, with the default rules. Makes its tables if the folder
    /// lacks them.
    pub fn open(db: &'a Db) -> Result<Learn<'a>> {
        Learn::with_rules(db, Rules::default())
    }

    pub fn with_rules(db: &'a Db, rules: Rules) -> Result<Learn<'a>> {
        tables::make(db)?;
        Ok(Learn {
            db,
            rules,
            wording: Wording::default(),
        })
    }

    /// Learn as a first wording had it. For the property tests only.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(mut self, flaws: &[FirstWording]) -> Learn<'a> {
        self.wording = Wording {
            no_memo: flaws.contains(&FirstWording::NoMemo),
            no_dwell: flaws.contains(&FirstWording::NoDwell),
        };
        self
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    pub(crate) fn memory(&self) -> Result<memory::Memory<'a>> {
        Ok(memory::Memory::open(self.db)?)
    }
}
