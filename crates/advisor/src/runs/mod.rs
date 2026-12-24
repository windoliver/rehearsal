//! Run sets (package 4.1; design §05, §08 "Simulation job" and the "Runs and
//! recommendations" defaults): a choice played forward many times.
//!
//! - [`Ask`]: what to simulate: a subject, its choices, and as of when. Choosing what to
//!   simulate is package 4.2's; this takes the choices as given. Choices that ask
//!   different people or teams name each one, as a [`Candidate`].
//! - [`Plan`]: the frame, the filled choices, the questions each opens that a run can
//!   answer, the question and outcome that rank the choices, and the weakest input.
//! - [`Runner`]: plays the plan as a job in the job table of package 1.4, one run per
//!   seed. 40 runs per choice; then 40 more at a time until the paired order clears zero
//!   or all paired scores match, never more than 200. A failed run is retried once on its seed,
//!   then shown in a "failed" share. A call refused for budget pauses the job as "needs
//!   budget" and shows partial shares, marked partial. Then the sensitivity runs: the
//!   weakest input at the low and the high end of its range, on the same run streams.
//! - [`Shown`]: what the job shows. Shares of runs, never chances; an 80% interval from
//!   resampling the runs plus the calibration error on past forecasts; every choice
//!   shrunk toward one anchor, your record for the template, by one weight; the paths the
//!   runs took and where they split; what would flip the lead.
//! - [`Rounds`]: what came back after each move by the next round, and each next move
//!   played from there on the same runs. Information only.

mod plan;
mod rounds;
mod runner;
mod shown;
mod tables;

pub(crate) use plan::worked_out;
pub use plan::{Plan, Stated, Variant, Weakest};
pub use rounds::{Did, MoveRounds, NextMove, Player, RESPONSES, Response, Rounds};
pub use runner::{Played, Replayed, Runner, Step};
pub use shown::{
    Anchor, Answer, ChoiceShown, Counted, FlipShown, FromStated, LeadShown, PairedOrder, PathGroup,
    Paths, QuestionShown, RunCount, Sensitivity, Shown, Spread, WeightShown,
};
pub(crate) use shown::{scheduled, starts_from};

use std::collections::BTreeMap;
use std::fmt;

use kernel::api::StoreError;
use kernel::nouns::{ChoiceTemplateId, EntityId, QuestionTemplateId, Time};
use serde::{Deserialize, Serialize};

/// A draft may reuse finished, code-only timing. Never disclose a result
/// from a voice job via the practice path, even after an activation changes.
pub(crate) fn timing_inputs(db: &store::Db, job: &str) -> Result<Option<(Plan, Shown)>, Error> {
    let Some(shown) = tables::result(db, job)? else {
        return Ok(None);
    };
    let plan = tables::plan(db, job)?;
    if shown.partial
        || plan
            .behaviours()
            .any(|b| b.class == kernel::schema::Grounding::Voice)
        || db.read_sql(|c| {
            c.query_row(
            "SELECT EXISTS(SELECT 1 FROM advisor_runs WHERE job=? AND json_array_length(said)>0)",
            [job], |r| r.get::<_, bool>(0))
        })?
    {
        return Ok(None);
    }
    Ok(Some((plan, shown)))
}

/// Runs per choice before the first look at the shares (§08 "Runs").
pub const FIRST_RUNS: u32 = 40;
/// The most runs per choice.
pub const MAX_RUNS: u32 = 200;
/// Standalone estimates only. Comparisons use paired score differences.
pub const LEAD_WITHIN: f64 = 0.05;

/// What to simulate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub subject: EntityId,
    /// The choices to compare, by template; each is filled for the subject.
    pub choices: Vec<ChoiceTemplateId>,
    /// The situation in your words: what the voice cards look for in memory.
    #[serde(default)]
    pub situation: String,
    /// The question and outcome that rank the choices. Unset: the first question with
    /// named outcomes that every choice opens, and its first outcome.
    #[serde(default)]
    pub lead: Option<Lead>,
    /// The weight of each outcome in the ranking, keyed `template/outcome`. Unset: the
    /// lead outcome alone, at 1.
    #[serde(default)]
    pub weights: BTreeMap<String, f64>,
    /// The frame's as-of time: runs start here, from what was known then.
    pub as_of: Time,
    /// Where runs stop. Unset: when the last question the choices open is due.
    #[serde(default)]
    pub horizon: Option<Time>,
    /// Wider sampling: more wordings of the voice prompt, and a second model.
    #[serde(default)]
    pub wider: bool,
    /// The frame's seed.
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub runs: Runs,
    /// When the choices ask different people or teams (issues #134 and #197): for each
    /// choice, in order, whom it is for and the reply rate their runs play at. Empty:
    /// every choice is for the subject.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<Candidate>,
}

/// The person or team one choice asks, and the rate their runs play at: the share of the
/// asks you sent them that they answered inside the window. A run asks only them, so the
/// reply behaviour's `chance` is set to it in that choice's runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub subject: EntityId,
    pub rate: f64,
    /// How many asks the rate is counted from. The fewer, the further off it could be, and
    /// the wider a gap has to be to read as a clear lead. An older plan has none, and its
    /// rate is taken as exact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks: Option<u32>,
    /// The question this choice is ranked on, when that is not the lead's, or when its
    /// template does not open it: then its runs open this one alone. It has the lead's
    /// outcome, so the choices are ranked on one outcome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionTemplateId>,
}

/// The name of a choice that asks one candidate: `template@entity`.
pub fn candidate_choice(template: &ChoiceTemplateId, subject: &EntityId) -> ChoiceTemplateId {
    ChoiceTemplateId::new(format!("{template}@{subject}"))
}

/// The template a candidate's choice fills, from its name; `None` for any other choice.
pub fn candidate_template(choice: &ChoiceTemplateId) -> Option<ChoiceTemplateId> {
    let (template, _) = choice.as_str().split_once('@')?;
    Some(ChoiceTemplateId::new(template))
}

/// How many runs per choice: `first` before the first look, and at most `max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Runs {
    pub first: u32,
    pub max: u32,
}

impl Default for Runs {
    fn default() -> Runs {
        Runs {
            first: FIRST_RUNS,
            max: MAX_RUNS,
        }
    }
}

/// The question and outcome whose share ranks the choices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lead {
    pub question: QuestionTemplateId,
    pub outcome: String,
}

/// Why a run set could not be planned, played or shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The ask does not fit the world, or names no run set.
    Invalid(String),
    Store(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(why) => f.write_str(why),
            Error::Store(why) => write!(f, "the data folder: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<StoreError> for Error {
    fn from(e: StoreError) -> Error {
        Error::Store(e.0)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error::Store(format!("a stored run set does not read back: {e}"))
    }
}

/// A rule as first worded, for the property tests of `[Job]`. Never on in the app.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// The shares are taken over the runs that finished: a failed run is in none of them,
    /// and nothing shows it.
    DropFailed,
    /// A restart leaves runs that were in flight where they were (the job table's flaw).
    NoResume,
}
