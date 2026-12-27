//! #23. Both clients use the same draft, decision and card code. Serialise
//! an entire load / decision / write so two tabs cannot confirm one proposal.
pub(crate) mod access;
pub(crate) mod card;
mod world;

use crate::{
    Route, RouteModule, Shared,
    context_items::ContextItems,
    map::{Wanted, filter::Filter},
    wire,
};
use advisor::situations::asks::PERSON;
use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::{Path, RawQuery, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use intake::alike::Choice;
use intake::methods::fit::telling;
use intake::{Intake, Interview, Profile, Statement};
use kernel::nouns::{BeliefId, BeliefState, EntityId};
use kernel::schema::Schema;
use memory::Memory;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
pub(crate) struct Routes {
    serial: Arc<Mutex<()>>,
}

pub fn routes(items: ContextItems) -> RouteModule {
    routes_with::<crate::remember::NoModel>(items)
}

/// Deployments with a gateway register intake::naming_prompt and supply
/// the same Door that provides the memory job with its gateway.
pub fn routes_with<D: crate::remember::Door>(items: ContextItems) -> RouteModule {
    let base = Routes::default();
    let world = base.clone();
    let card = base.clone();
    let attached = base.clone();
    let records = base.clone();
    let context = base.clone();
    RouteModule {
        name: "intake",
        routes: vec![
            Route::get("/view/world", move |State(s), RawQuery(query)| {
                world.run(s, move |s, i| {
                    world::view::<D>(s, i, Filter::of(query.as_deref())?)
                })
            }),
            Route::get(
                "/view/entity/{entity}",
                move |State(s), Path(id): Path<String>, RawQuery(query)| {
                    card.run(s, move |s, i| {
                        card::view(s, i, &id, Filter::of(query.as_deref())?, items)
                    })
                },
            ),
            Route::get(
                "/view/entity/{entity}/attached/{kind}",
                move |State(s), Path((id, kind)): Path<(String, String)>, RawQuery(query)| {
                    attached.run(s, move |s, i| {
                        let page = card::page(query.as_deref())?;
                        let filter = Filter::of_page(query.as_deref())?;
                        card::attached(s, i, &id, filter, items, &Wanted { kind, page })
                    })
                },
            ),
            Route::get(
                "/view/entity/{entity}/records",
                move |State(s), Path(id): Path<String>, RawQuery(query)| {
                    records.run(s, move |s, i| card::records(s, i, &id, query.as_deref()))
                },
            ),
            Route::post("/context", move |State(s), Json(q): Json<Query>| {
                context.run(s, move |s, i| card::context(s, i, &q.entity, items))
            }),
            Route::post("/intake", move |State(s), Json(a): Json<Action>| {
                base.run(s, move |s, i| change::<D>(s, i, a))
            }),
        ],
    }
}

impl Routes {
    pub(crate) async fn run(
        self,
        s: Shared,
        work: impl FnOnce(&Shared, &mut Intake<'_>) -> Result<Value> + Send + 'static,
    ) -> Response {
        let r = tokio::task::spawn_blocking(move || {
            let _lock = self
                .serial
                .lock()
                .map_err(|_| anyhow::anyhow!("Intake is unavailable"))?;
            let packs = wire::packs(s.root()).map_err(anyhow::Error::msg)?;
            let schema = wire::schema(&packs).map_err(anyhow::Error::msg)?;
            let mut i = Intake::open(s.db(), schema, s.now())?;
            work(&s, &mut i)
        })
        .await;
        let (code, data) = match r {
            Ok(Ok(v)) => (StatusCode::OK, v),
            Ok(Err(e)) => (StatusCode::BAD_REQUEST, json!({"error":format!("{e:#}")})),
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error":"World could not be read"}),
            ),
        };
        (code, [(header::CACHE_CONTROL, "no-store")], Json(data)).into_response()
    }
}

#[derive(Deserialize)]
struct Query {
    entity: String,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Action {
    Import {
        world: intake::world_import::WorldImport,
        #[serde(default)]
        apply: bool,
    },
    Draft {
        input: Interview,
        replace: Option<String>,
        /// The lead it is drafted from.
        lead: Option<String>,
    },
    /// Your agent's drafts of what stored records name, and what they add up to.
    Things(intake::things::HandIn),
    List,
    /// Mark the model changes so far reviewed, as Today's button does.
    Reviewed,
    Confirm {
        id: String,
    },
    Ignore {
        id: String,
    },
    Review {
        kind: String,
        reviews: Vec<String>,
        decision: intake::Decision,
    },
    Identify {
        entity: String,
        identifier: intake::world_import::RecordIdentifier,
    },
    Tie {
        entity: String,
        id: String,
    },
    Dismiss {
        id: String,
    },
    Untie {
        entity: String,
        previous: intake::world_import::ConfirmedIdentifier,
    },
    Merge {
        id: String,
    },
    Undo {
        id: String,
    },
    Settle {
        id: String,
        choice: Choice,
    },
    Connection {
        entity: String,
        previous: intake::Link,
        direction: String,
        strength: String,
    },
    Estimate {
        entity: String,
        previous: kernel::schema::AssumedRange,
        range: kernel::schema::AssumedRange,
        reviewed: Option<String>,
    },
    /// Corrects the name and the description on a card.
    Describe {
        entity: String,
        name: String,
        about: String,
    },
    /// Takes back a connection you confirmed.
    Unlink {
        entity: String,
        previous: intake::Link,
    },
    Observe {
        entity: String,
        when: String,
        then: String,
        /// Keep what the card holds for the same situation as well.
        #[serde(default)]
        both: bool,
    },
    Edit {
        entity: String,
        id: String,
        when: String,
        then: String,
    },
    Delete {
        entity: String,
        id: String,
    },
    Rebuild {
        entity: String,
    },
}

fn change<D: crate::remember::Door>(
    s: &Shared,
    i: &mut Intake<'_>,
    action: Action,
) -> Result<Value> {
    let mut out = json!({"ok":true});
    let known = people(i);
    match action {
        Action::Import { world, apply } => {
            out = i.import_world(world, apply)?;
            if !apply {
                return Ok(out);
            }
        }
        Action::Draft {
            input,
            replace,
            lead,
        } => {
            let sources = match lead {
                Some(id) => crate::map::read(s, i, &i.records()?)?.lead_sources(s, i, &id)?,
                None => Default::default(),
            };
            let draft = i.revise(input, replace.as_deref(), sources)?;
            out = world::reviewed(i, vec![json!(draft)])?.remove(0);
            out["identifierFields"] = json!(draft.input.identifier_fields(i));
        }
        Action::Things(drafting) => out = json!(i.hand_in(drafting)?),
        Action::List => {
            let mut pending = world::proposals::<D>(s, i)?.drafts;
            pending.extend(i.drafts()?.into_iter().filter(|d| d.count == 0));
            let rows = pending.iter().map(|d| json!(d)).collect();
            let mut rows = world::reviewed(i, rows)?;
            rows.extend(world::offered(s, i)?);
            return Ok(json!(rows));
        }
        Action::Reviewed => {
            let n = crate::decision::attention::review_changes(s.db(), s.now())?;
            out = json!({"reviewed":n});
        }
        Action::Confirm { id } => {
            if let Some(entity) = i.confirm_with_entity(&id)? {
                out["entity"] = json!(entity);
            }
        }
        Action::Ignore { id } => {
            let records = i.records()?;
            if crate::map::read(s, i, &records)?.is_lead(s, i, &id)? {
                i.ignore_lead(&id)?;
            } else {
                i.ignore(&id)?;
            }
        }
        Action::Review {
            kind,
            reviews,
            decision,
        } => {
            i.review(&kind, &reviews, decision)?;
            let verb = match decision {
                intake::Decision::Add => "Added",
                intake::Decision::Ignore => "Ignored",
            };
            out["message"] = json!(format!("{verb} {} proposals.", reviews.len()));
        }
        Action::Identify { entity, identifier } => i.add_identifier(&entity, identifier)?,
        Action::Tie { entity, id } => i.review_identifier(&id, Some(&entity))?,
        Action::Dismiss { id } => i.review_identifier(&id, None)?,
        Action::Untie { entity, previous } => i.remove_identifier(&entity, &previous)?,
        Action::Merge { id } => {
            i.merge(&id)?;
        }
        Action::Undo { id } => i.undo(&id)?,
        Action::Settle { id, choice } => {
            i.settle(&id, choice)?;
            out["message"] = json!(match choice {
                Choice::Same => "Merged. You can undo it in Found in your records.",
                Choice::PartOf => "Linked as part of.",
                Choice::Different => "Kept as two.",
            });
        }
        Action::Connection {
            entity,
            previous,
            direction,
            strength,
        } => {
            let mut profile = i.profiles.get(&entity).context("Unknown entity")?.clone();
            let link = profile
                .links
                .iter_mut()
                .find(|l| **l == previous)
                .context("The connection changed. Reopen the card before editing it.")?;
            link.direction = direction;
            link.strength = strength;
            ensure!(*link != previous, "The connection is unchanged.");
            i.save_profile(profile)?;
            out = json!({"message":"Connection updated. Earlier runs keep their original assumptions."});
        }
        Action::Estimate {
            entity,
            previous,
            range,
            reviewed,
        } => {
            let mut profile = i.profiles.get(&entity).context("Unknown entity")?.clone();
            ensure!(
                profile.range.as_ref() == Some(&previous) && previous.param == range.param,
                "This estimate changed. Reopen the card to review its current values."
            );
            ensure!(range != previous, "The estimate is unchanged.");
            if let Some(token) = &reviewed {
                ensure!(
                    crate::decision::attention::list(s.db(), s.now(), Some(&entity), &[])?
                        .iter()
                        .any(|n| !n.reviewed && &n.token == token),
                    "The source changed. Reopen the card and check the latest evidence."
                );
            }
            if let Some(estimate) = profile.entity.stated.get_mut("estimate") {
                *estimate = kernel::nouns::Value::Number(range.best);
            }
            profile.range = Some(range);
            i.save_profile(profile)?;
            if let Some(token) = reviewed {
                crate::decision::attention::acknowledge(s.db(), s.now(), &[token])?;
            }
            out = json!({"message":"Estimate revised. Earlier runs keep their original assumptions."});
        }
        Action::Describe {
            entity,
            name,
            about,
        } => {
            let mut profile = i.profiles.get(&entity).context("Unknown entity")?.clone();
            let line = |s: &str| !s.contains(['\r', '\n']) && s.len() <= 4096;
            ensure!(
                !name.trim().is_empty() && line(&name) && line(&about),
                "Give a name, and a description of at most one line"
            );
            let same = about.trim() == profile.about();
            ensure!(
                !same || name.trim() != profile.name,
                "The name and the description are unchanged."
            );
            profile.name = name.trim().to_owned();
            if !same {
                profile.description = about.trim().to_owned();
            }
            i.save_profile(profile)?;
            out = json!({"message":"Saved. What the card said before stays in its history."});
        }
        Action::Unlink { entity, previous } => {
            let mut profile = i.profiles.get(&entity).context("Unknown entity")?.clone();
            let at = profile.links.iter().position(|l| *l == previous);
            profile
                .links
                .remove(at.context("The connection changed. Reopen the card before editing it.")?);
            i.save_profile(profile)?;
            out = json!({"message":"Connection removed. Earlier runs keep their original assumptions."});
        }
        Action::Observe {
            entity,
            when,
            then,
            both,
        } => {
            let mut profile = i.profiles.get(&entity).context("Unknown entity")?.clone();
            let row = Statement {
                when: when.trim().to_owned(),
                then: then.trim().to_owned(),
            };
            ensure!(
                [&row.when, &row.then]
                    .iter()
                    .all(|v| !v.is_empty() && v.len() <= 4096 && !v.contains(['\r', '\n'])),
                "Enter a situation and an observed response."
            );
            if let Some(why) = memory::checkable::uncheckable(&row.when, &row.then) {
                anyhow::bail!(why);
            }
            let memory = Memory::open(s.db())?;
            let claim = memory::Claim {
                about: profile.entity.id.clone(),
                situation: row.when.clone(),
                behaviour: row.then.clone(),
            };
            if memory.confirm(&claim, s.now())? {
                out = json!({"message":"The card says so already. It is confirmed as of today."});
            } else if !both && let Some(held) = same_situation(s, &memory, &profile, &row.when)? {
                return Ok(json!({"held":held}));
            } else {
                ensure!(
                    !profile.statements.contains(&row),
                    "This observation is already on the card."
                );
                profile.statements.push(row);
                i.save_profile(profile)?;
                out = json!({"message":"Observation saved as your statement."});
            }
        }
        Action::Rebuild { entity } => {
            let p = i.profiles.get(&entity).context("Unknown entity")?;
            let r = Memory::open(s.db())?.rebuild(&p.entity.id, s.now())?;
            out = json!({"message":format!("Compared with raw episodes. {} differences. {}",r.differences.len(),if r.flagged{"Flagged for review."}else{"Live card unchanged."})});
        }
        Action::Edit {
            entity,
            id,
            when,
            then,
        } => edit(s, i, &entity, id, Some(Statement { when, then }))?,
        Action::Delete { entity, id } => edit(s, i, &entity, id, None)?,
    }
    let added = &people(i) - &known;
    // The choice is saved. If this cannot read the records, the next pass still will.
    if !added.is_empty()
        && let Ok(stored) = i.records()
    {
        crate::situations::people_added(s, &added, &stored);
    }
    s.events().publish("intake", json!({}));
    Ok(out)
}

/// How many people your records name that you have neither confirmed nor ignored, as
/// World proposes them. Asks are read only from people you confirmed, so none of theirs
/// is listed yet (issue 261). A list you only write to is not a person. No draft is saved.
/// `schema` saves reading the packs again when the caller holds them.
pub fn unconfirmed_people(s: &Shared, schema: Option<&Schema>) -> Result<usize> {
    Ok(counted(s, schema)?.n)
}

/// Why the records suggest no person, when it is that each sender wrote once (issue 332).
/// World lists those senders.
pub fn wrote_once(s: &Shared) -> Result<Option<&'static str>> {
    Ok(counted(s, None)?.once)
}

/// Counting reads every record and holds the store's one connection while it does, so a
/// count is kept until anything is written: `PRAGMA data_version` moves when another
/// connection commits, `total_changes` when this one writes.
fn counted(s: &Shared, schema: Option<&Schema>) -> Result<Counted> {
    let state = s.db().read_sql(|c| {
        let version: i64 = c.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        Ok((version, c.total_changes()))
    })?;
    let kept = || COUNTED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(&counted) = kept().get(s.root())
        && counted.at == state
    {
        return Ok(counted);
    }
    let schema = match schema {
        Some(schema) => schema.clone(),
        None => wire::packs(s.root())
            .and_then(|packs| wire::schema(&packs))
            .map_err(anyhow::Error::msg)?,
    };
    let i = Intake::open(s.db(), schema, s.now())?;
    let counts = i.current_counts()?;
    let people = counts.drafts.iter().filter(|d| d.input.kind == PERSON);
    let counted = Counted {
        at: state,
        n: people.count(),
        once: (!counts.once.senders.is_empty()).then_some(counts.once.why),
    };
    kept().insert(s.root().to_path_buf(), counted);
    Ok(counted)
}

/// The last count in each data folder.
static COUNTED: Mutex<BTreeMap<PathBuf, Counted>> = Mutex::new(BTreeMap::new());

/// A count, and the store's `data_version` and `total_changes` when it was made.
#[derive(Clone, Copy)]
struct Counted {
    at: (i64, u64),
    n: usize,
    once: Option<&'static str>,
}

fn people(i: &Intake<'_>) -> BTreeSet<EntityId> {
    let entities = i.profiles.values().map(|p| &p.entity);
    entities
        .filter(|e| e.kind.as_str() == PERSON)
        .map(|e| e.id.clone())
        .collect()
}

/// What you stated about the same situation, newest first: one of the two tells nothing
/// of it that the other does not. Whether it still holds is yours to say.
fn same_situation(s: &Shared, memory: &Memory, p: &Profile, when: &str) -> Result<Option<Value>> {
    let name = telling(&p.name);
    let of = |text: &str| &telling(text) - &name;
    let new = of(when);
    let mut held = memory.beliefs(&p.entity.id, s.now())?;
    held.retain(|b| {
        let old = of(&b.claim.situation);
        b.origin == memory::BeliefOrigin::Stated
            && b.belief.state != BeliefState::Closed
            && !old.is_empty()
            && !new.is_empty()
            && (old.is_subset(&new) || new.is_subset(&old))
    });
    held.sort_by_key(|b| std::cmp::Reverse(b.last_seen));
    let rows = held.iter().map(|b| {
        json!({"id":b.belief.id,"when":b.claim.situation,"then":b.claim.behaviour,"at":b.last_seen})
    });
    Ok((!held.is_empty()).then(|| rows.collect()))
}

fn edit(
    s: &Shared,
    i: &mut Intake<'_>,
    entity: &str,
    id: String,
    replacement: Option<Statement>,
) -> Result<()> {
    let memory = Memory::open(s.db())?;
    let mut profile = i.profiles.get(entity).context("Unknown entity")?.clone();
    let id = BeliefId::new(id);
    let b = memory.belief(&id)?.context("No such belief")?;
    ensure!(
        b.claim.about == profile.entity.id && b.belief.state != BeliefState::Closed,
        "That row is no longer on the card"
    );
    let previous = Statement {
        when: b.claim.situation,
        then: b.claim.behaviour,
    };
    let managed =
        profile.statements.contains(&previous) && b.origin == memory::BeliefOrigin::Stated;
    if managed {
        profile.statements.retain(|s| s != &previous);
    }
    if let Some(new) = replacement {
        if let Some(why) = memory::checkable::uncheckable(&new.when, &new.then) {
            anyhow::bail!(why)
        }
        if !profile.statements.contains(&new) {
            profile.statements.push(new);
        }
    }
    if !managed {
        profile.closed.push(id);
    }
    i.save_profile(profile)
}

pub(crate) fn kind_name(kind: &str) -> &str {
    kind.rsplit('/').next().unwrap_or(kind)
}
