//! The same ordered interview is served to the browser and the terminal.
//! Narrative is recorded verbatim. Only the specific answers form claims.
use crate::{Intake, Link, Profile, Statement};
use anyhow::{Result, ensure};
use kernel::nouns::{Entity, Value, namespace_of};
use kernel::schema::{AssumedRange, AttributeDef, KindDef, ValueType};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Thing,
    Kind,
    Person,
    Number,
    Link,
    Record,
}

/// How many of a person's questions, from the first, are about one exchange with them.
const EXCHANGE: usize = 3;

pub fn questions(mode: Mode) -> &'static [&'static str] {
    match mode {
        Mode::Kind | Mode::Thing => &[
            "What can happen to it?",
            "What does it depend on?",
            "What do you want to predict?",
            "Where does evidence show up?",
        ],
        Mode::Person => &[
            "Describe one recent exchange in your own words, or leave this and the next two blank.",
            "In what situation did this happen?",
            "What did they do?",
            "Which address or handle identifies them?",
            "Where does evidence show up?",
        ],
        Mode::Number => &[
            "What number do you want to predict?",
            "What is the lowest value?",
            "What is the highest value?",
            "What is your best guess?",
            "How sure are you, in percent?",
        ],
        Mode::Link => &[
            "Which way does it push? (up or down)",
            "How strongly? (weak, medium or strong)",
        ],
        Mode::Record => &[],
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interview {
    pub mode: Mode,
    pub name: String,
    pub sentence: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub answers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identifiers: Vec<crate::world_import::RecordIdentifier>,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
}

pub(crate) fn slug(name: &str) -> String {
    let s = name.to_ascii_lowercase();
    let words = s
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if words.is_empty() || words.len() > 80 {
        format!("item-{}", &kernel::ledger::digest(&name)[..16])
    } else {
        words
    }
}

impl Interview {
    pub fn identifier_fields<'a>(&self, i: &'a Intake) -> Vec<&'a str> {
        if !matches!(self.mode, Mode::Thing | Mode::Number) {
            return vec![];
        }
        let kind = self.kind_id(i);
        i.schema
            .kinds
            .get(&kind.as_str().into())
            .into_iter()
            .flat_map(crate::identifiers::fields)
            .collect()
    }

    pub fn range(&self) -> Result<AssumedRange> {
        ensure!(
            self.mode == Mode::Number && self.answers.len() == 5,
            "Provide the number and all four estimates"
        );
        let a = &self.answers;
        let (low, high, best, sure) = (
            a[1].parse::<f64>()?,
            a[2].parse::<f64>()?,
            a[3].parse::<f64>()?,
            a[4].trim_end_matches('%').parse::<f64>()? / 100.,
        );
        // No personal calibration yet. Pad each end by a tenth of the
        // supplied width and preserve the exact original answers for review.
        let pad = (high - low) * 0.1;
        ensure!(
            low <= best
                && best <= high
                && low - pad < low
                && high + pad > high
                && (low - pad).is_finite()
                && (high + pad).is_finite()
                && sure > 0.
                && sure <= 1.,
            "Use a finite range, a guess inside it and a confidence from 0 to 100"
        );
        Ok(AssumedRange {
            param: a[0].clone(),
            low: low - pad,
            best,
            high: high + pad,
            sure,
        })
    }

    pub(crate) fn kind_id(&self, i: &Intake) -> String {
        if self.kind.contains('/') {
            return self.kind.clone();
        }
        let name = slug(&self.kind);
        let shipped = format!("people/{name}");
        if self.mode != Mode::Kind && i.schema.kinds.contains_key(&shipped.as_str().into()) {
            shipped
        } else {
            format!("yours/{name}")
        }
    }

    pub(crate) fn entity_id(&self, i: &Intake) -> String {
        // Two transcripts can each have a speaker called Alex. Confirming
        // one label never attaches it to another Alex's records.
        if self.mode == Mode::Record && self.from.starts_with("transcript-") {
            slug(&self.from)
        } else if self.mode == Mode::Record
            && let Some(kind) = i.schema.kinds.get(&self.kind_id(i).as_str().into())
            && crate::named::identifier(kind).is_some()
        {
            // The id its notices already name it by.
            crate::named::id(&self.from)
        } else {
            let id = slug(&self.name);
            let Some(taken) = i.profiles.get(&id) else {
                return id;
            };
            let other_name = |p: &Profile| p.name.trim() != self.name.trim();
            match self.mode {
                // Distinct addresses (or two model-supplied display names) can
                // have the same slug. Never replace another correspondent's card.
                Mode::Record => format!("item-{}", &kernel::ledger::digest(&self.from)[..16]),
                // One name written two ways is a pair to ask about (#186).
                Mode::Thing | Mode::Number
                    if taken.entity.kind.as_str() == self.kind_id(i)
                        && other_name(taken)
                        && crate::alike::alike(&taken.name, &self.name).is_some() =>
                {
                    (2..)
                        .map(|n| format!("{id}-{n}"))
                        .find(|id| i.profiles.get(id).is_none_or(|p| !other_name(p)))
                        .expect("some number is free")
                }
                _ => id,
            }
        }
    }

    /// Whether you add a person with no exchange. A person is worth adding for who they
    /// are: asked for an exchange, people give the last one, which is often small talk, and
    /// it then stands on the card as what the person does.
    fn no_exchange(&self) -> bool {
        self.mode == Mode::Person
            && self.answers.len() == questions(self.mode).len()
            && self.answers[..EXCHANGE].iter().all(|a| a.trim().is_empty())
    }

    pub(crate) fn check(&self, i: &Intake) -> Result<()> {
        let good = |s: &str| !s.trim().is_empty() && !s.contains(['\r', '\n']) && s.len() <= 4096;
        ensure!(
            good(&self.name) && good(&self.sentence),
            "Give a name and a one-line description"
        );
        let skipped = if self.no_exchange() { EXCHANGE } else { 0 };
        ensure!(
            self.answers.len() == questions(self.mode).len()
                && self.answers[skipped..].iter().all(|s| good(s)),
            "Complete the interview first"
        );
        let a = &self.answers;
        if !self.identifiers.is_empty() {
            ensure!(
                matches!(self.mode, Mode::Thing | Mode::Number),
                "Add identifiers to an entity"
            );
            let kind = self.kind_id(i);
            let def = i
                .schema
                .kinds
                .get(&kind.as_str().into())
                .ok_or_else(|| anyhow::anyhow!("This kind has no record identifiers"))?;
            crate::identifiers::validate(def, self.identifiers.iter())?;
        }
        if self.mode == Mode::Link {
            ensure!(
                self.from != self.to
                    && i.profiles.contains_key(&self.from)
                    && i.profiles.contains_key(&self.to),
                "Choose two different entities"
            );
            ensure!(
                matches!(a[0].as_str(), "up" | "down")
                    && matches!(a[1].as_str(), "weak" | "medium" | "strong"),
                "Choose a direction and strength"
            );
            return Ok(());
        }
        ensure!(good(&self.kind), "Give a kind");
        let kind = self.kind_id(i);
        let known = i.schema.kinds.contains_key(&kind.as_str().into());
        ensure!(
            known || namespace_of(&kind) == Some("yours"),
            "Unknown kind"
        );
        if self.mode == Mode::Kind {
            ensure!(!known, "That kind already exists");
        } else {
            ensure!(
                !i.profiles.contains_key(&self.entity_id(i)),
                "That name is already in use"
            );
        }
        if self.mode == Mode::Number {
            self.range()?;
        }
        if self.mode == Mode::Person
            && !self.no_exchange()
            && let Some(why) = memory::checkable::uncheckable(&a[1], &a[2])
        {
            anyhow::bail!(why);
        }
        Ok(())
    }

    /// Whether a person's row says something particular about them: checked while you
    /// write it and again when you confirm it.
    pub(crate) fn particular(&self, i: &Intake) -> Result<()> {
        if self.mode != Mode::Person || self.no_exchange() {
            return Ok(());
        }
        let row = Statement {
            when: self.answers[1].clone(),
            then: self.answers[2].clone(),
        };
        i.particular(&self.entity_id(i).as_str().into(), &self.name, &row)
    }
}

impl Intake<'_> {
    pub(crate) fn publish(&mut self, input: Interview, sources: Vec<String>) -> Result<()> {
        let (definition, profile) = self.prepare(input, sources)?;
        if let Some(def) = definition {
            self.save_kind(def)?;
        }
        if let Some(p) = profile {
            self.save_profile(p)?;
        }
        Ok(())
    }

    pub(crate) fn prepare(
        &self,
        input: Interview,
        mut sources: Vec<String>,
    ) -> Result<(Option<KindDef>, Option<Profile>)> {
        let a = &input.answers;
        if input.mode == Mode::Link {
            let mut p = self.profiles[&input.from].clone();
            p.links.push(Link {
                to: input.to.clone(),
                label: input.name,
                direction: a[0].clone(),
                strength: a[1].clone(),
                since: self.now,
            });
            return Ok((None, Some(p)));
        }
        let kind = input.kind_id(self);
        let key = kind.as_str().into();
        let mut def = self
            .schema
            .kinds
            .get(&key)
            .cloned()
            .unwrap_or_else(|| KindDef {
                kind: key.clone(),
                version: 1,
                about: format!(
                    "{} · e.g. {}",
                    input.sentence.trim_end_matches('.'),
                    input.name
                ),
                keys: vec!["handle".into()],
                attributes: Default::default(),
                events: Default::default(),
                relations: Default::default(),
            });
        let mut entity = Entity {
            id: input.entity_id(self).as_str().into(),
            kind: key.clone(),
            keys: Default::default(),
            stated: Default::default(),
        };
        let identify = |entity: &mut Entity, handle: &str| {
            let preferred = if handle.contains('@') {
                "email"
            } else {
                "handle"
            };
            if let Some(key) = def.keys.iter().find(|k| *k == preferred).or_else(|| {
                def.keys
                    .iter()
                    .find(|k| matches!(k.as_str(), "name" | "handle" | "email"))
            }) {
                entity.keys.insert(key.clone(), handle.to_owned());
            }
        };
        let mut statements = vec![];
        let mut range = None;
        let mut account = None;
        let mut prediction = None;
        let mut values = vec![];
        match input.mode {
            Mode::Number => {
                let r = input.range()?;
                values.push(("estimate", Value::Number(r.best), a[0].as_str()));
                prediction = Some(r.param.clone());
                range = Some(r);
            }
            Mode::Person => {
                if !input.no_exchange() {
                    account = Some(a[0].clone());
                    statements.push(Statement {
                        when: a[1].clone(),
                        then: a[2].clone(),
                    });
                }
                identify(&mut entity, &a[3]);
                sources.push(a[4].clone());
            }
            Mode::Thing | Mode::Kind => {
                values.push(("event", Value::Text(a[0].clone()), "Possible event"));
                values.push(("dependency", Value::Text(a[1].clone()), "Dependency"));
                if input.mode == Mode::Kind {
                    values.push(("prediction", Value::Text(a[2].clone()), "Forecast question"));
                    values.push(("evidence", Value::Text(a[3].clone()), "Source of evidence"));
                }
                prediction = Some(a[2].clone());
                sources.push(a[3].clone());
            }
            Mode::Record => match crate::named::identifier(&def) {
                Some(key) => {
                    entity.keys.insert(key.to_owned(), input.from.clone());
                }
                None => identify(&mut entity, &input.from),
            },
            Mode::Link => unreachable!(),
        }
        if matches!(input.mode, Mode::Thing | Mode::Number) && !input.from.is_empty() {
            identify(&mut entity, &input.from);
        }
        for (name, v, about) in values {
            if kind.starts_with("yours/") {
                let number = v.as_number().is_some();
                def.attributes
                    .entry(name.into())
                    .or_insert_with(|| AttributeDef {
                        value_type: if number {
                            ValueType::Number
                        } else {
                            ValueType::Text
                        },
                        unit: number.then(|| "units".into()),
                        values: vec![],
                        about: format!("{about}, e.g. {v}"),
                        observer: None,
                    });
            }
            if def.attributes.contains_key(name) {
                entity.stated.insert(name.into(), v);
            }
        }
        let changed = (self.schema.kinds.get(&key) != Some(&def)).then_some(def);
        if input.mode == Mode::Kind {
            return Ok((changed, None));
        }
        Ok((
            changed,
            Some(Profile {
                entity,
                name: input.name,
                description: input.sentence,
                account,
                sources,
                range,
                prediction,
                statements,
                statuses: vec![],
                closed: vec![],
                links: vec![],
                identifiers: input
                    .identifiers
                    .into_iter()
                    .map(|key| key.stated(self.now))
                    .collect(),
            }),
        ))
    }
}
