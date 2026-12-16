//! The route `rehearsal note` calls (issue 137): a draft status note of the week, for
//! someone else.
//!
//! - `GET /status-note[?lines=N]`: from the week's records, what landed, what is waiting
//!   and on whom since when, what you decided and what is next, at most N lines (12
//!   unless set), grouped by project, each line citing its record; the rule that orders
//!   them; how many lines were left out; and the text you edit and copy.
//!
//! The screen and `rehearsal note` request `citations=numbered` for a copyable note, a
//! list of its sources and, in the same order, the record key behind each. A decision's
//! source also has its words, which name it in place of its key (issue 265).
//! It reads only, under the situations' lock, since it reads the decisions they write.
//! Nothing here stores or sends anything.

use std::collections::BTreeMap;

use advisor::situations::{Advisor, Error};
use advisor::status_note::{self, LINES, MAX_LINES};
use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use jiff::tz::TimeZone;
use kernel::engine::World;
use kernel::nouns::{EntityId, Event};
use serde_json::Value;

use crate::situations::writing;
use crate::{Route, RouteModule, Shared, wire};

pub fn routes() -> RouteModule {
    RouteModule {
        name: "status note",
        routes: vec![Route::get("/status-note", note)],
    }
}

fn refused(status: StatusCode, why: impl Into<String>) -> Response {
    (status, Json(serde_json::json!({ "error": why.into() }))).into_response()
}

/// The `lines` asked for, or the default.
fn lines(query: Option<&str>) -> Result<usize, Response> {
    let asked = query
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("lines="));
    let Some(asked) = asked else {
        return Ok(LINES);
    };
    match asked.parse::<usize>() {
        Ok(n) if (1..=MAX_LINES).contains(&n) => Ok(n),
        _ => Err(refused(
            StatusCode::BAD_REQUEST,
            format!("lines takes a whole number from 1 to {MAX_LINES}"),
        )),
    }
}

/// The record identifiers confirmed on each card.
pub(crate) type Bindings = Vec<(String, Vec<intake::world_import::ConfirmedIdentifier>)>;

// Read the latest confirmed bindings only. Opening a full intake session
// here would also process changed files, which a note must never do.
pub(crate) fn bindings(db: &store::Db) -> anyhow::Result<Bindings> {
    let rows: Vec<(String, String)> = db.read_sql(|c| {
        if !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='intake_versions')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(Vec::new());
        }
        c.prepare(
            "SELECT coalesce(m.into_entity,e.id), json_extract(v.body,'$.identifiers')
             FROM entities e JOIN intake_versions v ON v.seq=(
               SELECT max(seq) FROM intake_versions WHERE object='entity:'||e.id)
             LEFT JOIN ingest_merges m ON m.from_entity=e.id AND m.unmerged_at IS NULL
             WHERE e.erased=0 AND json_array_length(v.body,'$.identifiers')>0",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
    })?;
    rows.into_iter()
        .map(|(id, raw)| Ok((id, serde_json::from_str(&raw)?)))
        .collect()
}

/// Who a record's identifiers name, by the entities' keys and the confirmed bindings.
pub(crate) fn named<'a>(
    world: &'a World,
    confirmed: &'a Bindings,
) -> impl Fn(&Event) -> Vec<EntityId> + 'a {
    let mut index = intake::identifiers::Index::new(&world.schema);
    for entity in world.entities.values() {
        index.add_entity(entity.id.as_str(), entity);
    }
    for (id, keys) in confirmed {
        index.add(id, keys);
    }
    move |e| index.named(e).into_iter().map(EntityId::new).collect()
}

/// A source as the note lists it: a decision also by its words.
fn cited(advisor: &Advisor, e: &Event) -> Value {
    let mut source = crate::decision::citation::observed(e);
    if let Some(id) = source["situation"].as_str()
        && let Ok(s) = advisor.situation(id)
    {
        source["words"] = serde_json::json!(s.text);
    }
    source
}

/// `GET /status-note`.
async fn note(State(shared): State<Shared>, RawQuery(query): RawQuery) -> Response {
    let numbered = query
        .as_deref()
        .unwrap_or_default()
        .split('&')
        .any(|p| p == "citations=numbered");
    let lines = match lines(query.as_deref()) {
        Ok(n) => n,
        Err(r) => return r,
    };
    let work = move || -> Result<Response, Response> {
        let internal = |why: String| refused(StatusCode::INTERNAL_SERVER_ERROR, why);
        let db = shared.db();
        let world = wire::world(db).map_err(internal)?;
        let lock = writing(db.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let now = shared.now();
        let confirmed = bindings(db).map_err(|e| internal(e.to_string()))?;
        let advisor = Advisor::new(db, &world, Vec::new()).map_err(|e| internal(e.to_string()))?;
        let mut numbers = BTreeMap::new();
        let (mut sources, mut keys) = (Vec::new(), Vec::new());
        let note = status_note::draft_with_citations(
            db,
            &world,
            &TimeZone::system(),
            lines,
            now,
            named(&world, &confirmed),
            |id, record| {
                if !numbered {
                    return id.to_string();
                }
                let n = numbers.entry(id.clone()).or_insert_with(|| {
                    sources.push(record.map(|e| cited(&advisor, e)));
                    keys.push(id.to_string());
                    sources.len()
                });
                format!("Source {n}")
            },
        )
        .map_err(|e: Error| internal(e.to_string()))?;
        let mut body = serde_json::json!(note);
        if numbered {
            body["sources"] = serde_json::json!(sources);
            body["keys"] = serde_json::json!(keys);
        }
        Ok(Json(body).into_response())
    };
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(r) | Err(r)) => r,
        Err(e) => refused(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}
