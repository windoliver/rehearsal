//! What a decision is missing (issue #299), on Compare, and your word on an entry.
//!
//! - `GET /view/compare/{id}` carries the list under `missing`: the line about doubled
//!   weights and the lead, then the entries, each with the name of the entity it is about
//!   and, once something was handed in for it, under `handed` (#300).
//! - `POST /decision/{id}/missing/{entry}`: `{"state": "declined"}` says not to look for
//!   it, `{"state": "open"}` reopens it. The answer is the entry's id and state only.
//! - [`door`]: the same list as the terminal and your agent get it (#300).
//!
//! Compare is the screen, which shows everything kept on this machine (#263). The
//! terminal and the agent count an entry about an entity kept here, and give the screen's
//! address. The list holds no text of a record.

use super::*;
use crate::intake_routes::access::Kept;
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
    let Some(entries) = listed(s, w, sit, job, plan, shown)? else {
        return Ok(None);
    };
    let entries: Vec<Value> = entries.into_iter().map(|(_, v)| v).collect();
    Ok(Some(
        json!({"line": gate::ranking_line(shown), "entries": entries}),
    ))
}

/// The entries of a run set's list, built the first time it is read done. None while the
/// run set is not done.
pub(super) fn entries(
    s: &Shared,
    w: &World,
    sit: &Situation,
    job: &str,
    plan: &Plan,
    shown: &Shown,
) -> Result<Option<Vec<missing::Entry>>> {
    let read = sources(s, plan.frame.as_of)?;
    Ok(missing::list(
        s.db(),
        w,
        &sit.id,
        job,
        plan,
        shown,
        &read,
        s.now(),
    )?)
}

/// The entries of a run set's list, each with the entity it is about, its name, and what
/// was handed in for it. None while the run set is not done.
fn listed(
    s: &Shared,
    w: &World,
    sit: &Situation,
    job: &str,
    plan: &Plan,
    shown: &Shown,
) -> Result<Option<Vec<(EntityId, Value)>>> {
    let Some(entries) = entries(s, w, sit, job, plan, shown)? else {
        return Ok(None);
    };
    let handed = super::handed::status(s.db(), &sit.id)?;
    let mut names = BTreeMap::new();
    let mut out = Vec::new();
    for e in entries {
        if !names.contains_key(&e.entity) {
            let name = situations::display_name(s.db(), w, &e.entity)?;
            names.insert(e.entity.clone(), name);
        }
        let mut v = json!(e);
        v["entityName"] = json!(names[&e.entity]);
        if let Some(h) = handed.get(&e.id) {
            v["handed"] = h.clone();
        }
        out.push((e.entity, v));
    }
    Ok(Some(out))
}

/// One decision as the terminal and your agent read it (#300): the entries Compare lists,
/// less those about an entity kept on this machine, which are counted under `withheld`
/// with the screen's `address`. `waiting` says why there is no list yet.
pub(super) fn door<V: Wire>(
    s: &Shared,
    w: &World,
    a: &Advisor<'_>,
    id: &str,
    kept: &Kept,
) -> Result<Value> {
    let now = s.now();
    let card = a.card(id, now)?;
    let sit = &card.situation;
    let mut out = json!({"id": sit.id, "text": sit.text, "subject": sit.subject,
        "subjectName": situations::display_name(s.db(), w, &sit.subject)?,
        "open": sit.state.pending() && now <= sit.deadline,
        "job": sit.job, "line": null, "entries": [], "withheld": 0,
        "address": format!("http://127.0.0.1:{}/s/{}", s.info().port, sit.id)});
    let Some(job) = &sit.job else {
        out["waiting"] = json!("Its choices are not compared.");
        return Ok(out);
    };
    let runner = Runner::new(s.db(), w)?;
    let plan = runner.plan(job)?;
    let shown = runner.shown(job, now)?;
    // As on Compare: a comparison held back shows no list, nor does one waiting for your
    // own guess (#257).
    // It keeps the identifier: a second speaker's name may be kept on this machine.
    let closed = runs::closed::<V>(s, &plan, job)?.map(|(who, why)| format!("{who} · {why}"));
    if let Some(why) = closed.or(card.withheld) {
        out["waiting"] = json!(why);
        return Ok(out);
    }
    if crate::guesses::waits(s, sit)? && crate::guesses::asked(w, &shown).is_some() {
        out["waiting"] = json!("Your own guess comes first, on Compare.");
        return Ok(out);
    }
    let Some(entries) = listed(s, w, sit, job, &plan, &shown)? else {
        out["waiting"] = json!("The comparison is still running.");
        return Ok(out);
    };
    out["line"] = json!(gate::ranking_line(&shown));
    let (here, there): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|(entity, _)| kept.here([entity.as_str()], &[]));
    out["withheld"] = json!(here.len());
    out["entries"] = json!(there.into_iter().map(|(_, v)| v).collect::<Vec<_>>());
    Ok(out)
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
