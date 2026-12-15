//! Package 3.4. A draft is an event in Proposed. Only a confirmation or an
//! explicitly authored YAML file crosses into the versioned world.
#![forbid(unsafe_code)]

mod files;
mod identifiers;
mod interview;
pub mod methods;
pub mod packs;
mod records;
pub mod transcript;
pub mod world_import;

use anyhow::{Result, ensure};
use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::digest;
use kernel::nouns::{Event, Time, Value};
use kernel::schema::Schema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use store::Db;

pub use advisor::identifiers::KEYS as IDENTIFIER_FIELDS;
pub use files::{Link, Profile, Statement};
pub use identifiers::IdentifierInput;
pub use interview::{Interview, Mode, questions};
pub use records::{Merge, Naming, correspondent, naming_prompt, sources};

pub struct Intake<'a> {
    db: &'a Db,
    now: Time,
    pub schema: Schema,
    pub profiles: BTreeMap<String, Profile>,
    pub merged: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub id: String,
    pub input: Interview,
    pub count: usize,
    pub unclassified: bool,
    #[serde(default)]
    pub sources: Vec<String>,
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
                state.insert(entry.id, entry.draft);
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

    pub fn propose(&self, input: Interview) -> Result<Draft> {
        self.revise(input, None)
    }

    /// Carry the source restrictions across edits. A source tag supplied by
    /// the client can add restrictions but cannot drop one from a record.
    pub fn revise(&self, mut input: Interview, replace: Option<&str>) -> Result<Draft> {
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
        if input.mode == Mode::Identifier
            && let Some(p) = self.profiles.get(&input.to)
        {
            input.name = p.name.clone();
            input.kind = p.entity.kind.to_string();
        }
        input.check(self)?;
        let id = digest(&("interview", &input, self.now, log.len()));
        let d = Draft {
            id,
            input,
            count: 0,
            unclassified: false,
            sources: prior.map(|d| d.sources.clone()).unwrap_or_default(),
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
        ensure!(
            self.log()?.get(id).is_some_and(Option::is_some)
                || self.merges()?.iter().any(|m| m.id == id),
            "No such pending proposal"
        );
        self.append(id, None, "ignore")
    }

    pub fn confirm(&mut self, id: &str) -> Result<()> {
        self.confirm_with_entity(id).map(|_| ())
    }

    /// A proposal hash is not the id accepted by recommend or simulate.
    pub fn confirm_with_entity(&mut self, id: &str) -> Result<Option<String>> {
        self.confirm_for(id, None)
    }

    pub fn confirm_for(&mut self, id: &str, target: Option<&str>) -> Result<Option<String>> {
        let mut d = self
            .log()?
            .remove(id)
            .flatten()
            .ok_or_else(|| anyhow::anyhow!("No such pending draft"))?;
        if d.count > 0 {
            ensure!(
                self.current_counts()?.iter().any(|found| found.id == id
                    && found.count == d.count
                    && found.sources == d.sources
                    && found.input.kind == d.input.kind
                    && found.input.to == d.input.to),
                "The records changed. Review the current proposals"
            );
        }
        ensure!(!d.unclassified, "Define a kind for this record first");
        if let Some(target) = target {
            ensure!(
                d.input.mode == Mode::Identifier && d.count > 0 && d.input.to.is_empty(),
                "This draft already has a target"
            );
            d.input.to = target.to_owned();
        }
        d.input.check(self)?;
        let entity = match d.input.mode {
            Mode::Kind | Mode::Link => None,
            Mode::Identifier => Some(d.input.to.clone()),
            _ => Some(d.input.entity_id()),
        };
        self.publish(d.input, d.sources)?;
        self.append(id, None, "confirm")?;
        Ok(entity)
    }
}
