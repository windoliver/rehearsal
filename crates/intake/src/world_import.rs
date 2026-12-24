//! A bounded batch of interview answers. Approval is never taken from the file.
//! Stage every change in memory before using the ordinary versioned intake path.
use crate::alike::{Alike, Choice, Names, part_of};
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
    /// Your choice on each pair the preview shows.
    #[serde(default)]
    duplicates: Vec<Duplicate>,
}

/// Reads as a sentence: this entity is the same as, part of or different from that one.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Duplicate {
    entity: String,
    #[serde(default)]
    same_as: Option<String>,
    #[serde(default)]
    part_of: Option<String>,
    #[serde(default)]
    different_from: Option<String>,
}

impl Duplicate {
    fn choice(&self) -> Result<(Choice, &str)> {
        match (&self.same_as, &self.part_of, &self.different_from) {
            (Some(other), None, None) => Ok((Choice::Same, other)),
            (None, Some(other), None) => Ok((Choice::PartOf, other)),
            (None, None, Some(other)) => Ok((Choice::Different, other)),
            _ => anyhow::bail!(
                "Give {} one of same_as, part_of and different_from",
                self.entity
            ),
        }
    }
}

/// A pair as the preview shows it, with each choice as the file takes it.
fn offer(pair: &Alike, choice: Option<Choice>) -> Value {
    let choices: serde_json::Map<_, _> = Choice::ALL
        .into_iter()
        .map(|c| {
            let (entity, other) = pair.ends(c);
            let key = match c {
                Choice::Same => "same_as",
                Choice::PartOf => "part_of",
                Choice::Different => "different_from",
            };
            (c.label().to_owned(), json!({"entity":entity, key:other}))
        })
        .collect();
    let mut row = json!(pair);
    row["detail"] = json!(pair.detail());
    row["choice"] = json!(choice.map(Choice::label));
    row["choices"] = json!(choices);
    row
}

/// An opaque id is meaningful only within the account and field where it was recorded.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct RecordIdentifier {
    pub source: String,
    #[serde(default)]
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
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        identifiers: Vec<RecordIdentifier>,
        name: String,
        sentence: String,
        event: String,
        dependencies: String,
        prediction: String,
        source: String,
    },
    Number {
        kind: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        identifiers: Vec<RecordIdentifier>,
        name: String,
        sentence: String,
        measure: String,
        low: f64,
        best: f64,
        high: f64,
        confidence: f64,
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
        let row = |mode, kind, name, sentence, answers, identifiers| Interview {
            mode,
            kind,
            name,
            sentence,
            answers,
            identifiers,
            from: String::new(),
            to: String::new(),
        };
        for k in self.kinds {
            rows.push(row(
                Mode::Kind,
                k.name.clone(),
                k.name,
                k.sentence,
                vec![k.event, k.dependencies, k.prediction, k.source],
                vec![],
            ));
        }
        for card in self.entities {
            rows.push(match card {
                Card::Thing {
                    identifiers,
                    kind,
                    name,
                    sentence,
                    event,
                    dependencies,
                    prediction,
                    source,
                } => row(
                    Mode::Thing,
                    kind,
                    name,
                    sentence,
                    vec![event, dependencies, prediction, source],
                    identifiers,
                ),
                Card::Number {
                    identifiers,
                    kind,
                    name,
                    sentence,
                    measure,
                    low,
                    best,
                    high,
                    confidence,
                } => row(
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
                    identifiers,
                ),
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
                    vec![],
                ),
            });
        }
        for e in self.links {
            rows.push(Interview {
                mode: Mode::Link,
                identifiers: vec![],
                kind: String::new(),
                name: e.label,
                sentence: e.sentence,
                from: e.from,
                to: e.to,
                answers: vec![e.direction, e.strength],
            });
        }
        Ok((rows, self.identifiers))
    }
}

impl Intake<'_> {
    pub fn import_world(&mut self, mut world: WorldImport, apply: bool) -> Result<Value> {
        let duplicates = std::mem::take(&mut world.duplicates);
        let (rows, identifiers) = world.rows()?;
        let mut staged = Intake {
            db: self.db,
            now: self.now,
            schema: self.schema.clone(),
            profiles: self.profiles.clone(),
            merged: self.merged.clone(),
            merged_at: self.merged_at.clone(),
            asked: BTreeSet::new(),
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
        let mut names = Names::of(self);
        let mut pairs = vec![];
        // Rows that say nothing particular: all are named at once, so one edit fixes them.
        let mut shared = vec![];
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
            if let Err(why) = input.particular(&staged) {
                shared.push(why.to_string());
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
                    let near = names.near(&id, &p.entity.kind, &p.name);
                    pairs.extend(near.into_iter().map(|pair| (pair, None)));
                    names.add(&id, &p.entity.kind, &p.name);
                    entities
                        .push(json!({"id":id,"kind":p.entity.kind,"name":p.name,"range":p.range,"identifiers":input.identifiers}));
                }
                staged.profiles.insert(id, p);
            }
        }
        ensure!(shared.is_empty(), shared.join("\n"));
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
                    since: self.now,
                });
            }
            touched.insert(id);
        }
        for answer in &duplicates {
            let (choice, other) = answer.choice()?;
            let entity = &answer.entity;
            let (_, chosen) = pairs
                .iter_mut()
                .find(|(pair, _)| pair.joins(entity, other))
                .with_context(|| format!("The preview shows no pair of {entity} and {other}"))?;
            ensure!(chosen.is_none(), "Choose once for {entity} and {other}");
            match choice {
                Choice::Same => {
                    staged.joinable(entity, other)?;
                    staged.merged.insert(entity.clone(), other.to_owned());
                }
                Choice::PartOf => {
                    let l = part_of(other, self.now);
                    links.push(json!({"from":entity,"to":l.to,"label":l.label,"direction":l.direction,"strength":l.strength}));
                }
                Choice::Different => {}
            }
            *chosen = Some((choice, entity, other));
        }
        let asked: Vec<_> = pairs.iter().map(|(pair, _)| pair.id.clone()).collect();
        // A name that is another one's needs no second choice, nor does an earlier pair.
        let settled = self.past_drafts()?;
        pairs.retain(|(pair, chosen)| {
            chosen.is_some()
                || !settled.contains(&pair.id)
                    && ![&pair.entity, &pair.other]
                        .iter()
                        .any(|id| staged.merged.contains_key(*id))
        });
        if apply {
            if let Some((pair, _)) = pairs.iter().find(|(_, chosen)| chosen.is_none()) {
                anyhow::bail!(
                    "{} may be {}. Add your choice from the preview to duplicates in the file",
                    pair.name,
                    pair.other_name
                );
            }
            self.asked.extend(asked);
            for input in rows {
                let draft = self.propose(input)?;
                self.confirm(&draft.id)?;
            }
            for id in touched {
                let mut p = self.profiles[id].clone();
                p.identifiers.clone_from(&staged.profiles[id].identifiers);
                self.save_profile(p)?;
            }
            for (pair, chosen) in &pairs {
                if let Some((choice, entity, other)) = chosen {
                    self.choose(pair, *choice, entity, other)?;
                }
            }
        }
        let duplicates: Vec<_> = pairs
            .iter()
            .map(|(pair, chosen)| offer(pair, chosen.map(|(choice, ..)| choice)))
            .collect();
        Ok(
            json!({"applied":apply,"kinds":kinds,"entities":entities,"links":links,"identifiers":identifiers,"duplicates":duplicates}),
        )
    }
}
