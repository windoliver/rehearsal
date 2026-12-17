//! What a decision is missing (issue #299), on Compare, and your word on an entry.
//!
//! - `GET /view/compare/{id}` carries the list under `missing`: the line about doubled
//!   weights and the lead, then the entries, each with the name of the entity it is about.
//! - `POST /decision/{id}/missing/{entry}`: `{"state": "declined"}` says not to look for
//!   it, `{"state": "open"}` reopens it. The answer is the entry's id and state only.
//!
//! Compare is the screen, which shows everything kept on this machine (#263). The list
//! holds no text of a record.

use super::*;
use advisor::runs::{Plan, Shown};
use advisor::situations::missing::{self, SourceRead, State as Mark};
use advisor::situations::{Situation, gate};
use std::collections::BTreeMap;

/// The sources in scope with a watermark, and whether each lags the comparison: nothing
/// new has reached it in its expected period before `as_of`, as Sources marks a stale one.
fn sources(s: &Shared, as_of: Time) -> Result<Vec<SourceRead>> {
    let db = s.db();
    let scopes = privacy::Book::stored(db)?;
    let marks: BTreeMap<String, i64> = db.read_sql(|c| {
        c.prepare("SELECT source, watermark FROM watermarks")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    })?;
    let lag = crate::views::sources::STALE_AFTER.0;
    Ok(scopes
        .into_iter()
        .filter(|scope| scope.enabled)
        .filter_map(|scope| {
            let read = Time(*marks.get(scope.source.as_str())?);
            (read != Time::EARLIEST).then(|| SourceRead {
                source: scope.source.as_str().to_owned(),
                read,
                lags: read.0 < as_of.0 - lag,
            })
        })
        .collect())
}

/// Compare's list for a situation's run set, or None while the run set is not done.
pub(super) fn shown(
    s: &Shared,
    w: &World,
    sit: &Situation,
    job: &str,
    plan: &Plan,
    shown: &Shown,
) -> Result<Option<Value>> {
    let read = sources(s, plan.frame.as_of)?;
    let now = s.now();
    let Some(entries) = missing::list(s.db(), w, &sit.id, job, plan, shown, &read, now)? else {
        return Ok(None);
    };
    let mut names = BTreeMap::new();
    let mut out = Vec::new();
    for e in entries {
        if !names.contains_key(&e.entity) {
            let name = situations::display_name(s.db(), w, &e.entity)?;
            names.insert(e.entity.clone(), name);
        }
        let mut v = json!(e);
        v["entityName"] = json!(names[&e.entity]);
        out.push(v);
    }
    Ok(Some(
        json!({"line": gate::ranking_line(shown), "entries": out}),
    ))
}

#[derive(serde::Deserialize)]
pub(super) struct Word {
    state: String,
}

/// `POST /decision/{id}/missing/{entry}`.
pub(super) async fn mark(
    State(s): State<Shared>,
    Path((id, entry)): Path<(String, String)>,
    Json(word): Json<Word>,
) -> Response {
    read(s, move |s| {
        let state = Mark::parse(&word.state)
            .filter(|m| *m != Mark::Answered)
            .ok_or_else(|| anyhow!("state is declined or open"))?;
        let e = missing::mark(s.db(), &id, &entry, state, s.now())?;
        s.events()
            .publish("situations", json!({"id": id, "missing": e.id}));
        Ok(json!({"id": e.id, "state": e.state}))
    })
    .await
}
