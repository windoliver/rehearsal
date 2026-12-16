//! Who else a choice touches (issue 256). Two routes, one answer:
//!
//! - `GET /view/compare/{situation}/touches`, for Compare, which is on this machine. Under
//!   Compare's path, so the page's list of served views names no screen that is not one.
//! - `GET /situations/{situation}/touches`, for the CLI and the agent tools. It leaves out
//!   what is kept on this machine, by the rule and the code of the map's own answers.
//!
//! Each lists the confirmed links of the situation's subject, the first five, and says of
//! each whether a behaviour its comparison's run depends on reads it. It only reads:
//! nothing here feeds a run, a share, a range or a ranking.

use advisor::runs::Runner;
use advisor::situations::{self, Advisor, Error};
use anyhow::{Result, anyhow};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use intake::Intake;
use kernel::nouns::RelationTypeId;
use kernel::schema::{BehaviourDef, Schema};
use serde::Serialize;
use serde_json::json;

use crate::map::ask::{self, Door, Named};
use crate::{Route, RouteModule, Shared, wire};

/// The most links listed. Every confirmed link is counted.
pub const LIMIT: usize = 5;

pub fn routes() -> RouteModule {
    RouteModule {
        name: "touches",
        routes: vec![
            Route::get("/view/compare/{id}/touches", screen),
            Route::get("/situations/{id}/touches", agent),
        ],
    }
}

/// The confirmed links of a decision's subject, at one door.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Touches {
    /// The subject stays on this machine, so this door names and counts nothing.
    pub kept: bool,
    /// Its confirmed links, listed here or not.
    pub matched: usize,
    /// Those that end at an entity kept on this machine.
    pub withheld: usize,
    pub links: Vec<Touch>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Touch {
    pub from: Named,
    pub to: Named,
    /// The link in words, with the way it pushes and how strongly where you said so.
    pub label: String,
    /// A behaviour that this comparison's run depends on reads the link.
    pub played: bool,
}

async fn screen(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    reply(s, id, Door::Screen).await
}

async fn agent(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    reply(s, id, Door::Agent).await
}

async fn reply(s: Shared, id: String, door: Door) -> Response {
    let read = tokio::task::spawn_blocking(move || touches(&s, &id, door)).await;
    let (code, body) = match read {
        Ok(Ok(t)) => (StatusCode::OK, json!(t)),
        Ok(Err(e)) => {
            let code = match e.downcast_ref::<Error>() {
                Some(Error::NotFound(_)) => StatusCode::NOT_FOUND,
                _ => StatusCode::BAD_REQUEST,
            };
            (code, json!({"error": format!("{e:#}")}))
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": "The map could not be read"}),
        ),
    };
    (code, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

/// Who else the decision `id` touches, as `door` may say it.
pub fn touches(s: &Shared, id: &str, door: Door) -> Result<Touches> {
    let db = s.db();
    if !situations::present(db)? {
        return Err(Error::NotFound(id.to_owned()).into());
    }
    let world = wire::world(db).map_err(|e| anyhow!(e))?;
    let situation = Advisor::new(db, &world, Vec::new())?.situation(id)?;
    // The behaviours of the saved run. With no run, nothing is played.
    let plan = match &situation.job {
        Some(job) => Some(Runner::new(db, &world)?.plan(job)?),
        None => None,
    };
    let behaviours: Vec<&BehaviourDef> = plan
        .iter()
        .flat_map(|p| p.behaviours())
        .filter_map(|k| world.schema.behaviours.get(&k.behaviour))
        .collect();
    let packs = wire::packs(s.root()).map_err(|e| anyhow!(e))?;
    let schema = wire::schema(&packs).map_err(|e| anyhow!(e))?;
    let i = Intake::open(db, schema, s.now())?;
    let records = i.records()?;
    let model = crate::map::read(s, &i, &records)?;
    let subject = situation.subject.as_str();
    let Some(answer) = ask::confirmed_links(s, &i, &model, subject, LIMIT, door)? else {
        return Ok(Touches {
            kept: true,
            matched: 0,
            withheld: 0,
            links: vec![],
        });
    };
    let links = answer.links.into_iter().map(|t| Touch {
        played: t
            .relation_type
            .as_ref()
            .is_some_and(|kind| read_by(&world.schema, kind, &behaviours)),
        from: t.from,
        to: t.to,
        label: t.label,
    });
    Ok(Touches {
        kept: false,
        matched: answer.matched,
        withheld: answer.withheld,
        links: links.collect(),
    })
}

/// Whether one of these behaviours reads a relation of this type. A relation reaches the
/// entity at its `from` end, so the behaviour is of that kind, and it reacts to an event
/// the relation carries or reads an attribute the relation lets it read. A link you drew
/// on the map has a type that carries and lets read nothing.
fn read_by(schema: &Schema, kind: &RelationTypeId, behaviours: &[&BehaviourDef]) -> bool {
    let Some(t) = schema.relation_types.get(kind) else {
        return false;
    };
    behaviours.iter().any(|b| {
        b.kind == t.from
            && (b.on.iter().any(|e| t.carries.contains(e))
                || t.reads
                    .iter()
                    .any(|name| b.reads.contains(&format!("{}.{name}", t.to.as_str()))))
    })
}
