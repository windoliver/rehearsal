//! What a decision is missing, read by the terminal and your agent, and what was handed in
//! for an entry of it (issue #300).
//!
//! - `GET /missing`: every open decision's list, as [`super::missing::door`] gives it.
//!   `GET /missing/{situation}`: one decision's. Both answer `{"decisions": [...]}`, and
//!   `rehearsal missing` and the agent's `list_missing` give them unchanged. They only
//!   read: nothing is taken, dismissed, confirmed or sent.
//! - `GET /missing/entry/{entry}`: the open decisions whose latest list holds the entry as
//!   one to look for. An entry no open decision lists that way is refused, so your agent
//!   asks this before it hands anything in, and nothing is stored.
//! - `POST /missing/entry/{entry}`: `{"way": "records" | "file" | "drafts", "records":
//!   [ids], "item": id}`, what one hand-in stored for the entry: the records it stored or
//!   the drafts cite, or the inbox item a file became. It is kept for each of those
//!   decisions. Naming an entry confirms nothing and changes no card.
//!
//! An entry with a hand-in then shows how many records came and from which sources, and
//! waits for your review. That ends when the card the entry is about changes as Today
//! counts a model update (you confirmed or corrected an estimate, an observation or a
//! connection), or when nothing the hand-in brought still
//! waits for you: no draft citing its records, no inbox item it filed, and no update on
//! Today one of its records raised (owner decision). Once no hand-in of a decision waits,
//! its choices are played again by themselves, on the same seed, against the cards as
//! they are; the entry then says in words whether the lead moved.
//!
//! The table holds ids, times, the source names of records and the words about the lead,
//! never the text of a record. Erasing a record removes the rows that cite it.

use super::*;
use crate::intake_routes::access::Kept;
use crate::situations::{play, with_advisor};
use advisor::situations::State as Standing;
use advisor::situations::missing::{Entry, State as Mark};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

/// The routes, registered on their own (§15).
pub fn routes<V: Wire + 'static>() -> RouteModule {
    RouteModule {
        name: "missing",
        routes: vec![
            Route::get("/missing", every::<V>),
            Route::get("/missing/{id}", one::<V>),
            Route::get("/missing/entry/{entry}", decisions),
            Route::post("/missing/entry/{entry}", hand_in),
        ],
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS decision_handed (
    seq INTEGER PRIMARY KEY,
    situation TEXT NOT NULL,
    entry TEXT NOT NULL,
    entity TEXT NOT NULL,
    way TEXT NOT NULL CHECK (way IN ('records', 'file', 'drafts')),
    records TEXT NOT NULL CHECK (json_valid(records)),
    item TEXT,
    card INTEGER NOT NULL,
    at INTEGER NOT NULL,
    reviewed_at INTEGER,
    job_before TEXT,
    job_after TEXT,
    moved INTEGER,
    words TEXT
) STRICT;
";

fn there(db: &Db) -> Result<bool> {
    Ok(db.read_sql(|c| c.table_exists(None, "decision_handed"))?)
}

/// Made by the first hand-in, so a read never writes.
fn made(db: &Db) -> Result<()> {
    if !there(db)? {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

/// One hand-in kept for one decision.
struct Handed {
    seq: i64,
    situation: String,
    entry: String,
    entity: String,
    way: String,
    records: Vec<String>,
    item: Option<String>,
    /// The card's newest version when it came: a change to the model since is your review.
    card: i64,
    reviewed: bool,
    job_after: Option<String>,
    moved: Option<bool>,
    words: Option<String>,
}

const COLUMNS: &str =
    "seq, situation, entry, entity, way, records, item, card, reviewed_at, job_after, moved, words";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Handed> {
    let records: String = r.get(5)?;
    Ok(Handed {
        seq: r.get(0)?,
        situation: r.get(1)?,
        entry: r.get(2)?,
        entity: r.get(3)?,
        way: r.get(4)?,
        records: serde_json::from_str(&records).unwrap_or_default(),
        item: r.get(6)?,
        card: r.get(7)?,
        reviewed: r.get::<_, Option<i64>>(8)?.is_some(),
        job_after: r.get(9)?,
        moved: r.get(10)?,
        words: r.get(11)?,
    })
}

/// The hand-ins of one decision, oldest first.
fn of(db: &Db, situation: &str) -> Result<Vec<Handed>> {
    if !there(db)? {
        return Ok(vec![]);
    }
    Ok(db.read_sql(|c| {
        c.prepare(&format!(
            "SELECT {COLUMNS} FROM decision_handed WHERE situation = ?1 ORDER BY seq"
        ))?
        .query_map([situation], row)?
        .collect()
    })?)
}

/// The hand-ins that wait for your review or for their comparison.
fn unsettled(db: &Db) -> Result<Vec<Handed>> {
    if !there(db)? {
        return Ok(vec![]);
    }
    Ok(db.read_sql(|c| {
        c.prepare(&format!(
            "SELECT {COLUMNS} FROM decision_handed WHERE words IS NULL ORDER BY seq"
        ))?
        .query_map([], row)?
        .collect()
    })?)
}

// ---------------------------------------------------------------------------
// What an entry shows

/// What was handed in for each entry of `situation` that has a hand-in: how many records
/// and files, from which sources, and where its review stands. `waiting` for your review,
/// `comparing` again on the same seed, or `compared` with the result in `words`.
pub(super) fn status(db: &Db, situation: &str) -> Result<BTreeMap<String, Value>> {
    let mut by: BTreeMap<String, Vec<Handed>> = BTreeMap::new();
    for h in of(db, situation)? {
        by.entry(h.entry.clone()).or_default().push(h);
    }
    let mut out = BTreeMap::new();
    for (entry, all) in by {
        let ids: BTreeSet<&str> = all
            .iter()
            .flat_map(|h| h.records.iter().map(String::as_str))
            .collect();
        let ids = json!(ids).to_string();
        let (records, mut sources): (i64, BTreeSet<String>) = db.read_sql(|c| {
            let n = c.query_row(
                "SELECT count(*) FROM observed WHERE erased = 0
                 AND id IN (SELECT value FROM json_each(?1))",
                [&ids],
                |r| r.get(0),
            )?;
            let lines = c.table_exists(None, "ingest_lines")?;
            let sources = if lines {
                c.prepare(
                    "SELECT DISTINCT source FROM ingest_lines
                     WHERE record IN (SELECT value FROM json_each(?1))",
                )?
                .query_map([&ids], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
            } else {
                BTreeSet::new()
            };
            Ok((n, sources))
        })?;
        let files: Vec<&Handed> = all.iter().filter(|h| h.way == "file").collect();
        if !files.is_empty() {
            let inbox = ingest::inbox::Inbox::open(db)?;
            for h in &files {
                if let Some(source) = h.item.as_ref().and_then(|i| inbox.item(i).ok()?.source) {
                    sources.insert(source);
                }
            }
        }
        let last = all.last().expect("one at least");
        let mut v = json!({"records": records, "files": files.len(), "sources": sources});
        if !last.reviewed {
            v["state"] = json!("waiting");
        } else if let Some(words) = &last.words {
            v["state"] = json!("compared");
            v["moved"] = json!(last.moved);
            v["words"] = json!(words);
        } else {
            v["state"] = json!("comparing");
        }
        out.insert(entry, v);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Your review, and the comparison played again

/// The newest version of `entity`'s card, or 0 before the first.
fn card_version(db: &Db, entity: &str) -> Result<i64> {
    Ok(db.read_sql(|c| {
        if !c.table_exists(None, "intake_versions")? {
            return Ok(0);
        }
        c.query_row(
            "SELECT coalesce(max(seq), 0) FROM intake_versions WHERE object = 'entity:' || ?1",
            [entity],
            |r| r.get(0),
        )
    })?)
}

/// Whether `entity`'s card changed since its version `since` as Today counts a change to
/// the model: an estimate, an observation, a connection or a stated input (#300). The app
/// saves a card again by itself too, with nothing of these changed.
fn card_changed(db: &Db, entity: &str, since: i64) -> Result<bool> {
    let bodies: Option<(String, String)> = db.read_sql(|c| {
        if !c.table_exists(None, "intake_versions")? {
            return Ok(None);
        }
        c.query_row(
            "SELECT was.body, now.body FROM intake_versions was, intake_versions now
             WHERE was.seq = ?2 AND now.seq = (SELECT max(seq) FROM intake_versions
               WHERE object = 'entity:' || ?1) AND now.seq > was.seq",
            params![entity, since],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    })?;
    let Some((was, now)) = bodies else {
        return Ok(false);
    };
    let (Ok(was), Ok(now)) = (
        serde_json::from_str::<intake::Profile>(&was),
        serde_json::from_str::<intake::Profile>(&now),
    ) else {
        return Ok(false);
    };
    Ok(attention::difference(&was, &now).is_some())
}

/// What still waits for you from the hand-ins: the drafts, inbox items and Today updates
/// they brought, read once for every hand-in a check looks at.
struct Waiting {
    /// Records a draft that waits for you cites.
    drafted: BTreeSet<String>,
    updates: Vec<attention::Notice>,
}

impl Waiting {
    fn read(s: &Shared, w: &World) -> Result<Waiting> {
        let db = s.db();
        let now = s.now();
        let i = intake::Intake::stored(db, w.schema.clone(), now)?;
        let records = i.records()?;
        let offered = i.offered(&records)?;
        let mut drafted: BTreeSet<String> =
            offered.things.into_iter().flat_map(|t| t.records).collect();
        drafted.extend(offered.statuses.into_iter().map(|s| s.record));
        let pending = situations::Advisor::new(db, w, Vec::new())?.pending()?;
        Ok(Waiting {
            drafted,
            updates: attention::every(db, now, None, &pending)?,
        })
    }

    /// Whether `h` was reviewed: its card changed since, or nothing it brought waits.
    fn reviewed(&self, db: &Db, h: &Handed) -> Result<bool> {
        if card_changed(db, &h.entity, h.card)? {
            return Ok(true);
        }
        if let Some(item) = &h.item
            && ingest::inbox::Inbox::open(db)?.item(item)?.state.open()
        {
            return Ok(false);
        }
        if h.records.iter().any(|r| self.drafted.contains(r)) {
            return Ok(false);
        }
        let ids = json!(h.records).to_string();
        let seqs: Vec<i64> = db.read_sql(|c| {
            c.prepare("SELECT seq FROM observed WHERE id IN (SELECT value FROM json_each(?1))")?
                .query_map([&ids], |r| r.get(0))?
                .collect()
        })?;
        Ok(!self.updates.iter().any(|n| n.raised_by(&seqs)))
    }
}

/// The lead before and after, in words, by the names Compare gives the choices.
fn lead_words(before: Option<&str>, after: Option<&str>, name: impl Fn(&str) -> String) -> String {
    let q = |id: &str| format!("\u{201c}{}\u{201d}", name(id));
    match (before, after) {
        (Some(b), Some(a)) if a == b => format!("The lead is unchanged: {} still leads.", q(a)),
        (Some(b), Some(a)) => format!("The lead moved from {} to {}.", q(b), q(a)),
        (None, Some(a)) => format!("{} leads now; nothing led before.", q(a)),
        (Some(b), None) => format!("Nothing leads now; {} led before.", q(b)),
        (None, None) => "Nothing leads, as before.".into(),
    }
}

/// One check at a time per data folder, so a comparison is never started twice.
static CHECKING: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());

fn checking(root: &std::path::Path) -> Arc<Mutex<()>> {
    CHECKING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entry(root.to_path_buf())
        .or_default()
        .clone()
}

/// Move every hand-in along: mark those you reviewed, play again each open decision none
/// of whose hand-ins still waits, and put the lead in words once that comparison is done.
/// Returns whether any hand-in still waits for you or for its comparison.
pub(super) fn check(s: &Shared) -> Result<bool> {
    let db = s.db();
    let lock = checking(s.root());
    let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
    let open = unsettled(db)?;
    if open.is_empty() {
        return Ok(false);
    }
    let now = s.now();
    let w = world(s)?;
    if open.iter().any(|h| !h.reviewed) {
        let waiting = Waiting::read(s, &w)?;
        for h in open.iter().filter(|h| !h.reviewed) {
            if waiting.reviewed(db, h)? {
                db.write_sql(|tx| {
                    tx.execute(
                        "UPDATE decision_handed SET reviewed_at = ?2 WHERE seq = ?1",
                        params![h.seq, now.0],
                    )
                })?;
            }
        }
    }
    let open = unsettled(db)?;
    let mut by: BTreeMap<&str, Vec<&Handed>> = BTreeMap::new();
    for h in &open {
        by.entry(h.situation.as_str()).or_default().push(h);
    }
    let runner = Runner::new(db, &w)?;
    for (situation, all) in by {
        if all.iter().any(|h| !h.reviewed) {
            continue;
        }
        // Played again: once its run set is done, the lead in words.
        if let Some(job) = all.iter().find_map(|h| h.job_after.clone()) {
            let after = runner.shown(&job, now)?;
            if after.state != "done" || after.partial {
                continue;
            }
            let before: Option<String> = db.read_sql(|c| {
                c.query_row(
                    "SELECT job_before FROM decision_handed WHERE job_after = ?1 LIMIT 1",
                    [&job],
                    |r| r.get(0),
                )
            })?;
            let before = match before {
                Some(job) => runner.shown(&job, now)?.leader,
                None => None,
            };
            let a = situations::Advisor::new(db, &w, Vec::new())?;
            let sit = a.situation(situation)?;
            let name = |id: &str| {
                sit.choices
                    .iter()
                    .find(|c| c.choice.as_str() == id)
                    .map(|c| c.said.clone().unwrap_or_else(|| c.about.clone()))
                    .unwrap_or_else(|| id.to_owned())
            };
            let after = after.leader;
            let words = lead_words(
                before.as_ref().map(|c| c.as_str()),
                after.as_ref().map(|c| c.as_str()),
                name,
            );
            let moved = before != after;
            db.write_sql(|tx| {
                tx.execute(
                    "UPDATE decision_handed SET moved = ?2, words = ?3
                     WHERE job_after = ?1 AND words IS NULL",
                    params![job, moved, words],
                )
            })?;
            s.events().publish(
                "situations",
                json!({"id": situation, "missing": "compared"}),
            );
            continue;
        }
        // Reviewed: play the choices again, on the same seed.
        let again = with_advisor(s, |a| {
            let sit = a.situation(situation)?;
            let Some(before) = sit.job.clone() else {
                return Ok(Err("its choices are not compared".to_owned()));
            };
            if !matches!(sit.state, Standing::Raised | Standing::Shown) || now > sit.deadline {
                return Ok(Err("the decision is no longer open".to_owned()));
            }
            Ok(a.again(situation, now)
                .map(|s| (before, s.job))
                .map_err(|e| e.to_string()))
        })
        .map_err(|_| anyhow!("the situations could not be read"))?;
        let seqs = json!(all.iter().map(|h| h.seq).collect::<Vec<_>>()).to_string();
        match again {
            Ok((before, Some(after))) => {
                db.write_sql(|tx| {
                    tx.execute(
                        "UPDATE decision_handed SET job_before = ?2, job_after = ?3
                         WHERE seq IN (SELECT value FROM json_each(?1))",
                        params![seqs, before, after],
                    )
                })?;
                drop(play(s, vec![after]));
            }
            Ok((_, None)) | Err(_) => {
                let why = again
                    .err()
                    .unwrap_or_else(|| "its choices could not be played again".to_owned());
                let words = format!("It was not compared again: {why}.");
                db.write_sql(|tx| {
                    tx.execute(
                        "UPDATE decision_handed SET words = ?2
                         WHERE seq IN (SELECT value FROM json_each(?1))",
                        params![seqs, words],
                    )
                })?;
            }
        }
    }
    Ok(!unsettled(db)?.is_empty())
}

/// The data folders whose hand-ins a task follows.
static LISTENING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Follow this folder's hand-ins until none waits: on each change to cards, drafts,
/// Today's updates, the inbox or a run set, [`check`] again. Your review starts the
/// comparison by itself, whoever reads the list next.
pub(super) fn follow(s: &Shared) {
    let root = s.root().to_path_buf();
    if !LISTENING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(root.clone())
    {
        return;
    }
    let s = s.clone();
    let mut heard = s.events().subscribe();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = s.stopping() => break,
                got = heard.recv() => match got {
                    Ok(e) if !matches!(e.kind.as_str(), "intake" | "inbox" | "situations") => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    _ => {}
                },
            }
            let worker = s.clone();
            let more = tokio::task::spawn_blocking(move || check(&worker)).await;
            if matches!(more, Ok(Ok(true))) {
                continue;
            }
            // Nothing waits. A hand-in kept after this check starts its own task.
            let mut all = LISTENING.lock().unwrap_or_else(|p| p.into_inner());
            if unsettled(s.db()).is_ok_and(|r| r.is_empty()) {
                all.remove(&root);
                return;
            }
        }
        LISTENING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&root);
    });
}

/// Check, and follow on if anything waits. A check that fails waits for the next change.
pub(super) fn moved_on(s: &Shared) {
    if check(s).unwrap_or(true) {
        follow(s);
    }
}

// ---------------------------------------------------------------------------
// The routes

/// The open decisions: pending, and not past their deadline.
fn open(a: &Advisor<'_>, now: Time) -> Result<Vec<situations::Situation>> {
    Ok(a.pending()?
        .into_iter()
        .filter(|s| s.state != situations::State::Dismissed && now <= s.deadline)
        .collect())
}

fn kept(s: &Shared, w: &World) -> Result<Kept> {
    Kept::stored(s, w.schema.clone())
}

/// `GET /missing`.
async fn every<V: Wire + 'static>(State(s): State<Shared>) -> Response {
    read(s, |s| {
        moved_on(s);
        let w = world(s)?;
        let a = advisor(s, &w)?;
        let kept = kept(s, &w)?;
        let decisions = open(&a, s.now())?
            .iter()
            .map(|sit| super::missing::door::<V>(s, &w, &a, &sit.id, &kept))
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({ "decisions": decisions }))
    })
    .await
}

/// `GET /missing/{id}`.
async fn one<V: Wire + 'static>(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    read(s, move |s| {
        moved_on(s);
        let w = world(s)?;
        let a = advisor(s, &w)?;
        let kept = kept(s, &w)?;
        let decision = super::missing::door::<V>(s, &w, &a, &id, &kept)?;
        Ok(json!({ "decisions": [decision] }))
    })
    .await
}

/// The open decisions whose latest list holds `entry` as one to look for, with the entity
/// it is about. Refused when there is none, saying why.
fn listing(s: &Shared, entry: &str) -> Result<Vec<(String, Entry)>> {
    let w = world(s)?;
    let a = advisor(s, &w)?;
    let runner = Runner::new(s.db(), &w)?;
    let now = s.now();
    let mut found = Vec::new();
    let mut not = None;
    for sit in open(&a, now)? {
        let Some(job) = &sit.job else { continue };
        let plan = runner.plan(job)?;
        let shown = runner.shown(job, now)?;
        let Some(list) = super::missing::entries(s, &w, &sit, job, &plan, &shown)? else {
            continue;
        };
        if let Some(e) = list.into_iter().find(|e| e.id == entry) {
            if e.to_fetch() {
                found.push((sit.id.clone(), e));
            } else {
                not = Some(e);
            }
        }
    }
    if found.is_empty() {
        let why = match not {
            Some(e) if e.state == Mark::Declined => {
                format!("{entry} was skipped: look for it again on Compare first")
            }
            Some(e) if e.state == Mark::Answered => format!("{entry} is answered"),
            Some(_) => format!("{entry} cannot change the lead: there is nothing to look for"),
            None => format!("No open decision lists {entry}. Read list_missing for the entries"),
        };
        return Err(anyhow!(why));
    }
    Ok(found)
}

/// `GET /missing/entry/{entry}`.
async fn decisions(State(s): State<Shared>, Path(entry): Path<String>) -> Response {
    read(s, move |s| {
        let found = listing(s, &entry)?;
        let ids: Vec<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
        Ok(json!({ "entry": entry, "decisions": ids }))
    })
    .await
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HandIn {
    way: String,
    #[serde(default)]
    records: Vec<String>,
    #[serde(default)]
    item: Option<String>,
}

/// `POST /missing/entry/{entry}`.
async fn hand_in(
    State(s): State<Shared>,
    Path(entry): Path<String>,
    Json(h): Json<HandIn>,
) -> Response {
    read(s, move |s| {
        ensure!(
            ["records", "file", "drafts"].contains(&h.way.as_str()),
            "way is records, file or drafts"
        );
        ensure!(
            (h.way == "file") == h.item.is_some(),
            "a file names its inbox item, and only a file does"
        );
        let found = listing(s, &entry)?;
        let ids: Vec<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
        if h.records.is_empty() && h.item.is_none() {
            // Nothing was stored, so there is nothing to review.
            return Ok(json!({ "entry": entry, "decisions": [] }));
        }
        let db = s.db();
        made(db)?;
        let now = s.now();
        let records = json!(h.records).to_string();
        for (situation, e) in &found {
            let card = card_version(db, e.entity.as_str())?;
            db.write_sql(|tx| {
                tx.execute(
                    "INSERT INTO decision_handed
                     (situation, entry, entity, way, records, item, card, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        situation,
                        entry,
                        e.entity.as_str(),
                        h.way,
                        records,
                        h.item,
                        card,
                        now.0
                    ],
                )
            })?;
        }
        s.events()
            .publish("situations", json!({"missing": entry, "handed": ids.len()}));
        moved_on(s);
        Ok(json!({ "entry": entry, "decisions": ids }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::lead_words;

    #[test]
    fn the_lead_in_words_says_whether_it_moved() {
        let name = |id: &str| id.to_uppercase();
        assert_eq!(
            lead_words(Some("a"), Some("a"), name),
            "The lead is unchanged: \u{201c}A\u{201d} still leads."
        );
        assert_eq!(
            lead_words(Some("a"), Some("b"), name),
            "The lead moved from \u{201c}A\u{201d} to \u{201c}B\u{201d}."
        );
        assert_eq!(
            lead_words(None, Some("b"), name),
            "\u{201c}B\u{201d} leads now; nothing led before."
        );
        assert_eq!(
            lead_words(Some("a"), None, name),
            "Nothing leads now; \u{201c}A\u{201d} led before."
        );
        assert_eq!(lead_words(None, None, name), "Nothing leads, as before.");
    }
}
