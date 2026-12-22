//! Package 3.4. A draft is an event in Proposed. Only a confirmation or an
//! explicitly authored YAML file crosses into the versioned world.
#![forbid(unsafe_code)]

pub mod alike;
mod files;
pub mod identifiers;
mod interview;
pub mod methods;
pub mod named;
pub mod packs;
mod records;
pub mod things;
pub mod transcript;
pub mod world_import;

use anyhow::{Context, Result, ensure};
use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::digest;
use kernel::nouns::{Event, Time, Value};
use kernel::schema::Schema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use store::Db;

pub use files::{Link, Profile, Statement};
pub use interview::{Interview, Mode, questions};
pub use records::{Counts, Merge, Naming, Once, correspondent, naming_prompt, sources};

pub struct Intake<'a> {
    db: &'a Db,
    now: Time,
    pub schema: Schema,
    pub profiles: BTreeMap<String, Profile>,
    pub merged: BTreeMap<String, String>,
    /// When each of those was merged.
    merged_at: BTreeMap<String, Time>,
    /// Pairs you were asked about before an entity is saved. Your choice is kept after it.
    asked: BTreeSet<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub id: String,
    pub input: Interview,
    pub count: usize,
    pub unclassified: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held_back: bool,
    #[serde(default)]
    pub sources: Vec<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Add,
    Ignore,
}

const CHANGED: &str = "The records changed. Review the current proposals";

impl Draft {
    // A cached display name may differ from the raw count. The underlying
    // identifier, sources and classification must still be the ones reviewed.
    fn matches_count(&self, found: &Self) -> bool {
        self.id == found.id
            && self.count == found.count
            && self.sources == found.sources
            && self.input.kind == found.input.kind
            && self.input.from == found.input.from
            && self.held_back == found.held_back
    }
}

#[derive(Serialize, Deserialize)]
struct Entry {
    id: String,
    draft: Option<Draft>,
}

impl Intake<'_> {
    // A decision appends a tombstone. Its key stays in the map so an ignored
    // observation cannot come back under a different count.
    fn log(&self) -> Result<BTreeMap<String, Option<Draft>>> {
        let entries = self.entries()?.into_iter();
        Ok(entries.map(|(id, (draft, _))| (id, draft)).collect())
    }

    /// Each proposal's latest entry, and when it was made.
    fn entries(&self) -> Result<BTreeMap<String, (Option<Draft>, Time)>> {
        let mut state = BTreeMap::new();
        for row in self
            .db
            .read(
                LogId::Proposed,
                &Cut {
                    recorded_at: Time::LATEST,
                },
            )?
            .rows
        {
            if let Row::Event(e) = row
                && !e.erased
                && e.kind.as_str() == "intake/draft"
                && let Some(s) = e.fields.get("entry").and_then(Value::as_text)
            {
                let entry: Entry = serde_json::from_str(s)?;
                state.insert(entry.id, (entry.draft, e.recorded_at));
            }
        }
        Ok(state)
    }

    fn append(&self, id: &str, draft: Option<Draft>, action: &str) -> Result<()> {
        let entry = Entry {
            id: id.into(),
            draft,
        };
        let mut e = Event::draft(
            "intake/draft",
            self.now,
            vec![],
            BTreeMap::from([
                ("entry".into(), Value::Text(serde_json::to_string(&entry)?)),
                ("action".into(), Value::Text(action.into())),
            ]),
        );
        e.recorded_at = self.now;
        self.db
            .append(LogId::Proposed, self.now, &[Row::Event(e)], None)?;
        Ok(())
    }

    pub fn drafts(&self) -> Result<Vec<Draft>> {
        Ok(self.log()?.into_values().flatten().collect())
    }

    /// The drafts waiting for you, each with when it was drafted.
    pub fn drafted(&self) -> Result<Vec<(Draft, Time)>> {
        let entries = self.entries()?.into_values();
        Ok(entries.filter_map(|(d, at)| Some((d?, at))).collect())
    }

    pub fn propose(&self, input: Interview) -> Result<Draft> {
        self.revise(input, None, BTreeSet::new())
    }

    /// Carry the source restrictions across edits. A source tag supplied by
    /// the client can add restrictions but cannot drop one from a record. `sources` are
    /// those of the records it is drafted from.
    pub fn revise(
        &self,
        mut input: Interview,
        replace: Option<&str>,
        mut sources: BTreeSet<String>,
    ) -> Result<Draft> {
        ensure!(
            input.mode != Mode::Record,
            "Only observed records can be counted"
        );
        let log = self.log()?;
        let prior = replace
            .map(|id| {
                log.get(id)
                    .and_then(Option::as_ref)
                    .ok_or_else(|| anyhow::anyhow!("No pending draft"))
            })
            .transpose()?;
        if input.mode != Mode::Link {
            input.from = prior
                .filter(|d| d.input.mode != Mode::Link)
                .map(|d| d.input.from.clone())
                .unwrap_or_default();
        }
        input.check(self)?;
        input.particular(self)?;
        let id = digest(&("interview", &input, self.now, log.len()));
        sources.extend(prior.iter().flat_map(|d| d.sources.iter().cloned()));
        let d = Draft {
            id,
            input,
            count: 0,
            unclassified: false,
            held_back: false,
            sources: sources.into_iter().collect(),
        };
        self.append(&d.id, Some(d.clone()), "propose")?;
        if let Some(prev) = prior {
            self.append(&prev.id, None, "replace")?;
        }
        Ok(d)
    }

    /// What you confirmed, replaced or ignored. It is not proposed again.
    pub fn past_drafts(&self) -> Result<BTreeSet<String>> {
        let log = self.log()?.into_iter();
        Ok(log.filter(|(_, d)| d.is_none()).map(|(id, _)| id).collect())
    }

    /// Ignore a lead of the map. It is counted on each read, so no draft of it is here.
    pub fn ignore_lead(&self, id: &str) -> Result<()> {
        self.append(id, None, "ignore")
    }

    pub fn ignore(&self, id: &str) -> Result<()> {
        if self.ignore_offered(id)? {
            return Ok(());
        }
        ensure!(
            self.log()?.get(id).is_some_and(Option::is_some)
                || self.merges()?.iter().any(|m| m.id == id)
                || self
                    .current_counts()?
                    .once
                    .senders
                    .iter()
                    .any(|d| d.id == id),
            "No such pending proposal"
        );
        self.append(id, None, "ignore")
    }

    pub fn confirm(&mut self, id: &str) -> Result<()> {
        self.confirm_with_entity(id).map(|_| ())
    }

    /// A proposal hash is not the id accepted by recommend or simulate.
    pub fn confirm_with_entity(&mut self, id: &str) -> Result<Option<String>> {
        let draft = self.log()?.remove(id).flatten();
        if let Some(d) = draft.as_ref().filter(|d| d.count == 0) {
            return self.confirm_draft(d.clone());
        }
        let found = self.current_counts()?;
        // First, as an older draft may count a record that is gone since.
        if let Some(d) = found.once.senders.into_iter().find(|d| d.id == id) {
            return self.confirm_draft(d);
        }
        let Some(d) = draft else {
            return self.confirm_offered(id);
        };
        ensure!(
            found.drafts.iter().any(|found| d.matches_count(found)),
            CHANGED
        );
        self.confirm_draft(d)
    }

    fn confirm_draft(&mut self, d: Draft) -> Result<Option<String>> {
        ensure!(!d.unclassified, "Define a kind for this record first");
        d.input.check(self)?;
        let entity =
            (!matches!(d.input.mode, Mode::Kind | Mode::Link)).then(|| d.input.entity_id(self));
        self.publish(d.input, d.sources)?;
        self.append(&d.id, None, "confirm")?;
        Ok(entity)
    }

    /// Check the entire reviewed list against one recount before saving any
    /// choice. The client cannot supply entities, handles or source tags.
    pub fn review(&mut self, kind: &str, reviews: &[String], decision: Decision) -> Result<()> {
        let mut log = self.log()?;
        let mut drafts = Vec::new();
        let counts = self.current_counts()?.drafts;
        // Each of these has a choice of its own.
        let alike: BTreeSet<_> = self
            .alike(&self.adds(&counts))?
            .into_iter()
            .filter_map(|p| p.draft)
            .collect();
        for found in counts {
            if found.unclassified
                || found.held_back
                || found.input.kind != kind
                || alike.contains(&found.id)
            {
                continue;
            }
            let d = log.remove(&found.id).flatten().context(CHANGED)?;
            ensure!(d.matches_count(&found), CHANGED);
            drafts.push(d);
        }
        ensure!(
            !drafts.is_empty() && drafts.iter().map(digest).eq(reviews.iter().cloned()),
            CHANGED
        );
        if matches!(decision, Decision::Add) {
            for d in &drafts {
                d.input.check(self)?;
            }
            // Two new ones on one list are both added, and World asks about them next.
            let mut names = alike::Names::default();
            for new in self.adds(&drafts) {
                let near = names.near(&new.entity, &new.kind, &new.name);
                self.asked.extend(near.into_iter().map(|p| p.id));
                names.add(&new.entity, &new.kind, &new.name);
            }
        }
        for d in drafts {
            match decision {
                Decision::Add => {
                    self.confirm_draft(d)?;
                }
                Decision::Ignore => self.append(&d.id, None, "ignore")?,
            }
        }
        Ok(())
    }
}
