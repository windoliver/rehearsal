//! Memory wired into the loop (issue #56): the one owner of the three crossings between
//! committed records, the ledger and the memory library of package 3.1.
//!
//! - **The write path** (design §07 "Write path"; package 3.1, Build 12). The scheduled
//!   job `remember` hands each committed episode to memory once. It reads only records
//!   stored in the observed log, so a record that scope blocked, or one from a source
//!   that was refused, never reaches it. New records are grouped by the episode ingest
//!   threaded them into (a thread about no one you model waits until you model someone in
//!   it), and the grouping is written down before anything is stored, so
//!   a restart or a retry finds the same memory episode and stores nothing twice. Each
//!   memory episode is stored verbatim; then a model with no tools extracts candidate
//!   beliefs from it through the gateway ([`Memory::write`]). A failed call leaves the
//!   episode stored, and it is tried again on the next run; one that succeeded is never
//!   sent again. The app has no gateway yet (its settings are not read from disk), so its
//!   episodes are stored and wait for one ([`NoModel`]). Ingest never calls a model on
//!   the hot path: extraction happens later, here.
//! - **Citation** (design §07, "each belief the forecast used"). A model that opens a
//!   forecast reports the beliefs it used ([`Cite`], returned by
//!   [`Model::open`](crate::wire::Model::open)), and [`cite`] is the one door they go
//!   through. It records only a belief known before the stimulus, about the forecast's
//!   subject, holding then, and expecting one of the question's answers: later evidence
//!   never enters an earlier forecast. The app's model, the kernel's engine, reads no
//!   memory belief, so it cites none.
//! - **Settlement** (package 3.1, Builds 4 and 6). When a sync settles a new resolution
//!   or correction, and every 30 minutes as the job `settle-beliefs`, [`settle`] walks
//!   the ledger: a resolution of a cited forecast steps each belief it cites once per
//!   record, and a correction compensates the step of the row it replaces, once
//!   ([`Memory::settle`]). Settling again changes nothing.
//!
//! This module keeps two tables of its own, `remember_records` and `remember_episodes`,
//! with ids, times and states only: never a record's text, never a handle.

use std::collections::{BTreeMap, BTreeSet};

use gateway::Gateway;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::engine::view_of;
use kernel::ledger::digest;
use kernel::nouns::{BeliefId, EntityId, Event, EventId, ForecastId, SourceId, Span, Time, Value};
use kernel::questions::Distribution;
use memory::{Citation, Episode, Line, Memory, MemoryError};
use schedule::{JobContext, JobModule, JobSpec, Stage, cadence};
use scoring::observe::{Handles, is_from_self, recipients, sent_by, sources_of};
use sources::files::words_of;
use store::Db;
use store::rusqlite::params;

use crate::wire;

/// How much an episode from a sync matters, from 0 to 1, until importance is scored: the
/// middle of the scale.
pub const IMPORTANCE: f64 = 0.5;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS remember_records (
    record TEXT PRIMARY KEY,
    episode TEXT,
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS remember_records_episode ON remember_records (episode);

CREATE TABLE IF NOT EXISTS remember_episodes (
    id TEXT PRIMARY KEY,
    state TEXT NOT NULL CHECK (state IN ('planned', 'stored', 'extracted', 'erased')),
    tries INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    recorded_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
";

/// Make this module's tables if the data folder lacks them.
fn make(db: &Db) -> Result<(), String> {
    let have: bool = db
        .read_sql(|c| {
            c.query_row(
                "SELECT count(*) = 1 FROM sqlite_schema WHERE name = 'remember_episodes'",
                [],
                |r| r.get(0),
            )
        })
        .map_err(|e| e.0)?;
    if !have {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))
            .map_err(|e| e.0)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// The write path

/// Where the write path gets a model: the gateway of a data folder, once one is set up.
pub trait Door: 'static {
    fn gateway(db: &Db) -> Result<Option<Gateway>, String>;
}

/// The app's door. No gateway is set up yet: its endpoints are not read from
/// `settings.toml`. Episodes are stored, and their extraction waits.
pub struct NoModel;

impl Door for NoModel {
    fn gateway(_: &Db) -> Result<Option<Gateway>, String> {
        Ok(None)
    }
}

/// What one run of the write path did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Remembered {
    /// Memory episodes stored for the first time.
    pub stored: usize,
    /// Memory episodes whose extraction succeeded.
    pub extracted: usize,
    /// Extractions that failed or were refused; each is tried again on the next run.
    pub failed: usize,
    /// Stored episodes waiting for a model.
    pub waiting: usize,
    /// Candidates memory did not store, each for a reason it gives.
    pub dropped: usize,
    /// Memory episodes no longer held, because a person they are about was erased.
    pub erased: usize,
}

/// The state of a memory episode in the write path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Its records are chosen; it is not yet in memory.
    Planned,
    /// It is in memory; extraction has not succeeded.
    Stored,
    Extracted,
    /// Memory no longer holds it: it is never stored again.
    Erased,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Planned => "planned",
            State::Stored => "stored",
            State::Extracted => "extracted",
            State::Erased => "erased",
        }
    }

    fn parse(text: &str) -> State {
        match text {
            "stored" => State::Stored,
            "extracted" => State::Extracted,
            "erased" => State::Erased,
            _ => State::Planned,
        }
    }
}

/// The conversation a record is in, as belief steps count threads: its thread at its
/// source, or the record alone. A hash, so no handle is kept with it.
pub fn thread_of(e: &Event) -> String {
    match e
        .fields
        .get("thread_id")
        .and_then(Value::as_text)
        .filter(|t| !t.is_empty())
    {
        Some(thread) => format!("thread/{}", &digest(&("thread", thread))[..24]),
        None => format!("record/{}", e.id),
    }
}

/// The words of a record: a message's body, an event's title, then its description. An
/// earlier message a reply quotes is not among its author's words.
fn words(e: &Event) -> Option<String> {
    let text = |name: &str| {
        e.fields
            .get(name)
            .and_then(Value::as_text)
            .map(str::trim_end)
            .filter(|t| !t.is_empty())
    };
    match (text("title"), words_of(e)) {
        (Some(title), Some(body)) if e.kind.as_str() != "message" => {
            Some(format!("{title}\n{body}"))
        }
        (_, Some(body)) => Some(body),
        (Some(title), None) => Some(title.to_owned()),
        (None, None) => None,
    }
}

/// The modelled people a record is from, to or about. Never you.
fn people(e: &Event, handles: &Handles, modelled: &BTreeSet<EntityId>) -> BTreeSet<EntityId> {
    let mut out: BTreeSet<EntityId> = e.entities.iter().cloned().collect();
    out.extend(sent_by(e, handles).cloned());
    let mut named = recipients(e);
    if let Some(text) = e.fields.get("attendees").and_then(Value::as_text)
        && let Ok(list) = serde_json::from_str::<Vec<String>>(text)
    {
        named.extend(list);
    }
    out.extend(named.iter().filter_map(|h| handles.owner(h)).cloned());
    out.retain(|id| modelled.contains(id));
    out
}

/// A record as a line of a memory episode.
fn line(e: &Event, text: String, handles: &Handles) -> Line {
    let from = if is_from_self(e) {
        "me".to_owned()
    } else if let Some(who) = sent_by(e, handles) {
        who.to_string()
    } else {
        e.fields
            .get("sender_id")
            .and_then(Value::as_text)
            .map(privacy::handle)
            .unwrap_or_else(|| "someone".to_owned())
    };
    Line {
        record: e.id.clone(),
        source: SourceId::new(
            sources_of(e)
                .into_iter()
                .next()
                .unwrap_or_else(|| "unknown".into()),
        ),
        at: e.at,
        from,
        text,
    }
}

/// Make a recent import searchable on the first "Ask about", even when the
/// person was modelled after import. Keep model extraction on its normal schedule.
/// The recorded_at index avoids replaying the history on every question.
pub(crate) fn for_lookup(db: &Db, now: Time) -> Result<(), String> {
    make(db)?;
    let pending: bool = db
        .read_sql(|c| {
            c.query_row(
                "SELECT EXISTS (
                    SELECT 1 FROM observed o WHERE o.recorded_at BETWEEN ?1 AND ?2
                    AND o.type IN ('message', 'event') AND NOT o.erased AND NOT o.deleted
                    AND NOT EXISTS (SELECT 1 FROM remember_records r WHERE r.record = o.id)
                )",
                [now.0.saturating_sub(cadence::EVERY_30_MINUTES.0), now.0],
                |r| r.get(0),
            )
        })
        .map_err(|e| e.0)?;
    if pending {
        remember(db, None, now)?;
    }
    Ok(())
}

/// Hand each committed episode to memory once, and extract candidate beliefs from each
/// stored episode through `gateway`, if there is one.
pub fn remember(db: &Db, gateway: Option<&Gateway>, now: Time) -> Result<Remembered, String> {
    make(db)?;
    let memory = Memory::open(db).map_err(|e| e.to_string())?;
    let world = wire::world(db)?;
    let handles = Handles::of_world(&world);
    let modelled: BTreeSet<EntityId> = world.entities.keys().cloned().collect();
    let events: BTreeMap<EventId, Event> = db
        .read(LogId::Observed, &Cut { recorded_at: now })
        .map_err(|e| e.0)?
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Event(e) => Some((e.id.clone(), e)),
            _ => None,
        })
        .collect();
    plan(db, &events, &handles, &modelled, now)?;

    let mut done = Remembered::default();
    for (id, state) in open_episodes(db)? {
        let episode = match state {
            State::Planned => {
                let Some(episode) = build(db, &id, &events, &handles, &modelled)? else {
                    set_state(db, &id, State::Erased, None, now)?;
                    done.erased += 1;
                    continue;
                };
                memory
                    .store_episode(&episode, now)
                    .map_err(|e| format!("storing a memory episode: {e}"))?;
                set_state(db, &id, State::Stored, None, now)?;
                done.stored += 1;
                episode
            }
            _ => match memory.episode(&id).map_err(|e| e.to_string())? {
                Some((episode, _)) => episode,
                None => {
                    set_state(db, &id, State::Erased, None, now)?;
                    done.erased += 1;
                    continue;
                }
            },
        };
        let Some(gateway) = gateway else {
            done.waiting += 1;
            continue;
        };
        match memory.write(gateway, &episode, now) {
            Ok(written) => {
                set_state(db, &id, State::Extracted, None, now)?;
                done.extracted += 1;
                done.dropped += written.dropped.len();
            }
            Err(MemoryError::Model(why)) => {
                failed(db, &id, &why, now)?;
                done.failed += 1;
            }
            Err(e) => return Err(format!("extracting from a memory episode: {e}")),
        }
    }
    Ok(done)
}

/// Group the committed records not yet planned into memory episodes, and write the
/// grouping down in one transaction. A record ingest threads into no episode, or that
/// holds no words, is noted and passed over; an episode about no one modelled yet waits,
/// unplanned.
fn plan(
    db: &Db,
    events: &BTreeMap<EventId, Event>,
    handles: &Handles,
    modelled: &BTreeSet<EntityId>,
    now: Time,
) -> Result<(), String> {
    let planned: BTreeSet<String> = db
        .read_sql(|c| {
            let mut q = c.prepare("SELECT record FROM remember_records")?;
            q.query_map([], |r| r.get(0))?.collect()
        })
        .map_err(|e| e.0)?;
    let replaced: BTreeSet<&EventId> = events
        .values()
        .filter_map(|e| e.supersedes.as_ref())
        .collect();
    let threads = ingest::Episodes::open(db).map_err(|e| e.to_string())?;
    let mut passed: Vec<&EventId> = Vec::new();
    let mut groups: BTreeMap<String, Vec<&Event>> = BTreeMap::new();
    for e in events.values().filter(|e| !planned.contains(e.id.as_str())) {
        let usable = !e.erased && !e.deleted && !replaced.contains(&e.id) && words(e).is_some();
        let thread = if usable {
            threads.of(&e.id).map_err(|e| e.to_string())?
        } else {
            None
        };
        match thread {
            Some(t) => groups.entry(t.0).or_default().push(e),
            None => passed.push(&e.id),
        }
    }
    let mut rows: Vec<(&EventId, Option<String>)> =
        passed.into_iter().map(|id| (id, None)).collect();
    let mut episodes: Vec<String> = Vec::new();
    for (thread, mut records) in groups {
        records.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        let about: BTreeSet<EntityId> = records
            .iter()
            .flat_map(|e| people(e, handles, modelled))
            .collect();
        // About no one you model yet: left unplanned, so a later run takes the thread up
        // once you model someone in it.
        if about.is_empty() {
            continue;
        }
        let ids: Vec<&str> = records.iter().map(|e| e.id.as_str()).collect();
        let id = format!("{thread}/{}", &digest(&ids)[..16]);
        rows.extend(records.iter().map(|e| (&e.id, Some(id.clone()))));
        episodes.push(id);
    }
    if rows.is_empty() {
        return Ok(());
    }
    db.write_sql(|tx| {
        for (record, episode) in &rows {
            tx.execute(
                "INSERT OR IGNORE INTO remember_records (record, episode, recorded_at)
                 VALUES (?1, ?2, ?3)",
                params![record.as_str(), episode, now.0],
            )?;
        }
        for id in &episodes {
            tx.execute(
                "INSERT OR IGNORE INTO remember_episodes (id, state, recorded_at, updated_at)
                 VALUES (?1, 'planned', ?2, ?2)",
                params![id, now.0],
            )?;
        }
        Ok(())
    })
    .map_err(|e| e.0)
}

/// The memory episodes not yet extracted, nor erased, oldest first.
fn open_episodes(db: &Db) -> Result<Vec<(String, State)>, String> {
    let rows: Vec<(String, String)> = db
        .read_sql(|c| {
            let mut q = c.prepare(
                "SELECT id, state FROM remember_episodes WHERE state IN ('planned', 'stored')
                 ORDER BY recorded_at, id",
            )?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })
        .map_err(|e| e.0)?;
    Ok(rows
        .into_iter()
        .map(|(id, s)| (id, State::parse(&s)))
        .collect())
}

/// A planned memory episode, from its records as they are stored now. `None` when none
/// of them holds words any more: they were erased.
fn build(
    db: &Db,
    id: &str,
    events: &BTreeMap<EventId, Event>,
    handles: &Handles,
    modelled: &BTreeSet<EntityId>,
) -> Result<Option<Episode>, String> {
    let records: Vec<String> = db
        .read_sql(|c| {
            let mut q = c.prepare("SELECT record FROM remember_records WHERE episode = ?1")?;
            q.query_map([id], |r| r.get(0))?.collect()
        })
        .map_err(|e| e.0)?;
    let mut held: Vec<&Event> = records
        .iter()
        .filter_map(|r| events.get(&EventId::new(r)))
        .filter(|e| !e.erased)
        .collect();
    held.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    let lines: Vec<Line> = held
        .iter()
        .filter_map(|e| words(e).map(|text| line(e, text, handles)))
        .collect();
    let about: Vec<EntityId> = held
        .iter()
        .flat_map(|e| people(e, handles, modelled))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if lines.is_empty() || about.is_empty() {
        return Ok(None);
    }
    Ok(Some(Episode {
        id: id.to_owned(),
        thread: thread_of(held[0]),
        about,
        lines,
        importance: IMPORTANCE,
    }))
}

fn set_state(
    db: &Db,
    id: &str,
    state: State,
    error: Option<&str>,
    now: Time,
) -> Result<(), String> {
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE remember_episodes SET state = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, state.as_str(), error, now.0],
        )
    })
    .map(|_| ())
    .map_err(|e| e.0)
}

/// An extraction failed: count the try and keep why. The gateway's reasons hold no
/// prompt or reply text.
fn failed(db: &Db, id: &str, why: &str, now: Time) -> Result<(), String> {
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE remember_episodes SET tries = tries + 1, error = ?2, updated_at = ?3
             WHERE id = ?1",
            params![id, why, now.0],
        )
    })
    .map(|_| ())
    .map_err(|e| e.0)
}

// ---------------------------------------------------------------------------
// Citation

/// A belief a model used for a forecast it opened, and the answer the belief expects.
#[derive(Clone, Debug, PartialEq)]
pub struct Cite {
    pub forecast: ForecastId,
    pub belief: BeliefId,
    pub expects: String,
    /// The situational readings in force at the stimulus, as the kind declares them.
    pub situation: Vec<String>,
}

/// What the door did with the citations it was given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cited {
    pub recorded: usize,
    /// Each citation refused, with why.
    pub refused: Vec<(Cite, String)>,
}

/// Record the citations of the forecasts `stimulus` opened. A citation is refused unless
/// its forecast is in the ledger and was opened by this record, its belief was known
/// before the record (on the record clock, as the forecast saw beliefs), was in the view
/// of the forecast's subject at the record's time (the kernel's `view_of` keeps it), and
/// it expects one of the question's answers.
pub fn cite(db: &Db, stimulus: &Event, cites: &[Cite], now: Time) -> Result<Cited, String> {
    let mut done = Cited::default();
    if cites.is_empty() {
        return Ok(done);
    }
    let memory = Memory::open(db).map_err(|e| e.to_string())?;
    let ledger = db
        .read(LogId::Ledger, &Cut { recorded_at: now })
        .map_err(|e| e.0)?
        .rows;
    let world = wire::world(db)?;
    let before = stimulus.at.plus(Span(-1));
    for c in cites {
        let forecast = ledger.iter().find_map(|r| match r {
            Row::Forecast(f) if f.id == c.forecast => Some(f),
            _ => None,
        });
        let why = match forecast {
            None => Some(format!("forecast {} is not in the ledger", c.forecast)),
            Some(f) => {
                let known = memory
                    .belief_known_at(&c.belief, before)
                    .map_err(|e| e.to_string())?;
                let answers = match &f.distribution {
                    Distribution::Outcomes(p) => p.contains_key(&c.expects),
                    Distribution::Quantiles { .. } | Distribution::Decimal { .. } => false,
                };
                match known {
                    _ if f.question.opened != stimulus.at => {
                        Some(format!("forecast {} was not opened by this record", f.id))
                    }
                    None => Some(format!(
                        "belief {} was not known before the record",
                        c.belief
                    )),
                    Some(v)
                        if !view_of(
                            &world,
                            &f.question.subject,
                            stimulus.at,
                            &[],
                            std::slice::from_ref(&v.belief),
                        )
                        .is_ok_and(|view| !view.beliefs.is_empty()) =>
                    {
                        Some(format!(
                            "belief {} was not in the view of {} at the record's time",
                            c.belief, f.question.subject
                        ))
                    }
                    Some(_) if !answers => Some(format!(
                        "{:?} is not an answer to forecast {}",
                        c.expects, f.id
                    )),
                    Some(_) => None,
                }
            }
        };
        if let Some(why) = why {
            done.refused.push((c.clone(), why));
            continue;
        }
        memory
            .cite(
                &c.forecast,
                &Citation {
                    belief: c.belief.clone(),
                    expects: c.expects.clone(),
                    record: stimulus.id.clone(),
                    thread: thread_of(stimulus),
                    at: stimulus.at,
                    situation: c.situation.clone(),
                },
                now,
            )
            .map_err(|e| e.to_string())?;
        done.recorded += 1;
    }
    Ok(done)
}

// ---------------------------------------------------------------------------
// Settlement

/// Step the beliefs each newly settled, cited forecast used, and compensate the steps
/// of rows a correction replaced. Settling again changes nothing.
pub fn settle(db: &Db, now: Time) -> Result<memory::Settled, String> {
    Memory::open(db)
        .and_then(|m| m.settle(now))
        .map_err(|e| format!("memory: settling beliefs: {e}"))
}

// ---------------------------------------------------------------------------
// The jobs

fn remember_job<D: Door>(cx: &JobContext<'_>) -> Result<(), String> {
    let gateway = D::gateway(cx.db)?;
    remember(cx.db, gateway.as_ref(), cx.now)?;
    // Name at most four new contacts per scheduled pass. A failed endpoint
    // waits until the next pass. No intake lock is held during model I/O.
    if let Some(gateway) = gateway {
        let schema = wire::schema(&wire::packs(cx.db.root())?)?;
        let intake = intake::Intake::open(cx.db, schema, cx.now).map_err(|e| e.to_string())?;
        let requests = intake
            .missing_names(&gateway, 4)
            .map_err(|e| e.to_string())?;
        for request in requests {
            if !matches!(gateway.call::<intake::Naming>(&request), Ok(answer) if matches!(answer.outcome, gateway::Outcome::Value(_)))
            {
                break;
            }
        }
    }
    Ok(())
}

fn settle_job(cx: &JobContext<'_>) -> Result<(), String> {
    settle(cx.db, cx.now).map(|_| ())
}

/// The scheduled jobs: `remember` every 30 minutes, the write path with the model `D`
/// gives; `settle-beliefs` every 30 minutes, after scoring's `settle`. Both in the
/// settle stage, so a missed run catches up before consolidation.
pub fn jobs<D: Door>() -> JobModule {
    JobModule {
        name: "remember",
        jobs: vec![
            JobSpec {
                name: "remember",
                every: cadence::EVERY_30_MINUTES,
                stage: Stage::Settle,
                run: remember_job::<D>,
            },
            JobSpec {
                name: "settle-beliefs",
                every: cadence::EVERY_30_MINUTES,
                stage: Stage::Settle,
                run: settle_job,
            },
        ],
    }
}
