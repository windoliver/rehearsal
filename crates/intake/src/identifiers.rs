//! Reviewed, dated record keys. An entity may have several threads (or channels,
//! addresses, etc.). Keep the statements in its versioned profile, separate from
//! the single-valued entity keys used for contact identity and simulation.
use crate::world_import::{ConfirmedIdentifier, RecordIdentifier};
use crate::{Draft, Intake, Interview, Mode, Profile};
use advisor::identifiers::Scope;
use advisor::identifiers::{self, KEYS};
use anyhow::{Result, ensure};
use kernel::ledger::digest;
use kernel::nouns::Event;
use kernel::schema::KindDef;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct IdentifierInput {
    pub key: String,
    pub value: String,
    pub source: String,
}

impl RecordIdentifier {
    pub fn scope(&self) -> Option<Scope> {
        (!self.account_id.is_empty()).then(|| (self.source.clone(), self.account_id.clone()))
    }

    pub fn claim<'a>(&self, index: &mut identifiers::Index<'a>, owner: &'a str) {
        index.claim(&self.field, &self.value, self.scope(), owner);
    }
}

impl ConfirmedIdentifier {
    pub fn text(&self) -> String {
        let label = identifiers::label(&self.key.field).unwrap_or(&self.key.field);
        format!("{label} · {}", self.key.value)
    }
}

impl IdentifierInput {
    pub(crate) fn check(&self, def: &KindDef) -> Result<()> {
        ensure!(
            identifiers::label(&self.key).is_some() && def.keys.contains(&self.key),
            "{} does not declare that record identifier",
            def.kind
        );
        ensure!(
            [&self.value, &self.source].into_iter().all(|s| good(s)),
            "Give a one-line identifier and its source"
        );
        Ok(())
    }
}

fn good(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.len() <= 4096 && !s.contains(['\r', '\n'])
}

impl Profile {
    pub(crate) fn check_identifiers(&self, def: &KindDef) -> Result<()> {
        let mut seen = BTreeSet::new();
        for statement in &self.identifiers {
            let k = &statement.key;
            if !k.account_id.is_empty() && identifiers::message_key(&k.field) {
                // Earlier world files could scope a channel or thread on any card.
                k.check()?;
            } else {
                IdentifierInput {
                    key: k.field.clone(),
                    value: k.value.clone(),
                    source: k.source.clone(),
                }
                .check(def)?;
                ensure!(
                    k.account_id.is_empty() || good(&k.account_id),
                    "Invalid account"
                );
            }
            ensure!(
                seen.insert((&k.field, &k.value, k.scope()))
                    && !(k.scope().is_none() && self.entity.keys.get(&k.field) == Some(&k.value)),
                "That identifier is already on the card"
            );
        }
        Ok(())
    }
}

impl Interview {
    /// Counted drafts carry the account in the origin field. A client cannot
    /// supply this origin when proposing a manual interview.
    pub fn identifier_scope(&self) -> Option<Scope> {
        (!self.from.is_empty()).then(|| (self.answers[2].clone(), self.from.clone()))
    }

    pub(crate) fn identifier(&self) -> IdentifierInput {
        IdentifierInput {
            key: self.answers[0].clone(),
            value: self.answers[1].clone(),
            source: self.answers[2].clone(),
        }
    }
}

impl Intake<'_> {
    /// An explicitly typed opaque ID may already belong to a real account.
    /// Keep that account on the statement, even if another is connected later.
    pub(crate) fn dated_identifier(
        &self,
        input: IdentifierInput,
        mut scope: Option<Scope>,
    ) -> Result<ConfirmedIdentifier> {
        if scope.is_none() && identifiers::message_key(&input.key) {
            let mut accounts = BTreeSet::new();
            for e in self.records()? {
                if identifiers::values(&e, &input.key).contains(&input.value) {
                    accounts.extend(identifiers::scopes(&e));
                }
            }
            ensure!(
                accounts.len() <= 1,
                "Several accounts use this ID. Choose a proposal or specify the account in the world file"
            );
            scope = accounts.pop_first();
        }
        let (source, account_id) = scope.unwrap_or_else(|| (input.source.clone(), String::new()));
        Ok(ConfirmedIdentifier {
            basis: (source != input.source).then_some(input.source),
            key: RecordIdentifier {
                source,
                account_id,
                field: input.key,
                value: input.value,
            },
            since: self.now,
        })
    }

    pub fn record_index(&self) -> identifiers::Index<'_> {
        let mut index = identifiers::Index::default();
        for (id, p) in &self.profiles {
            let root = self.merged.get(id).unwrap_or(id);
            for (k, v) in &p.entity.keys {
                if identifiers::label(k).is_some() {
                    index.claim(k, v, None, root);
                }
            }
            for field in &p.identifiers {
                field.key.claim(&mut index, root);
            }
        }
        index
    }

    /// The user picks the target when more than one card accepts this field.
    /// Neither the display name nor words in a record decide the target.
    pub fn targets(&self, key: &str) -> Vec<&str> {
        self.profiles
            .iter()
            .filter_map(|(id, p)| {
                let def = self.schema.kinds.get(&p.entity.kind)?;
                (!self.merged.contains_key(id) && def.keys.iter().any(|k| k == key))
                    .then_some(id.as_str())
            })
            .collect()
    }
}

#[derive(Default)]
struct Evidence {
    count: usize,
    sources: BTreeSet<String>,
}

/// One draft per unclaimed field and value, however many cards could take it.
pub(crate) struct Counts<'a> {
    fields: BTreeMap<&'static str, Vec<&'a str>>,
    known: identifiers::Index<'a>,
    counts: BTreeMap<(&'static str, String, Option<Scope>), Evidence>,
}

impl<'a> Counts<'a> {
    pub(crate) fn new(i: &'a Intake) -> Self {
        let fields = KEYS
            .iter()
            .map(|&(k, _)| (k, i.targets(k)))
            .filter(|(_, ids)| !ids.is_empty())
            .collect();
        let known = i.record_index();
        Self {
            fields,
            known,
            counts: BTreeMap::new(),
        }
    }

    pub(crate) fn see(&mut self, e: &Event, sources: &BTreeSet<String>) {
        if e.fields.contains_key("record") {
            return;
        }
        let mut scopes: Vec<_> = identifiers::scopes(e).into_iter().map(Some).collect();
        if scopes.is_empty() {
            scopes.push(None);
        }
        for &key in self.fields.keys() {
            for value in identifiers::values(e, key) {
                for scope in &scopes {
                    if !good(&value) || self.known.claimed(key, &value, scope) {
                        continue;
                    }
                    let hit = self
                        .counts
                        .entry((key, value.clone(), scope.clone()))
                        .or_default();
                    hit.count += 1;
                    hit.sources.extend(sources.iter().cloned());
                }
            }
        }
    }

    pub(crate) fn drafts(self, i: &Intake) -> Vec<Draft> {
        let mut out = vec![];
        for ((key, value, scope), hit) in self.counts {
            let count = hit.count;
            if count < 2 {
                continue;
            }
            let targets = &self.fields[key];
            let (to, name, kind) = if let [id] = targets.as_slice() {
                let p = &i.profiles[*id];
                (id.to_string(), p.name.clone(), p.entity.kind.to_string())
            } else {
                (String::new(), "Choose an entity".to_owned(), String::new())
            };
            let id = digest(&("record identifier", key, &value, &scope, &to));
            let sources: Vec<_> = hit.sources.into_iter().collect();
            let (source, account) = scope.unwrap_or_else(|| {
                let source = if sources.is_empty() {
                    "Observed records".into()
                } else {
                    sources.join(", ")
                };
                (source, String::new())
            });
            if !good(&source) || (!account.is_empty() && !good(&account)) {
                continue;
            }
            let what = match key {
                "channel_id" => "messages in channel",
                "series" => "meetings in series",
                "thread_id" => "messages in thread",
                "tracker_id" => "records with tracker ID",
                "file_address" => "records naming file",
                _ => "records with link",
            };
            let mut sentence = format!("{count} {what} {value}");
            if !account.is_empty() {
                sentence.push_str(&format!(" · {source} · {account}"));
            }
            if !good(&sentence) {
                continue;
            }
            out.push(Draft {
                id,
                count,
                sources,
                unclassified: false,
                input: Interview {
                    mode: Mode::Identifier,
                    kind,
                    name,
                    sentence,
                    to,
                    from: account,
                    answers: vec![key.into(), value, source],
                    identifiers: vec![],
                },
            });
        }
        out.sort_by_key(|d| std::cmp::Reverse(d.count));
        out
    }
}
