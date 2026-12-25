//! Identifiers are dated statements on a versioned card. They never become person
//! handles or edits to the observed log. A suggestion alone identifies nothing.
use std::collections::{BTreeMap, BTreeSet};

mod index;
use crate::world_import::{ConfirmedIdentifier, RecordIdentifier};
use anyhow::{Context, Result, ensure};
pub use index::{
    DIRECT, Index, What, addresses, chat, chat_name, chat_thread, files, links, routes, supported,
};
use ingest::Senders;
use kernel::{
    ledger::digest,
    nouns::{Event, Time, Value},
    schema::{KindDef, records::EVENT},
};
use scoring::observe::Automated;
use serde::Serialize;

use crate::Intake;

impl ConfirmedIdentifier {
    pub fn text(&self) -> String {
        format!("{} · {}", self.key.field, self.key.value)
    }
}

impl RecordIdentifier {
    pub(crate) fn stated(self, since: Time) -> ConfirmedIdentifier {
        ConfirmedIdentifier { key: self, since }
    }
}

/// Those invited to a meeting, the owner too, from which it is about more than a person.
const CROWD: usize = 3;

fn valid(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && text.len() <= 4096
        && !text.chars().any(char::is_control)
}

pub fn fields(kind: &KindDef) -> impl Iterator<Item = &str> {
    kind.keys
        .iter()
        .map(String::as_str)
        .filter(|key| supported(key))
}

pub(crate) fn validate<'a>(
    kind: &KindDef,
    rows: impl Iterator<Item = &'a RecordIdentifier>,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for key in rows {
        ensure!(
            supported(&key.field) && kind.keys.contains(&key.field),
            "Unknown record identifier {} for {}",
            key.field,
            kind.kind
        );
        ensure!(
            valid(&key.value)
                && valid(&key.source)
                && (key.account_id.is_empty() || valid(&key.account_id)),
            "Give the identifier, source and account on one line each"
        );
        ensure!(seen.insert(key), "That identifier is already on the card");
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Suggestion<'a> {
    pub id: String,
    #[serde(flatten)]
    pub key: RecordIdentifier,
    pub count: usize,
    /// Shown only on request. These are the exact records used to compute the review ID.
    #[serde(skip)]
    pub records: Vec<&'a Event>,
}

impl Intake<'_> {
    /// The identifiers on the card of an entity: its own, those of each entity merged
    /// into it, and the name that one had. A name is kept to be read and looked up by
    /// you. No record joins by it.
    pub fn identifiers_of(&self, id: &str) -> Vec<ConfirmedIdentifier> {
        let own = self.profiles.get(id).into_iter();
        let mut out: Vec<_> = own.flat_map(|p| p.identifiers.iter().cloned()).collect();
        for (alias, _) in self.merged.iter().filter(|(_, into)| *into == id) {
            let (Some(p), Some(since)) = (self.profiles.get(alias), self.merged_at.get(alias))
            else {
                continue;
            };
            if !crate::alike::is_person(&p.entity.kind) {
                let name = RecordIdentifier {
                    source: "Merged in World".into(),
                    account_id: String::new(),
                    field: "name".into(),
                    value: p.name.clone(),
                };
                out.push(name.stated(*since));
            }
            out.extend(p.identifiers.iter().cloned());
        }
        out
    }

    pub fn record_index(&self) -> Index<'_> {
        let mut index = Index::new(&self.schema);
        for (id, p) in &self.profiles {
            let root = self.merged.get(id).unwrap_or(id);
            index.add_entity(root, &p.entity);
            index.add(root, &p.identifiers);
        }
        index
    }

    /// Every eligible, current card, grouped by the fields its kind declares.
    pub fn identifier_targets(&self) -> Result<BTreeMap<&str, Vec<&str>>> {
        let archived = self.db.archived_packs()?;
        let mut targets = BTreeMap::<_, Vec<_>>::new();
        for (id, profile) in &self.profiles {
            if self.merged.contains_key(id) {
                continue;
            }
            let Some(kind) = self.schema.kinds.get(&profile.entity.kind) else {
                continue;
            };
            if kernel::nouns::namespace_of(kind.kind.as_str())
                .is_some_and(|pack| archived.contains(pack))
            {
                continue;
            }
            for field in fields(kind) {
                targets.entry(field).or_default().push(id.as_str());
            }
        }
        Ok(targets)
    }

    /// Offer a recurring value once, with a choice of eligible cards. Choosing a
    /// project by comparing its name to record text would attach unrelated records.
    pub fn identifier_suggestions<'a>(
        &self,
        records: &'a [Event],
        targets: &BTreeMap<&str, Vec<&str>>,
    ) -> Result<Vec<Suggestion<'a>>> {
        if targets.is_empty() {
            return Ok(vec![]);
        }
        let index = self.record_index();
        let automated = Automated::new(Senders::open(self.db)?.overrules()?);
        let mut counts = BTreeMap::new();
        for e in records {
            if automated.is(e) || e.fields.contains_key("record") {
                continue;
            }
            let mut seen = BTreeSet::new();
            let via = routes(e);
            // A chat between two people is with that person, and its thread is that chat.
            let direct = chat(e).filter(|_| chat_name(e) == Some(DIRECT));
            // So is a meeting with one person, and one that was called off is nowhere.
            let off = e.fields.get("status") == Some(&Value::Text("cancelled".into()));
            let met =
                e.kind.as_str() == EVENT && (off || (1..CROWD).contains(&privacy::others(e).len()));
            index.visit(
                e,
                |field| targets.contains_key(field),
                |field, value| {
                    if !valid(value) || direct.is_some_and(|chat| value.starts_with(chat)) || met {
                        return;
                    }
                    for (source, account_id) in &via {
                        let key = RecordIdentifier {
                            field: field.into(),
                            value: value.to_owned(),
                            source: source.clone(),
                            account_id: account_id.clone(),
                        };
                        if !index.claimed(&key) {
                            seen.insert(key);
                        }
                    }
                },
            );
            for key in seen {
                counts.entry(key).or_insert_with(Vec::new).push(e);
            }
        }
        let log = self.log()?;
        let mut out = vec![];
        for (key, records) in counts {
            if records.len() < 2 || log.contains_key(&digest(&("ignore identifier", &key))) {
                continue;
            }
            let ids: Vec<_> = records.iter().map(|e| &e.id).collect();
            let id = digest(&("identifier", &key, &ids));
            out.push(Suggestion {
                id,
                key,
                count: records.len(),
                records,
            });
        }
        out.sort_by_key(|item| std::cmp::Reverse(item.count));
        out.truncate(30);
        Ok(out)
    }

    /// Check the exact set of records again at review. The browser supplies neither
    /// the value nor its provenance.
    pub fn review_identifier(&mut self, id: &str, entity: Option<&str>) -> Result<()> {
        let records = self.records()?;
        let item = self
            .identifier_suggestions(&records, &self.identifier_targets()?)?
            .into_iter()
            .find(|s| s.id == id)
            .context("The records changed. Review the current suggestions.")?;
        let Some(entity) = entity else {
            return self.append(&digest(&("ignore identifier", item.key)), None, "ignore");
        };
        self.add_identifier(entity, item.key)
    }

    pub fn add_identifier(&mut self, entity: &str, identifier: RecordIdentifier) -> Result<()> {
        ensure!(!self.merged.contains_key(entity), "Use the current card");
        let mut p = self.profiles.get(entity).context("Unknown entity")?.clone();
        let kind = self
            .schema
            .kinds
            .get(&p.entity.kind)
            .context("Unknown kind")?;
        validate(kind, std::iter::once(&identifier))?;
        ensure!(
            !self
                .identifiers_of(entity)
                .iter()
                .any(|i| i.key == identifier),
            "That identifier is already on the card"
        );
        p.identifiers.push(identifier.stated(self.now));
        self.save_profile(p)
    }

    pub fn remove_identifier(
        &mut self,
        entity: &str,
        previous: &ConfirmedIdentifier,
    ) -> Result<()> {
        ensure!(!self.merged.contains_key(entity), "Use the current card");
        ensure!(self.profiles.contains_key(entity), "Unknown entity");
        // The card also shows those of the entities merged into this one.
        let mut p = self
            .profiles
            .iter()
            .filter(|(id, _)| self.merged.get(*id).unwrap_or(id) == entity)
            .map(|(_, p)| p)
            .find(|p| p.identifiers.contains(previous))
            .context("That identifier changed. Reopen the card.")?
            .clone();
        p.identifiers.retain(|key| key != previous);
        self.save_profile(p)
    }
}
