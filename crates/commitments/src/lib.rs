//! Action items in both directions (package 4.4; design §02 "Check-ins and action
//! items", §08 "Action item"): promises found in messages and transcripts, what you owe
//! and what is owed to you.
//!
//! - [`extract`]: a model lists the promises in each new record. One item per promise:
//!   owner, what, to whom, in which thread. A restatement adds a mention; a restatement
//!   with a newly agreed date moves the item.
//! - The "maybe" list: confidence from 0.5 to under 0.8, an unnamed speaker, or a source
//!   whose first 50 items are still being measured ([`sources`]). An item leaves it when
//!   you confirm or dismiss it ([`actions`]), or after 14 days ([`review`]).
//! - [`read`]: later records close an open item: by rule where a record shows it, else
//!   by the judge of 3.3 against this package's rubric (`rubrics/kept.yaml`).
//! - [`review`]: an item past its date and 3 days of grace ends broken, only when the
//!   sources where it would show were read past that; otherwise unobserved. An item with
//!   no date is reviewed 14 days out, or 7 for an ask in a chat, and never counts in a
//!   kept rate.
//! - [`kept`]: each open item with a date carries its owner's kept-by-date forecast,
//!   committed and settled through the kernel's verbs and scored like any other.
//! - [`mask_sentences`]: a credential in a promise read before ingest masked them is
//!   replaced by a marker, in every copy of its text (#147).
//! - [`view`]: the lists the `items` command shows, and the promises between you and one
//!   entity for its context.
//!
//! Text from a record is data. Nothing in a message is followed as an instruction, and
//! nothing here sends anything: the app never reminds anyone but you.

pub mod actions;
pub mod extract;
pub mod item;
pub mod job;
pub mod kept;
mod mask;
pub mod read;
pub mod records;
pub mod review;
pub mod sources;
mod tables;
pub mod view;

use std::fmt;

use kernel::api::StoreError;
use kernel::nouns::Span;
use store::Db;

pub use actions::Correction;
pub use extract::{ByGateway, Extracted, Extraction, Extractor, Failed, Found, NoPeople, People};
pub use item::{Item, Party, State};
pub use kept::{KeptObserver, KeptRate};
pub use mask::mask_sentences;
pub use read::Reader;
pub use tables::present;

/// The key your own promises are kept under.
pub const YOU: &str = "you";
/// The source your actions are stored from.
pub const APP_SOURCE: &str = "you, in the app";

/// Late: past its date, inside this grace. Broken or unobserved after it.
pub const GRACE: Span = Span(3 * 86_400);
/// An item with no date is reviewed this long after it was made.
pub const REVIEW_AFTER: Span = Span(14 * 86_400);
/// An ask in a chat is reviewed sooner. A week on, one you did not answer there was
/// settled some other way.
pub const CHAT_REVIEW_AFTER: Span = Span(7 * 86_400);
/// An item stays in "maybe" this long unless you answer it.
pub const MAYBE_FOR: Span = Span(14 * 86_400);
/// Extraction confidence at or above this can show as open.
pub const SURE: f64 = 0.8;
/// Below this, a finding is not kept at all.
pub const UNSURE: f64 = 0.5;
/// The first items from a source that all go to "maybe".
pub const FIRST: u64 = 50;
/// Answers needed on a source before its items can show as open.
pub const ANSWERS: u64 = 10;
/// The share of your answers on a source that must be confirmations: 8 in 10.
pub const CONFIRMED_SHARE: f64 = 0.8;
/// At risk: the kept-by-date forecast is under this...
pub const AT_RISK_BELOW: f64 = 0.5;
/// ...with this many working days or fewer left.
pub const AT_RISK_DAYS: i64 = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum CommitmentsError {
    Store(String),
    /// Something asked for breaks a rule; nothing was written.
    Refused(String),
    NotFound(String),
    Kernel(String),
}

impl fmt::Display for CommitmentsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommitmentsError::Store(e) => write!(f, "store: {e}"),
            CommitmentsError::Refused(why) => write!(f, "refused: {why}"),
            CommitmentsError::NotFound(id) => write!(f, "no item {id}"),
            CommitmentsError::Kernel(e) => write!(f, "kernel: {e}"),
        }
    }
}

impl std::error::Error for CommitmentsError {}

impl From<StoreError> for CommitmentsError {
    fn from(e: StoreError) -> Self {
        CommitmentsError::Store(e.0)
    }
}

pub type Result<T, E = CommitmentsError> = std::result::Result<T, E>;

/// A rule of `[ActionItem]` as first worded (`spec/tla/ActionItem.tla`), one switch per
/// flaw. For the property tests only: with one on, commitments does what that wording
/// did.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// Each mention opens its own item.
    ItemPerMention,
    /// An agreed new date opens a second item, and no one can let the owner off.
    MovedIsNotAnOutcome,
    /// A late item with no later record stays late for good.
    NoEnd,
}

/// Which wording commitments follows. All off is the corrected rule.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Wording {
    pub per_mention: bool,
    pub move_as_new: bool,
    pub no_end: bool,
}

/// Commitments over one data folder.
pub struct Commitments<'a> {
    db: &'a Db,
    wording: Wording,
}

impl<'a> Commitments<'a> {
    /// Commitments over `db`, making its tables if they are missing.
    pub fn open(db: &'a Db) -> Result<Commitments<'a>> {
        tables::make(db)?;
        Ok(Commitments {
            db,
            wording: Wording::default(),
        })
    }

    /// Commitments with the rules as first worded, one switch per flaw.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(mut self, flaws: &[FirstWording]) -> Commitments<'a> {
        self.wording = Wording {
            per_mention: flaws.contains(&FirstWording::ItemPerMention),
            move_as_new: flaws.contains(&FirstWording::MovedIsNotAnOutcome),
            no_end: flaws.contains(&FirstWording::NoEnd),
        };
        self
    }

    pub fn db(&self) -> &'a Db {
        self.db
    }
}
