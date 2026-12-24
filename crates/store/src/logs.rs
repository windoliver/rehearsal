//! The kernel's `Store` on SQLite: append to one log with its cursor in one transaction,
//! and read a log up to a cut.

use std::collections::BTreeMap;

use kernel::api::{Appended, Cursor, Cut, LogId, Row, Rows, Store, StoreError};
use kernel::engine::Frame;
use kernel::ledger::{Correction, Forecast, Loss, Resolution, Score};
use kernel::nouns::{Belief, EntityId, Event, EventId, EventType, SourceId, Time};
use kernel::questions::Question;
use rusqlite::{OptionalExtension, Transaction, params, types::Value as SqlValue};

use crate::{Db, Sql, project, refuse};

/// The table of each event log.
pub(crate) fn event_table(log: LogId) -> Option<&'static str> {
    match log {
        LogId::Observed => Some("observed"),
        LogId::Proposed => Some("proposed"),
        LogId::Simulated => Some("simulated"),
        LogId::Ledger | LogId::Beliefs => None,
    }
}

pub(crate) const EVENT_TABLES: [&str; 3] = ["observed", "proposed", "simulated"];
const LEDGER_TABLES: [&str; 4] = ["forecasts", "resolutions", "corrections", "scores"];

fn json<T: serde::Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_string(value).sql()
}

/// The latest time anything was appended to a log.
fn last_append(tx: &Transaction, log: LogId) -> Result<Option<i64>, StoreError> {
    tx.query_row(last_append_sql(log), [], |r| r.get(0)).sql()
}

/// A ledger row is recorded at its append's time and no append is before the last, so the
/// last row of each table is its latest. Every forecast asks this: an import that opens
/// thousands must not read the ledger through for each.
fn last_append_sql(log: LogId) -> &'static str {
    match log {
        LogId::Observed => {
            "SELECT max(t) FROM (SELECT max(recorded_at) t FROM observed
             UNION ALL SELECT max(recorded_at) FROM cursors)"
        }
        LogId::Proposed => "SELECT max(recorded_at) FROM proposed",
        LogId::Simulated => "SELECT max(recorded_at) FROM simulated",
        LogId::Ledger => {
            "SELECT max(t) FROM (
             SELECT * FROM (SELECT committed_at t FROM forecasts ORDER BY seq DESC LIMIT 1)
             UNION ALL
             SELECT * FROM (SELECT recorded_at FROM resolutions ORDER BY seq DESC LIMIT 1)
             UNION ALL
             SELECT * FROM (SELECT recorded_at FROM corrections ORDER BY seq DESC LIMIT 1)
             UNION ALL
             SELECT * FROM (SELECT recorded_at FROM scores ORDER BY seq DESC LIMIT 1))"
        }
        LogId::Beliefs => "SELECT max(recorded_at) FROM beliefs",
    }
}

/// How far each source had been read by a time: its last cursor then. An import writes a
/// cursor with each record, and every settle asks this, so it passes over them once.
const MARKS: &str = "SELECT source, watermark FROM cursors WHERE seq IN
    (SELECT max(seq) FROM cursors WHERE recorded_at <= ?1 GROUP BY source)";

fn next_ledger_seq(tx: &Transaction) -> Result<i64, StoreError> {
    tx.query_row(
        "SELECT coalesce(max(s), 0) + 1 FROM (SELECT max(seq) s FROM forecasts
         UNION ALL SELECT max(seq) FROM resolutions UNION ALL SELECT max(seq) FROM corrections
         UNION ALL SELECT max(seq) FROM scores)",
        [],
        |r| r.get(0),
    )
    .sql()
}

/// Add one event to an event log. `None` when the observed log already holds the record
/// (by content key, or by id): it is linked, not added.
fn insert_event(tx: &Transaction, table: &str, e: &Event) -> Result<Option<i64>, StoreError> {
    if let Some((name, _)) = e.fields.iter().find(|(_, v)| !v.is_finite()) {
        return refuse(format!("field {name} of {} is not a finite number", e.id));
    }
    if table == "observed" {
        let held: Option<i64> = tx
            .query_row(
                "SELECT seq FROM observed WHERE content_key = ?1 OR id = ?2",
                params![e.content_key, e.id.as_str()],
                |r| r.get(0),
            )
            .optional()
            .sql()?;
        if held.is_some() {
            return Ok(None);
        }
    }
    let seq: i64 = tx
        .query_row(
            &format!("SELECT coalesce(max(seq), 0) + 1 FROM {table}"),
            [],
            |r| r.get(0),
        )
        .sql()?;
    // The store gives a draft its id; only the observed log needs one from its source.
    let id = if e.id.as_str().is_empty() && table != "observed" {
        format!("{table}-{seq}")
    } else {
        e.id.to_string()
    };
    tx.execute(
        &format!(
            "INSERT INTO {table} (seq, id, type, at, recorded_at, entities, fields,
                                  content_key, supersedes, deleted, erased)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
        ),
        params![
            seq,
            id,
            e.kind.as_str(),
            e.at.0,
            e.recorded_at.0,
            json(&e.entities)?,
            json(&e.fields)?,
            e.content_key,
            e.supersedes.as_ref().map(EventId::as_str),
            e.deleted,
            e.erased,
        ],
    )
    .sql()?;
    Ok(Some(seq))
}

fn insert_forecast(tx: &Transaction, seq: i64, f: &Forecast) -> Result<(), StoreError> {
    let mut question = serde_json::to_value(&f.question).sql()?;
    // The subject is kept in its own column, so erasure can take it and leave the rest.
    if let Some(q) = question.as_object_mut() {
        q.remove("subject");
    }
    let origin = serde_json::to_value(f.origin).sql()?;
    tx.execute(
        "INSERT INTO forecasts (seq, id, setup, template, subject, origin, committed_at,
                                question, frame, distribution)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            seq,
            f.id.as_str(),
            f.frame.setup.digest(),
            f.question.template.as_str(),
            f.question.subject.as_str(),
            origin.as_str(),
            f.committed_at.0,
            question.to_string(),
            json(&f.frame)?,
            json(&f.distribution)?,
        ],
    )
    .sql()?;
    Ok(())
}

/// The set-up key a ledger row is filed under: its forecast's.
fn setup_of(tx: &Transaction, forecast: &str) -> Result<String, StoreError> {
    tx.query_row(
        "SELECT setup FROM forecasts WHERE id = ?1",
        [forecast],
        |r| r.get(0),
    )
    .optional()
    .sql()?
    .map_or_else(
        || refuse(format!("the ledger holds no forecast {forecast}")),
        Ok,
    )
}

fn insert_resolution(tx: &Transaction, seq: i64, r: &Resolution) -> Result<(), StoreError> {
    let setup = setup_of(tx, r.forecast.as_str())?;
    tx.execute(
        "INSERT INTO resolutions (seq, id, forecast, setup, found, settled_by, cites, as_of,
                                  recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            seq,
            r.id,
            r.forecast.as_str(),
            setup,
            json(&r.found)?,
            json(&r.by)?,
            json(&r.cites)?,
            r.as_of.0,
            r.recorded_at.0,
        ],
    )
    .sql()?;
    Ok(())
}

fn insert_correction(tx: &Transaction, seq: i64, c: &Correction) -> Result<(), StoreError> {
    let setup = setup_of(tx, c.forecast.as_str())?;
    tx.execute(
        "INSERT INTO corrections (seq, id, forecast, setup, replaces, found, settled_by, cites,
                                  as_of, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            seq,
            c.id,
            c.forecast.as_str(),
            setup,
            c.replaces,
            json(&c.found)?,
            json(&c.by)?,
            json(&c.cites)?,
            c.as_of.0,
            c.recorded_at.0,
        ],
    )
    .sql()?;
    Ok(())
}

fn insert_score(tx: &Transaction, seq: i64, s: &Score) -> Result<(), StoreError> {
    if std::iter::once(&s.value)
        .chain(s.baselines.values())
        .any(|v| v.as_number().is_some_and(|n| !n.is_finite()) || s.value.partial_cmp(v).is_none())
    {
        return refuse(format!("score {} is not finite or its units differ", s.id));
    }
    let value = match &s.value {
        Loss::Number(n) => SqlValue::Real(*n),
        Loss::Decimal(d) => SqlValue::Text(json(d)?),
    };
    let rule = serde_json::to_value(s.rule).sql()?;
    tx.execute(
        "INSERT INTO scores (seq, id, forecast, of_row, rule, value, baselines, setup,
                             recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            seq,
            s.id,
            s.forecast.as_str(),
            s.of,
            rule.as_str(),
            value,
            json(&s.baselines)?,
            s.setup,
            s.recorded_at.0,
        ],
    )
    .sql()?;
    Ok(())
}

fn insert_belief(tx: &Transaction, b: &Belief) -> Result<(), StoreError> {
    if !b.estimate.is_finite() || !b.confidence.is_finite() {
        return refuse(format!("belief {} holds a number that is not finite", b.id));
    }
    let grounding = serde_json::to_value(b.grounding).sql()?;
    let state = serde_json::to_value(b.state).sql()?;
    tx.execute(
        "INSERT INTO beliefs (id, version, about, target, estimate, spread, confidence,
                              grounding, state, evidence, valid_from, valid_until,
                              recorded_at, rolls_back)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            b.id.as_str(),
            b.version,
            b.about.as_str(),
            b.of,
            json(&b.estimate)?,
            b.spread,
            b.confidence,
            grounding.as_str(),
            state.as_str(),
            json(&b.evidence)?,
            b.valid_from.0,
            b.valid_until.map(|t| t.0),
            b.recorded_at.0,
            b.rolls_back,
        ],
    )
    .sql()?;
    Ok(())
}

impl Store for Db {
    fn append(
        &self,
        log: LogId,
        at: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<Appended, StoreError> {
        if cursor.is_some() && log != LogId::Observed {
            return refuse("a cursor goes with the observed log only");
        }
        for row in rows {
            if !row.belongs_in(log) {
                return refuse(format!("a row of this type does not go in the {log:?} log"));
            }
            if row.recorded_at() != at {
                return refuse("every row in one append is recorded at the append's time");
            }
        }
        self.tx(|tx| {
            if last_append(tx, log)?.is_some_and(|last| at.0 < last) {
                return refuse(format!("{log:?}: {at} is before the last append"));
            }
            let mut done = Appended::default();
            let mut added: Vec<(i64, &Event)> = Vec::new();
            for row in rows {
                match row {
                    Row::Event(e) => {
                        let table = event_table(log).expect("an event goes in an event log");
                        match insert_event(tx, table, e)? {
                            Some(seq) => {
                                done.added += 1;
                                if log == LogId::Observed {
                                    added.push((seq, e));
                                }
                            }
                            None => done.linked += 1,
                        }
                    }
                    Row::Belief(b) => {
                        insert_belief(tx, b)?;
                        done.added += 1;
                    }
                    ledger => {
                        let seq = next_ledger_seq(tx)?;
                        match ledger {
                            Row::Forecast(f) => insert_forecast(tx, seq, f)?,
                            Row::Resolution(r) => insert_resolution(tx, seq, r)?,
                            Row::Correction(c) => insert_correction(tx, seq, c)?,
                            Row::Score(s) => insert_score(tx, seq, s)?,
                            Row::Event(_) | Row::Belief(_) => unreachable!(),
                        }
                        done.added += 1;
                    }
                }
            }
            if let Some(c) = cursor {
                tx.execute(
                    "INSERT INTO cursors (source, position, watermark, recorded_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![c.source.as_str(), c.position, c.watermark.0, at.0],
                )
                .sql()?;
            }
            project::on_observed(tx, &added)?;
            Ok(done)
        })
    }

    fn read(&self, log: LogId, cut: &Cut) -> Result<Rows, StoreError> {
        let conn = self.lock();
        let cut = cut.recorded_at.0;
        let mut out = Rows::default();
        match log {
            LogId::Observed | LogId::Proposed | LogId::Simulated => {
                let table = event_table(log).expect("an event log");
                out.rows = read_events(&conn, table, "recorded_at <= ?1", [cut])?
                    .into_iter()
                    .map(|(_, e)| Row::Event(e))
                    .collect();
            }
            LogId::Ledger => out.rows = read_ledger(&conn, cut)?,
            LogId::Beliefs => out.rows = read_beliefs(&conn, cut)?,
        }
        if log == LogId::Observed {
            let mut q = conn.prepare(MARKS).sql()?;
            let marks = q
                .query_map([cut], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .sql()?;
            for mark in marks {
                let (source, watermark) = mark.sql()?;
                out.watermarks
                    .insert(SourceId::new(source), Time(watermark));
            }
        }
        Ok(out)
    }
}

impl Db {
    /// The observed records with these ids, in append order: an indexed read of a few
    /// records where `read` would read the whole log.
    pub fn observed_by_id(&self, ids: &[EventId]) -> Result<Vec<Event>, StoreError> {
        let ids: Vec<&str> = ids.iter().map(EventId::as_str).collect();
        let ids = serde_json::to_string(&ids).sql()?;
        let conn = self.lock();
        Ok(read_events(
            &conn,
            "observed",
            "id IN (SELECT value FROM json_each(?1))",
            [ids],
        )?
        .into_iter()
        .map(|(_, e)| e)
        .collect())
    }

    /// The proposed events of one type recorded by `by`, in append order, each with its
    /// `seq`. `read` would take in every other type too: for a few drafts, each point of
    /// each guide.
    pub fn proposed_of(&self, kind: &str, by: Time) -> Result<Vec<(i64, Event)>, StoreError> {
        let conn = self.lock();
        let of = rusqlite::params![kind, by.0];
        read_events(&conn, "proposed", "type = ?1 AND recorded_at <= ?2", of)
    }
}

/// Events of one log matching a condition on its columns, in append order, with their
/// `seq`.
pub(crate) fn read_events<P: rusqlite::Params>(
    conn: &rusqlite::Connection,
    table: &str,
    condition: &str,
    params: P,
) -> Result<Vec<(i64, Event)>, StoreError> {
    // Retention can replace a shared archive with one blob per record.
    // Keep the original append-only row intact, including its provenance.
    let evidence = if table == "observed" && conn.table_exists(None, "record_evidence").sql()? {
        "LEFT JOIN record_evidence ON record_evidence.record = observed.seq"
    } else {
        ""
    };
    let fields = if evidence.is_empty() {
        "fields"
    } else {
        "CASE WHEN hash IS NULL OR erased THEN fields
          ELSE json_set(fields, '$.raw_ref', 'blob://' || hash) END"
    };
    let mut q = conn
        .prepare(&format!(
            "SELECT seq, id, type, at, recorded_at, entities, {fields}, content_key, supersedes,
                    deleted, erased
             FROM {table} {evidence} WHERE {condition} ORDER BY seq"
        ))
        .sql()?;
    let rows = q
        .query_map(params, |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, bool>(9)?,
                r.get::<_, bool>(10)?,
            ))
        })
        .sql()?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, id, kind, at, recorded_at, entities, fields, key, supersedes, deleted, erased) =
            row.sql()?;
        out.push((
            seq,
            Event {
                id: EventId::new(id),
                kind: EventType::new(kind),
                at: Time(at),
                recorded_at: Time(recorded_at),
                entities: serde_json::from_str(&entities).sql()?,
                fields: serde_json::from_str(&fields).sql()?,
                content_key: key,
                supersedes: supersedes.map(EventId::new),
                deleted,
                erased,
            },
        ));
    }
    Ok(out)
}

fn read_ledger(conn: &rusqlite::Connection, cut: i64) -> Result<Vec<Row>, StoreError> {
    let mut rows: BTreeMap<i64, Row> = BTreeMap::new();

    let mut q = conn
        .prepare(
            "SELECT seq, id, subject, origin, committed_at, question, frame, distribution
             FROM forecasts WHERE committed_at <= ?1",
        )
        .sql()?;
    let found = q
        .query_map([cut], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        })
        .sql()?;
    for row in found {
        let (seq, id, subject, origin, committed_at, question, frame, distribution) = row.sql()?;
        let mut question: serde_json::Value = serde_json::from_str(&question).sql()?;
        if let Some(q) = question.as_object_mut() {
            // An erased forecast is about no one.
            q.insert("subject".into(), subject.unwrap_or_default().into());
        }
        let question: Question = serde_json::from_value(question).sql()?;
        let frame: Frame = serde_json::from_str(&frame).sql()?;
        rows.insert(
            seq,
            Row::Forecast(Forecast {
                id: kernel::nouns::ForecastId::new(id),
                question,
                frame,
                distribution: serde_json::from_str(&distribution).sql()?,
                origin: serde_json::from_value(origin.into()).sql()?,
                committed_at: Time(committed_at),
            }),
        );
    }

    for table in ["resolutions", "corrections"] {
        let replaces = if table == "corrections" {
            "replaces"
        } else {
            "''"
        };
        let mut q = conn
            .prepare(&format!(
                "SELECT seq, id, forecast, {replaces}, found, settled_by, cites, as_of, recorded_at
                 FROM {table} WHERE recorded_at <= ?1"
            ))
            .sql()?;
        let found = q
            .query_map([cut], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                ))
            })
            .sql()?;
        for row in found {
            let (seq, id, forecast, replaces, found, by, cites, as_of, recorded_at) = row.sql()?;
            let forecast = kernel::nouns::ForecastId::new(forecast);
            let found = serde_json::from_str(&found).sql()?;
            let by = serde_json::from_str(&by).sql()?;
            let cites = serde_json::from_str(&cites).sql()?;
            let (as_of, recorded_at) = (Time(as_of), Time(recorded_at));
            let row = if table == "corrections" {
                Row::Correction(Correction {
                    id,
                    forecast,
                    replaces,
                    found,
                    by,
                    cites,
                    as_of,
                    recorded_at,
                })
            } else {
                Row::Resolution(Resolution {
                    id,
                    forecast,
                    found,
                    by,
                    cites,
                    as_of,
                    recorded_at,
                })
            };
            rows.insert(seq, row);
        }
    }

    let mut q = conn
        .prepare(
            "SELECT seq, id, forecast, of_row, rule, value, baselines, setup, recorded_at
             FROM scores WHERE recorded_at <= ?1",
        )
        .sql()?;
    let found = q
        .query_map([cut], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, SqlValue>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })
        .sql()?;
    for row in found {
        let (seq, id, forecast, of, rule, value, baselines, setup, recorded_at) = row.sql()?;
        rows.insert(
            seq,
            Row::Score(Score {
                id,
                forecast: kernel::nouns::ForecastId::new(forecast),
                of,
                rule: serde_json::from_value(rule.into()).sql()?,
                value: match value {
                    SqlValue::Real(n) => Loss::Number(n),
                    SqlValue::Text(s) => Loss::Decimal(serde_json::from_str(&s).sql()?),
                    _ => return refuse("invalid stored score"),
                },
                baselines: serde_json::from_str(&baselines).sql()?,
                setup,
                recorded_at: Time(recorded_at),
            }),
        );
    }
    debug_assert!(LEDGER_TABLES.len() == 4);
    Ok(rows.into_values().collect())
}

fn read_beliefs(conn: &rusqlite::Connection, cut: i64) -> Result<Vec<Row>, StoreError> {
    let mut q = conn
        .prepare(
            "SELECT id, version, about, target, estimate, spread, confidence, grounding, state,
                    evidence, valid_from, valid_until, recorded_at, rolls_back
             FROM beliefs WHERE recorded_at <= ?1 ORDER BY seq",
        )
        .sql()?;
    let found = q
        .query_map([cut], |r| {
            Ok((
                (
                    r.get::<_, String>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<f64>>(5)?,
                    r.get::<_, f64>(6)?,
                ),
                (
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, i64>(10)?,
                    r.get::<_, Option<i64>>(11)?,
                    r.get::<_, i64>(12)?,
                    r.get::<_, Option<u32>>(13)?,
                ),
            ))
        })
        .sql()?;
    let mut rows = Vec::new();
    for row in found {
        let (
            (id, version, about, of, estimate, spread, confidence),
            (grounding, state, evidence, valid_from, valid_until, recorded_at, rolls_back),
        ) = row.sql()?;
        rows.push(Row::Belief(Belief {
            id: kernel::nouns::BeliefId::new(id),
            version,
            about: EntityId::new(about.unwrap_or_default()),
            of,
            estimate: serde_json::from_str(&estimate).sql()?,
            spread,
            confidence,
            grounding: serde_json::from_value(grounding.into()).sql()?,
            state: serde_json::from_value(state.into()).sql()?,
            evidence: serde_json::from_str(&evidence).sql()?,
            valid_from: Time(valid_from),
            valid_until: valid_until.map(Time),
            recorded_at: Time(recorded_at),
            rolls_back,
        }));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, StatementStatus};

    #[test]
    fn the_marks_of_a_long_import_are_read_in_one_pass_over_its_cursors() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("sql/0001.sql")).unwrap();
        let cursors = 400;
        for n in 1..=cursors {
            let source = if n % 2 == 0 { "mail" } else { "chat" };
            c.execute(
                "INSERT INTO cursors (source, position, watermark, recorded_at)
                 VALUES (?1, ?2, ?2, ?2)",
                params![source, n],
            )
            .unwrap();
        }
        let mut q = c.prepare(MARKS).unwrap();
        let mut marks = |by: i64| -> Vec<(String, i64)> {
            let rows = q.query_map([by], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            let mut marks: Vec<_> = rows.map(Result::unwrap).collect();
            marks.sort();
            marks
        };
        assert_eq!(marks(101), [("chat".into(), 101), ("mail".into(), 100)]);
        assert_eq!(marks(400), [("chat".into(), 399), ("mail".into(), 400)]);
        let steps = q.get_status(StatementStatus::VmStep);
        assert!(steps < 100 * cursors, "{steps} steps for {cursors} cursors");
    }

    /// Issue #151: one sync can open and settle thousands of forecasts, and each append
    /// asks for the time of the last one.
    #[test]
    fn the_last_ledger_append_is_found_without_reading_the_ledger() {
        let mut c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("sql/0001.sql")).unwrap();
        c.execute_batch(include_str!("sql/0003.sql")).unwrap();
        let tx = c.transaction().unwrap();
        assert_eq!(last_append(&tx, LogId::Ledger).unwrap(), None);

        for n in 0..24_i64 {
            tx.execute(
                "INSERT INTO forecasts (seq, id, setup, template, origin, committed_at,
                                        question, frame, distribution)
                 VALUES (?1, ?1, 's', 't', 'shadow', ?1, '{}', '{}', '{}')",
                [n + 1],
            )
            .unwrap();
        }
        let found = |last: i64| {
            assert_eq!(last_append(&tx, LogId::Ledger).unwrap(), Some(last));
            let mut q = tx.prepare(last_append_sql(LogId::Ledger)).unwrap();
            let t: i64 = q.query_row([], |r| r.get(0)).unwrap();
            assert_eq!(t, last);
            let read = q.get_status(StatementStatus::FullscanStep);
            assert!(read < 8, "{read} rows read for the last of 24 forecasts");
        };
        found(24);
        // Whichever table the last append went to.
        let settled = "'{}', '{}', '[]', 0";
        for (seq, sql) in [
            (
                30,
                format!(
                    "INSERT INTO resolutions (seq, id, forecast, setup, found, settled_by,
                                              cites, as_of, recorded_at)
                     VALUES (?1, ?1, '1', 's', {settled}, ?1)"
                ),
            ),
            (
                40,
                format!(
                    "INSERT INTO corrections (seq, id, forecast, setup, replaces, found,
                                              settled_by, cites, as_of, recorded_at)
                     VALUES (?1, ?1, '1', 's', '30', {settled}, ?1)"
                ),
            ),
            (
                50,
                "INSERT INTO scores (seq, id, forecast, of_row, rule, value, baselines,
                                     setup, recorded_at)
                 VALUES (?1, ?1, '1', '30', 'brier', 0.5, '{}', 's', ?1)"
                    .to_owned(),
            ),
        ] {
            tx.execute(&sql, [seq]).unwrap();
            found(seq);
        }
    }
}
