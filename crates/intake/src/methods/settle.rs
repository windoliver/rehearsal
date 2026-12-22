//! How you settle a conflict (issue 337): points that speak for opposite sides, or a point
//! and something known about a person. What you chose is remembered with a print of the
//! evidence you saw. The question comes back only when that evidence changes.
use super::{Entry, Library, State};
use anyhow::{Context, Result, ensure};
use kernel::nouns::Time;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "keep", content = "side", rename_all = "snake_case")]
pub enum Keep {
    /// Both sides stand, and both are shown.
    Both,
    /// This side is followed for this person. The other is still shown.
    Prefer(String),
    /// This point is out of use everywhere.
    Retire(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settled {
    /// What the sides disagree on: a topic, a choice, or something you stated.
    pub on: String,
    /// The person it was settled for. None is for a decision about anything else.
    pub about: Option<String>,
    #[serde(flatten)]
    pub keep: Keep,
    /// A print of the evidence on both sides when you settled it.
    pub seen: String,
    pub at: Time,
}

impl Settled {
    pub(super) fn key(&self) -> (String, Option<String>) {
        (self.on.clone(), self.about.clone())
    }
}

impl Library<'_> {
    /// Remember how you settled it. A point you retire is out of use from now on, and
    /// keeps its place and its history in the library.
    pub fn settle(&self, settled: Settled) -> Result<()> {
        let mut entries = Vec::new();
        if let Keep::Retire(id) = &settled.keep {
            let mut point = self
                .statements()?
                .into_iter()
                .find(|s| s.id == *id && s.state == State::InUse)
                .context("This point is no longer in use")?;
            point.state = State::Retired;
            entries.push(Entry::Statement(Box::new(point)));
        }
        ensure!(!settled.on.is_empty(), "Say what the sides disagree on");
        entries.push(Entry::Settled(settled));
        self.append(&entries)
    }
}
