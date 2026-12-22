//! Plain memory (design §07 "Memory design", §08 "Belief" and the "Beliefs and
//! behaviours" defaults, package 3.1): dated claims with evidence links, in the same file.
//!
//! - [`episode`]: episodes stored verbatim, with their importance. Immutable rows,
//!   full-text indexed, each with a vector.
//! - [`belief`]: beliefs on two clocks, versioned in the kernel's belief log. A candidate
//!   needs evidence pointers; it becomes active on 3 settled records from 2 or more
//!   threads inside 180 days, expires after 60 days, and a belief closes under 0.20 after
//!   5 scored records or when you contradict it. A belief you state starts active at 0.60.
//! - [`step`]: one confidence step per record, 0.10 × (outcome − stated probability), at
//!   most 0.10 either way, through the kernel's `revise`; a surprise is tested against the
//!   situation first; a correction row reverses the step its record caused.
//! - [`card`]: cards as versioned rows, a Markdown export on request, and stated goals
//!   kept with their quote. A row that nothing could contradict, or that fits anyone, is
//!   not saved ([`checkable`]).
//! - [`retrieve`]: retrieval limited to an as-of time. The whole card and its active
//!   beliefs while they fit the budget; beyond that, full-text and vector search fused by
//!   rank, scored by relevance, importance and activation, weighted by source trust.
//!   Candidates never go in a voice prompt.
//! - [`write`]: the write path. The episode is stored, then a model with no tools extracts
//!   candidate beliefs with evidence pointers, and add, update, close or nothing is chosen
//!   for each against the nearest beliefs held.
//! - [`consolidate`]: in the background, nightly, when accumulated importance passes a
//!   threshold, or after a large miss: candidates expire, and small delta edits to card
//!   text are proposed with their reasons and not applied (the gate is package 3.2's).
//!   Rebuild and compare flags a card that differs from what its beliefs rebuild to.
//! - [`forget`]: erasing a person removes their episodes, beliefs, card versions and
//!   vectors, from the database and every snapshot.
//! - [`mask_lines`]: a credential in an episode stored before ingest masked them is
//!   replaced by a marker, in every copy of its text (#147).
//! - [`job`]: the consolidate and rebuild jobs, for the scheduler.
//! - [`persona`]: the persona builder and tie strength the people pack reads (package
//!   3.3).
//! - [`voice`]: your own card, read only from messages you sent, with lines you can edit
//!   or remove, for first drafts (issue #133). It feeds no forecast.
//!
//! The library keeps its own tables beside the store's (`memory_*`), reached through
//! [`store::Db::read_sql`] and [`store::Db::write_sql`]; belief versions go in the
//! kernel's belief log. Text from a record is data: nothing here follows it.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use kernel::api::StoreError;
use kernel::nouns::Span;
use store::Db;

pub mod belief;
pub mod card;
pub mod checkable;
pub mod consolidate;
mod embed;
pub mod episode;
pub mod forget;
pub mod job;
mod mask;
pub mod persona;
pub mod retrieve;
pub mod step;
mod tables;
mod text;
pub mod voice;
pub mod write;

pub use belief::{BeliefOrigin, BeliefView, Claim, after_when};
pub use card::{Card, CardRow, CardWritten, Dropped, Goal};
pub use consolidate::{Consolidated, Edit, Flag, Proposal, Rebuilt, Trigger};
pub use episode::{Episode, Line};
pub use forget::Erased;
pub use mask::mask_lines;
pub use retrieve::{Item, Purpose, Query, Retrieved};
pub use step::{Citation, Outcome, Settled, Step};
pub use write::{EXTRACT, Op, Written, extraction_prompt};

/// The numbers the rules use (design §08 "The numbers the rules use", "Beliefs and
/// behaviours"). Each is a default proposed by the design, and a setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Settled records before a candidate is active.
    pub records: usize,
    /// Threads those records come from, at least.
    pub threads: usize,
    /// The span the records fall in.
    pub window: Span,
    /// The largest step one record allows, and the rate: step = rate × (outcome − p).
    pub step: f64,
    /// Where an inferred candidate starts.
    pub inferred_at: f64,
    /// Where a belief you state starts, active.
    pub stated_at: f64,
    /// A candidate expires this long after it was recorded, if not active by then.
    pub candidate_life: Span,
    /// A belief closes under this confidence...
    pub close_under: f64,
    /// ...once this many scored records have moved it.
    pub close_after: usize,
    /// An error this large is a surprise, tested against the situation first.
    pub surprise: f64,
    /// An error this large makes consolidation due at once.
    pub large_miss: f64,
    /// Importance accumulated since the last consolidation that makes it due.
    pub importance: f64,
    /// Consolidation runs at least this often.
    pub night: Span,
    /// The decay of the activation term, B = ln Σ t^−d.
    pub decay: f64,
    /// A rebuilt row whose confidence differs from the card's by this much is flagged.
    pub rebuild_gap: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            records: 3,
            threads: 2,
            window: Span(180 * 86_400),
            step: kernel::api::STEP,
            inferred_at: 0.50,
            stated_at: 0.60,
            candidate_life: Span(60 * 86_400),
            close_under: 0.20,
            close_after: 5,
            surprise: 0.5,
            large_miss: 0.7,
            importance: 3.0,
            night: Span(86_400),
            decay: 0.5,
            rebuild_gap: 0.15,
        }
    }
}

/// Why memory did not act.
#[derive(Clone, Debug, PartialEq)]
pub enum MemoryError {
    /// The store refused a read or a write.
    Store(String),
    /// A rule refused it; nothing was written.
    Refused(String),
    /// Something passed in is not well formed, or names nothing held.
    Invalid(String),
    /// The model call failed or was refused.
    Model(String),
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemoryError::Store(e) => write!(f, "store: {e}"),
            MemoryError::Refused(why) => write!(f, "refused: {why}"),
            MemoryError::Invalid(why) => write!(f, "invalid: {why}"),
            MemoryError::Model(why) => write!(f, "model: {why}"),
        }
    }
}

impl std::error::Error for MemoryError {}

impl From<StoreError> for MemoryError {
    fn from(e: StoreError) -> Self {
        MemoryError::Store(e.0)
    }
}

impl From<kernel::api::KernelError> for MemoryError {
    fn from(e: kernel::api::KernelError) -> Self {
        match e {
            kernel::api::KernelError::Store(e) => MemoryError::Store(e.0),
            kernel::api::KernelError::Refused(why) => MemoryError::Refused(why),
            other => MemoryError::Invalid(other.to_string()),
        }
    }
}

pub type Result<T, E = MemoryError> = std::result::Result<T, E>;

/// A rule of `[Evidence]` as first worded (`spec/tla/Evidence.tla`), one switch per flaw.
/// For the property tests only: with one on, memory does what that wording did.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// A candidate becomes active on three settled outcomes, not three records.
    CountOutcomes,
    /// A belief takes a step for every settled outcome: evidence is keyed by the outcome,
    /// not the record.
    StepPerOutcome,
}

/// Which wording memory follows. All off is the corrected rule.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wording {
    pub count_outcomes: bool,
    pub step_per_outcome: bool,
}

/// Memory over one data folder.
pub struct Memory<'a> {
    pub(crate) db: &'a Db,
    pub(crate) rules: Rules,
    pub(crate) wording: Wording,
}

impl<'a> Memory<'a> {
    /// Memory over a data folder, with the default rules. Makes its tables if the folder
    /// lacks them.
    pub fn open(db: &'a Db) -> Result<Memory<'a>> {
        Memory::with_rules(db, Rules::default())
    }

    pub fn with_rules(db: &'a Db, rules: Rules) -> Result<Memory<'a>> {
        tables::make(db)?;
        Ok(Memory {
            db,
            rules,
            wording: Wording::default(),
        })
    }

    /// Memory as a first wording had it. For the property tests only.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(mut self, flaws: &[FirstWording]) -> Memory<'a> {
        self.wording = Wording {
            count_outcomes: flaws.contains(&FirstWording::CountOutcomes),
            step_per_outcome: flaws.contains(&FirstWording::StepPerOutcome),
        };
        self
    }

    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// Hold this data folder's write lock: one writer at a time in this process, so two
    /// steps on one belief never race for its next version.
    pub(crate) fn lock(&self) -> Writing {
        static LOCKS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
        let lock = LOCKS
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(self.db.db_path())
            .or_default()
            .clone();
        Writing(lock)
    }
}

/// A held write lock.
pub(crate) struct Writing(Arc<Mutex<()>>);

impl Writing {
    pub(crate) fn hold(&self) -> MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}
