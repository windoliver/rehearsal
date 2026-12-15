//! A bounded batch of interview answers. Approval is never taken from the file.
//! Stage every change in memory before using the ordinary versioned intake path.
use crate::{Intake, Interview, Mode, files};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorldImport {
    #[serde(default)]
    kinds: Vec<Kind>,
    #[serde(default)]
    entities: Vec<Card>,
    #[serde(default)]
    links: Vec<Edge>,
    #[serde(default)]
    identifiers: Vec<IdentifierChange>,
}

/// An opaque id is meaningful only within the account and field where it was recorded.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecordIdentifier {
    pub source: String,
    pub account_id: String,
    pub field: String,
    pub value: String,
}

impl RecordIdentifier {
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(
            matches!(self.field.as_str(), "thread_id" | "channel_id"),
            "Choose a message thread or channel"
        );
        for s in [&self.source, &self.account_id, &self.value] {
            ensure!(
                !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control),
                "Use a source, account and identifier on one line each"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ConfirmedIdentifier {
    pub key: RecordIdentifier,
    pub since: kernel::nouns::Time,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basis: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct IdentifierChange {
    entity: String,
    #[serde(default)]
    remove: bool,
    #[serde(flatten)]
    key: RecordIdentifier,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Kind {
    name: String,
    sentence: String,
    event: String,
    dependencies: String,
    prediction: String,
    source: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
enum Card {
    Thing {
        kind: String,
        name: String,
        sentence: String,
        event: String,
        dependencies: String,
        prediction: String,
        source: String,
        #[serde(default)]
        identifiers: Vec<crate::IdentifierInput>,
    },
    Number {
        kind: String,
        name: String,
        sentence: String,
        measure: String,
        low: f64,
        best: f64,
        high: f64,
        confidence: f64,
        #[serde(default)]
        identifiers: Vec<crate::IdentifierInput>,
    },
    Person {
        name: String,
        sentence: String,
        exchange: String,
        when: String,
        response: String,
        handle: String,
        source: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    from: String,
    to: String,
    label: String,
    sentence: String,
    direction: String,
    strength: String,
}

impl WorldImport {
    fn rows(self) -> Result<(Vec<Interview>, Vec<IdentifierChange>)> {
        let count =
            self.kinds.len() + self.entities.len() + self.links.len() + self.identifiers.len();
        ensure!(
            (1..=256).contains(&count),
            "Use 1 to 256 kinds, entities, links and identifiers per file"
        );
        let mut rows = Vec::with_capacity(count);
        let row = |mode, kind, name, sentence, answers| Interview {
            mode,
            kind,
            name,
            sentence,
            answers,
            from: String::new(),
            to: String::new(),
            identifiers: vec![],
        };
        for k in self.kinds {
            rows.push(row(
                Mode::Kind,
                k.name.clone(),
                k.name,
                k.sentence,
                vec![k.event, k.dependencies, k.prediction, k.source],
            ));
        }
        for card in self.entities {
            rows.push(match card {
                Card::Thing {
                    kind,
                    name,
                    sentence,
                    event,
                    dependencies,
                    prediction,
                    source,
                    identifiers,
                } => Interview {
                    identifiers,
                    ..row(
                        Mode::Thing,
                        kind,
                        name,
                        sentence,
                        vec![event, dependencies, prediction, source],
                    )
                },
                Card::Number {
                    kind,
                    name,
                    sentence,
                    measure,
                    low,
                    best,
                    high,
                    confidence,
                    identifiers,
                } => Interview {
                    identifiers,
                    ..row(
                        Mode::Number,
                        kind,
                        name,
                        sentence,
                        vec![
                            measure,
                            low.to_string(),
                            high.to_string(),
                            best.to_string(),
                            confidence.to_string(),
                        ],
                    )
                },
                Card::Person {
                    name,
                    sentence,
                    exchange,
                    when,
                    response,
                    handle,
                    source,
                } => row(
                    Mode::Person,
                    "person".into(),
                    name,
                    sentence,
                    vec![exchange, when, response, handle, source],
                ),
            });
        }
        for e in self.links {
            rows.push(Interview {
                mode: Mode::Link,
                kind: String::new(),
                name: e.label,
                sentence: e.sentence,
                from: e.from,
                to: e.to,
                answers: vec![e.direction, e.strength],
                identifiers: vec![],
            });
        }
        Ok((rows, self.identifiers))
    }
}

impl Intake<'_> {
    pub fn import_world(&mut self, world: WorldImport, apply: bool) -> Result<Value> {
        let (rows, identifiers) = world.rows()?;
        let mut staged = Intake {
            db: self.db,
            now: self.now,
            schema: self.schema.clone(),
            profiles: self.profiles.clone(),
            merged: self.merged.clone(),
        };
        let identities = ingest::Identities::open(self.db)?;
        let mut handles = BTreeSet::new();
        let mut destinations = BTreeMap::new();
        let mut reserve = |object: String, default: String| -> Result<()> {
            let file = self.destination(&object, default)?;
            ensure!(
                destinations
                    .insert(file.to_lowercase(), object.clone())
                    .is_none_or(|prev| prev == object),
                "Conflicting definitions for {file}"
            );
            Ok(())
        };
        let (mut kinds, mut entities, mut links) = (vec![], vec![], vec![]);
        for input in &rows {
            input.check(&staged).with_context(|| {
                format!(
                    "Invalid {} {}",
                    if input.mode == Mode::Link {
                        "link"
                    } else {
                        "entry"
                    },
                    input.name
                )
            })?;
            if input.mode == Mode::Link {
                ensure!(
                    !staged.merged.contains_key(&input.from)
                        && !staged.merged.contains_key(&input.to),
                    "Use the current entity for this link"
                );
                ensure!(
                    !staged.profiles[&input.from]
                        .links
                        .iter()
                        .any(|l| l.to == input.to && l.label == input.name),
                    "That link already exists"
                );
                links.push(json!({"from":input.from,"to":input.to,"label":input.name,"direction":input.answers[0],"strength":input.answers[1]}));
            } else {
                let kind = input.kind_id(&staged);
                if let Some(tail) = kind.strip_prefix("yours/") {
                    ensure!(
                        !tail.is_empty()
                            && tail.len() <= 100
                            && tail
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                        "Invalid custom kind id"
                    );
                }
                if input.mode == Mode::Person {
                    let key = &input.answers[3];
                    ensure!(
                        handles.insert(privacy::handle(key))
                            && identities.entity_of(key)?.is_none(),
                        "That handle is already in use"
                    );
                }
            }
            let (def, profile) = staged.prepare(input.clone(), vec![])?;
            if let Some(d) = def {
                files::validate_kind(&d)?;
                reserve(
                    format!("kind:{}", d.kind),
                    format!("{}.yaml", &d.kind.as_str()[6..]),
                )?;
                if !staged.schema.kinds.contains_key(&d.kind) {
                    kinds.push(json!({"id":d.kind,"name":input.kind}));
                }
                staged.schema.kinds.insert(d.kind.clone(), d);
            }
            if let Some(p) = profile {
                crate::packs::writable(self.db, &p.entity.kind)?;
                p.validate(&staged.schema, &staged.profiles.keys().cloned().collect())?;
                let id = p.entity.id.to_string();
                reserve(format!("entity:{id}"), format!("entity-{id}.yaml"))?;
                if input.mode != Mode::Link {
                    entities
                        .push(json!({"id":id,"kind":p.entity.kind,"name":p.name,"range":p.range,"identifiers":input.identifiers}));
                }
                staged.profiles.insert(id, p);
            }
        }
        // Resolve all destinations before saving any. This also supports attaching
        // a thread to an existing entity without replacing its other statements.
        let mut touched = BTreeSet::new();
        for change in &identifiers {
            let id = &change.entity;
            let p = staged
                .profiles
                .get_mut(id)
                .context("Unknown entity for this identifier")?;
            ensure!(
                !staged.merged.contains_key(id),
                "Use the current entity for this identifier"
            );
            change.key.check()?;
            crate::packs::writable(self.db, &p.entity.kind)?;
            reserve(format!("entity:{id}"), format!("entity-{id}.yaml"))?;
            if change.remove {
                p.identifiers.retain(|entry| entry.key != change.key);
            } else if !p.identifiers.iter().any(|entry| entry.key == change.key) {
                p.identifiers.push(ConfirmedIdentifier {
                    key: change.key.clone(),
                    basis: None,
                    since: self.now,
                });
            }
            touched.insert(id);
        }
        if apply {
            for input in rows {
                let draft = self.propose(input)?;
                self.confirm(&draft.id)?;
            }
            for id in touched {
                let mut p = self.profiles[id].clone();
                p.identifiers.clone_from(&staged.profiles[id].identifiers);
                self.save_profile(p)?;
            }
        }
        Ok(
            json!({"applied":apply,"kinds":kinds,"entities":entities,"links":links,"identifiers":identifiers}),
        )
    }
}
