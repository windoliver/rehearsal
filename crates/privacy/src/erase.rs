//! Erasure that reaches every copy (design §04 "On disk", §08 "Erasure", `[Erase]`;
//! package 6.3, builds 2, 3, 10 and 11). "Forget this person", "purge this source" and a
//! source's retention period are one operation on a [`Subject`]:
//!
//! 1. The store empties its rows, deletes the blobs only they held and the files they were
//!    read from, and rewrites every snapshot, leaving content-free markers so the ledger
//!    still adds up ([`store::Db::erase`]). What was read out of a record goes with it: a
//!    document attached to a message, an event in its text. The memory library loses its
//!    rows about the person ([`memory::Memory::erase`]) and every episode that held one of
//!    the records.
//! 2. Every other table, here and in each snapshot, loses the rows that hold an erased
//!    id, as a whole value or as a string inside JSON: the person, the records, and the
//!    beliefs, forecasts and episodes about them. Rows that hang off those by a foreign
//!    key go with them. Rows are found by id, never by their text.
//! 3. The cache of model responses is emptied: a cache key has no lineage.
//! 4. The person's entity file in `kinds/` is deleted, and any copy still in `inbox/` of a
//!    file step 1 deleted.
//! 5. Cards that used the erased content are rebuilt without it, and the earlier versions
//!    that held it are dropped.
//! 6. The whole folder is read back, decrypted, for the erased text and ids. What is
//!    left is reported, never hidden.
//!
//! No snapshot is taken from the first step to the last: one asked for meanwhile, by the
//! daily job or by you, waits ([`store::Db::hold_snapshots`]). While a person is
//! forgotten, nothing reads `kinds/` from the first step to the fourth: a page or a job
//! that opens the cards waits ([`store::Db::hold_kinds`]), or it would store the person
//! again from the file that is about to go.
//!
//! Exports are yours: the app lists the ones it made, and says they still hold it. Files
//! in `inbox/` are yours too, until they are imported.
//!
//! No route, skill or MCP tool reaches this without the two asks of [`crate::confirm`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use aho_corasick::AhoCorasick;
use kernel::api::StoreError;
use kernel::nouns::{EntityId, Event, EventId, Time, Value};
use memory::Memory;
use serde::Serialize;
use store::rusqlite::{self, Connection, Transaction, params, types::ValueRef};
use store::{Db, Target};

use crate::exports::{self, Export};

/// What is erased.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// "Forget this person": an entity, and every id merged into it.
    Person(Vec<EntityId>),
    /// Observed records, with every version of each: "purge this source", or what a
    /// source's retention period has passed. The people they name stay.
    Records(BTreeSet<EventId>),
}

/// What erasing will remove: what `forget` and `purge` print before they ask.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// Records, each with every version of it.
    pub records: usize,
    /// Forecasts that lose their text. Their numbers and scores stay.
    pub forecasts: usize,
    pub beliefs: usize,
    pub episodes: usize,
    /// Card versions that held the content: the person's own, and others'.
    pub cards: usize,
    /// Others' cards that used it, rebuilt without it.
    pub rebuilt: usize,
    /// Runs that read it and will no longer replay.
    pub runs: usize,
    /// Raw files only these records held, or that one of them was read from.
    pub blobs: usize,
    pub snapshots: usize,
    /// Cached model responses.
    pub cached: usize,
    /// Entity files, and copies of a raw file that goes, by their path in the data folder.
    pub files: Vec<String>,
    /// Exports the app made. They still hold it, and are yours to delete.
    pub exports: Vec<Export>,
}

impl Plan {
    /// Nothing to erase.
    pub fn is_empty(&self) -> bool {
        self.records
            + self.forecasts
            + self.beliefs
            + self.episodes
            + self.cards
            + self.runs
            + self.rebuilt
            == 0
            && self.files.is_empty()
    }

    /// What will go, a line each, as the CLI prints it and the screen shows it.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let n =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        if self.records > 0 {
            lines.push(format!(
                "{}: their text, attachments, index entries and vectors",
                n(self.records, "record", "records")
            ));
        }
        let mut memory = Vec::new();
        if self.beliefs > 0 {
            memory.push(n(self.beliefs, "belief", "beliefs"));
        }
        if self.episodes > 0 {
            memory.push(n(self.episodes, "episode", "episodes"));
        }
        if !memory.is_empty() {
            lines.push(format!("{} in memory", memory.join(" and ")));
        }
        if self.forecasts > 0 {
            lines.push(format!(
                "{} lose their text; their numbers and scores stay",
                n(self.forecasts, "forecast", "forecasts")
            ));
        }
        if self.cards > 0 {
            lines.push(format!(
                "{} that held it",
                n(self.cards, "card version", "card versions")
            ));
        }
        if self.rebuilt > 0 {
            lines.push(format!(
                "{} built on it, rebuilt without it",
                n(self.rebuilt, "card of someone else", "cards of others")
            ));
        }
        if self.runs > 0 {
            lines.push(format!(
                "{} that read it will no longer replay",
                n(self.runs, "run", "runs")
            ));
        }
        if self.blobs > 0 {
            lines.push(format!(
                "{} deleted from blobs/; anything else read from {} stays",
                n(self.blobs, "raw file", "raw files"),
                if self.blobs == 1 { "it" } else { "them" }
            ));
        }
        for file in &self.files {
            lines.push(format!("{file} deleted"));
        }
        if self.snapshots > 0 {
            lines.push(format!(
                "{} rewritten without it",
                n(self.snapshots, "snapshot", "snapshots")
            ));
        }
        if self.cached > 0 {
            lines.push(format!(
                "{} cleared",
                n(
                    self.cached,
                    "cached model response",
                    "cached model responses"
                )
            ));
        }
        for e in &self.exports {
            lines.push(format!(
                "Not erased: the export {} still holds it. It is yours to delete.",
                e.path
            ));
        }
        lines
    }
}

/// What an erasure did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub store: store::Erased,
    /// The memory library's rows about the person.
    pub memory: Option<memory::Erased>,
    /// Rows outside the store and the library that held an erased id.
    pub swept: usize,
    /// Episodes that held one of the records.
    pub episodes: usize,
    pub cached: usize,
    /// Others' cards rebuilt without the content.
    pub rebuilt: Vec<EntityId>,
    pub files: Vec<String>,
    /// Exports the app made, which still hold it.
    pub exports: Vec<Export>,
    /// Places in the folder that still hold any of it, after the read-back. Empty when
    /// the erasure reached every copy.
    pub left: Vec<Hit>,
}

/// One place the read-back found erased content.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Hit {
    /// The file, inside the data folder.
    pub file: String,
    /// The table, for a database file.
    pub table: Option<String>,
    /// How many rows, or 1 for a file.
    pub count: usize,
}

impl fmt::Display for Hit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.table {
            Some(t) => write!(f, "{} · {t} ({} rows)", self.file, self.count),
            None => write!(f, "{}", self.file),
        }
    }
}

/// An erasure that could not run. Nothing was changed when [`EraseError::Refused`].
#[derive(Debug, PartialEq, Eq)]
pub enum EraseError {
    Refused(String),
    Failed(String),
}

impl fmt::Display for EraseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EraseError::Refused(why) | EraseError::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for EraseError {}

impl From<StoreError> for EraseError {
    fn from(e: StoreError) -> Self {
        EraseError::Failed(e.0)
    }
}

impl From<rusqlite::Error> for EraseError {
    fn from(e: rusqlite::Error) -> Self {
        EraseError::Failed(e.to_string())
    }
}

impl From<memory::MemoryError> for EraseError {
    fn from(e: memory::MemoryError) -> Self {
        EraseError::Failed(e.to_string())
    }
}

type Result<T> = std::result::Result<T, EraseError>;

/// A rule as first worded (`Erase.tla`), one switch per flaw. For the property tests
/// only: with one on, the operation does what that wording did.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// Forgetting leaves the rows as they were.
    AppendOnly,
    /// Forgetting deletes the rows.
    DeleteRows,
    /// Forgetting leaves the copies: snapshots, blobs, indexes, the cache, the entity
    /// file and cards' history.
    CopiesRemain,
    /// Runs that read the content stay marked replayable.
    RunsStayReplayable,
}

#[derive(Clone, Copy, Debug, Default)]
struct Wording {
    append_only: bool,
    delete_rows: bool,
    copies_remain: bool,
    runs_stay_replayable: bool,
}

impl Wording {
    fn any(self) -> bool {
        self.append_only || self.delete_rows || self.copies_remain || self.runs_stay_replayable
    }
}

/// What erasure looks for: the erased ids, and the text they held.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needles {
    /// The person's ids, the records', and those of the beliefs, forecasts and episodes
    /// that go with them. A row outside the store that holds one goes.
    pub ids: BTreeSet<String>,
    /// The words: every sentence of the records' text of [`MIN_TEXT`] characters or
    /// more, and the person's addresses and numbers. No copy may keep one.
    pub text: BTreeSet<String>,
    /// Whole values, of any length, that name the person: their ids, `entity:<id>` (how
    /// intake keys an entity file's versions) and their addresses. A row outside the
    /// store with a value equal to one goes. An id shorter than [`MIN_ID`] is matched
    /// only this way, never inside a longer value.
    pub exact: BTreeSet<String>,
}

/// The shortest piece of text erasure looks for. Shorter ones say too little to be
/// theirs: "ok, thanks".
pub const MIN_TEXT: usize = 24;

/// The shortest id erasure matches. Shorter values are counters, not ids.
const MIN_ID: usize = 6;

const IN1: &str = "IN (SELECT value FROM json_each(?1))";
const EVENT_TABLES: [&str; 3] = ["observed", "proposed", "simulated"];

fn json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("ids serialize")
}

fn has_table(c: &Connection, name: &str) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT count(*) > 0 FROM sqlite_schema WHERE type = 'table' AND name = ?1",
        [name],
        |r| r.get(0),
    )
}

fn strings(c: &Connection, sql: &str, p: &str) -> rusqlite::Result<BTreeSet<String>> {
    let mut q = c.prepare(sql)?;
    let found = q.query_map([p], |r| r.get::<_, Option<String>>(0))?;
    let mut out = BTreeSet::new();
    for s in found {
        out.extend(s?);
    }
    Ok(out)
}

fn ints(c: &Connection, sql: &str, p: &str) -> rusqlite::Result<BTreeSet<i64>> {
    let mut q = c.prepare(sql)?;
    let found = q.query_map([p], |r| r.get(0))?;
    found.collect()
}

/// The records a subject erases, by log: seqs, each observed record with every version.
fn records_of(
    c: &Connection,
    subject: &Subject,
) -> rusqlite::Result<Vec<(&'static str, BTreeSet<i64>)>> {
    let mut out = Vec::new();
    match subject {
        Subject::Person(ids) => {
            let ids = json(&ids.iter().map(EntityId::as_str).collect::<Vec<_>>());
            for table in EVENT_TABLES {
                out.push((
                    table,
                    ints(
                        c,
                        &format!(
                            "SELECT seq FROM {table} WHERE erased = 0 AND EXISTS
                             (SELECT 1 FROM json_each({table}.entities) WHERE value {IN1})"
                        ),
                        &ids,
                    )?,
                ));
            }
            // Ingested messages name a person by handle, not in their entity list.
            let handles = handles_of(c, &ids)?;
            out[0].1.extend(by_handle(c, &handles)?);
            out[1].1.extend(proposals_about(c, &ids, handles)?);
        }
        Subject::Records(ids) => {
            let ids = json(&ids.iter().map(EventId::as_str).collect::<Vec<_>>());
            out.push((
                "observed",
                ints(
                    c,
                    &format!("SELECT seq FROM observed WHERE erased = 0 AND id {IN1}"),
                    &ids,
                )?,
            ));
        }
    }
    let observed = &mut out[0].1;
    let lines = lines_of(c)?;
    loop {
        let mut more = ints(
            c,
            &format!(
                "SELECT seq FROM observed WHERE erased = 0 AND seq NOT {IN1} AND (
                   supersedes IN (SELECT id FROM observed WHERE seq {IN1})
                   OR id IN (SELECT supersedes FROM observed WHERE seq {IN1}))"
            ),
            &json(observed),
        )?;
        more.extend(&read_out_of(&lines, observed) - observed);
        if more.is_empty() {
            break;
        }
        observed.extend(more);
    }
    Ok(out)
}

/// The handles of a person, whose ids are a JSON array: how the app finds who a message is
/// from (`server::wire::handles`: the entity's keys, then the identity links as they are
/// now).
fn handles_of(c: &Connection, who: &str) -> rusqlite::Result<BTreeSet<String>> {
    let mut handles: BTreeSet<String> = strings(
        c,
        &format!(
            "SELECT j.value FROM entities e, json_each(e.keys) j
             WHERE e.id {IN1} AND j.type = 'text'"
        ),
        who,
    )?
    .iter()
    .map(|h| crate::handle(h))
    .filter(|h| !h.is_empty())
    .collect();
    if has_table(c, "ingest_identity")? {
        handles.extend(strings(
            c,
            &format!(
                "SELECT i.handle FROM ingest_identity i WHERE i.entity {IN1}
                   AND i.version = (SELECT max(version) FROM ingest_identity j
                                    WHERE j.handle = i.handle)"
            ),
            who,
        )?);
    }
    Ok(handles)
}

/// Review-queue entries about a person: the proposal that found them, what you wrote when
/// you added them, and their links. Each names them as they were found, by an address, a
/// name or an id, or by the name you typed. A namesake at another address is not them.
fn proposals_about(
    c: &Connection,
    who: &str,
    handles: BTreeSet<String>,
) -> rusqlite::Result<BTreeSet<i64>> {
    let mut names = strings(c, "SELECT value FROM json_each(?1)", who)?;
    if has_table(c, "intake_versions")? {
        names.extend(strings(
            c,
            "SELECT json_extract(body, '$.name') FROM intake_versions WHERE json_valid(body)
             AND object IN (SELECT 'entity:' || value FROM json_each(?1))",
            who,
        )?);
    }
    let mut theirs = handles;
    theirs.extend(names.iter().map(|n| crate::handle(n)));
    theirs.remove("");
    let mut found = BTreeSet::new();
    let mut q = c.prepare(
        "SELECT seq, json_extract(fields, '$.entry') FROM proposed
         WHERE erased = 0 AND type = 'intake/draft'",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let entry: Option<String> = r.get(1)?;
        let entry: serde_json::Value =
            serde_json::from_str(entry.as_deref().unwrap_or("null")).unwrap_or_default();
        let [name, from, to] = ["name", "from", "to"].map(|field| {
            crate::handle(entry["draft"]["input"][field].as_str().unwrap_or_default())
        });
        let found_as = if from.is_empty() { name } else { from };
        if theirs.contains(&found_as) || theirs.contains(&to) {
            found.insert(r.get(0)?);
        }
    }
    Ok(found)
}

/// A line a record came in by: the record, whether it is a message, and the line's source,
/// account and id.
type Line = (i64, bool, [String; 3]);

fn lines_of(c: &Connection) -> rusqlite::Result<Vec<Line>> {
    if !has_table(c, "ingest_lines")? {
        return Ok(Vec::new());
    }
    let mut q = c.prepare(
        "SELECT o.seq, o.type = 'message', l.source, l.account, l.native
         FROM ingest_lines l JOIN observed o ON o.id = l.record WHERE o.erased = 0",
    )?;
    q.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, [r.get(2)?, r.get(3)?, r.get(4)?]))
    })?
    .collect()
}

/// Records read out of the messages that go: a document attached to one, an event in its
/// text. Each came in by a line under its message's, `<message>#<part>`. One that came
/// another way too, in someone else's message or as a file of its own, stays. So does one
/// under a line that a message that stays also holds: a mail with no id is named by its
/// place, and two files can each have one there.
fn read_out_of(lines: &[Line], records: &BTreeSet<i64>) -> BTreeSet<i64> {
    let held = |going: bool| -> BTreeSet<&[String; 3]> {
        lines
            .iter()
            .filter(|(seq, message, _)| *message && records.contains(seq) == going)
            .map(|(_, _, line)| line)
            .collect()
    };
    let going = &held(true) - &held(false);
    let (mut inside, mut apart) = (BTreeSet::new(), BTreeSet::new());
    for (seq, _, [source, account, native]) in lines.iter().filter(|(_, message, _)| !message) {
        let under = native.match_indices('#').any(|(at, _)| {
            going.contains(&[source.clone(), account.clone(), native[..at].to_owned()])
        });
        if under { &mut inside } else { &mut apart }.insert(*seq);
    }
    &inside - &apart
}

/// Observed records whose author, recipients or attendees are one of a person's handles,
/// since a message names its people by handle and not in its entity list.
fn by_handle(c: &Connection, handles: &BTreeSet<String>) -> rusqlite::Result<BTreeSet<i64>> {
    let mut found = BTreeSet::new();
    if handles.is_empty() {
        return Ok(found);
    }
    let mut q = c.prepare("SELECT seq, fields FROM observed WHERE erased = 0")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let seq: i64 = r.get(0)?;
        let fields: String = r.get(1)?;
        let Ok(fields) = serde_json::from_str::<BTreeMap<String, Value>>(&fields) else {
            continue;
        };
        let e = Event::draft("record", Time(0), Vec::new(), fields);
        if crate::author(&e).is_some_and(|a| handles.contains(&a))
            || crate::others(&e).iter().any(|h| handles.contains(h))
        {
            found.insert(seq);
        }
    }
    Ok(found)
}

/// A record's fields that are its envelope (design §10): addresses, times, ids and
/// references, not anyone's words.
const ENVELOPE: &[&str] = &[
    "account",
    "all_day",
    "amount",
    "attendees",
    "channel_id",
    "channel_name",
    "currency",
    "date",
    "edited_at",
    "end",
    "fetched_at",
    "is_from_self",
    "media_type",
    "mentions",
    "method",
    "native_id",
    "pages",
    "pending",
    "raw_ref",
    "recipients",
    "record",
    "responses",
    "seen_via",
    "sender_id",
    "sender_name",
    "sha256",
    "source",
    "source_line",
    "start",
    "thread_id",
    "untrusted_content",
    "version",
];

/// Split text into the sentences erasure looks for.
fn sentences(text: &str, into: &mut BTreeSet<String>) {
    for piece in text.split(['.', '!', '?', '\n', '\r']) {
        let piece = piece.trim();
        if piece.chars().count() >= MIN_TEXT {
            into.insert(piece.to_owned());
        }
    }
}

/// A handle that is an address or a number, not a name another person might write.
fn is_address(handle: &str) -> bool {
    handle.len() >= MIN_ID
        && (handle.contains('@') || handle.chars().filter(char::is_ascii_digit).count() >= 7)
}

/// Gather what a subject's erasure looks for, before anything is erased.
pub fn needles(db: &Db, subject: &Subject) -> Result<Needles> {
    Ok(db.read_sql(|c| gather(c, subject))?)
}

fn gather(c: &Connection, subject: &Subject) -> rusqlite::Result<Needles> {
    let mut n = Needles::default();
    let logs = records_of(c, subject)?;
    for (table, seqs) in &logs {
        let seqs = json(seqs);
        n.ids.extend(strings(
            c,
            &format!("SELECT id FROM {table} WHERE seq {IN1}"),
            &seqs,
        )?);
        // Their words: the content fields, not the envelope's addresses, times and refs,
        // which every record shares the shape of.
        let mut q = c.prepare(&format!(
            "SELECT j.key, j.value FROM {table} t, json_each(t.fields) j
             WHERE t.seq {IN1} AND j.type = 'text'"
        ))?;
        let found = q.query_map([&seqs], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in found {
            let (key, text) = row?;
            let shaped = text.trim_start().starts_with(['{', '[']);
            if !ENVELOPE.contains(&key.as_str()) && !shaped {
                sentences(&text, &mut n.text);
            }
        }
    }
    let records = json(&n.ids.iter().collect::<Vec<_>>());
    let memory = has_table(c, "memory_lines")?;
    if memory {
        n.ids.extend(
            strings(
                c,
                &format!("SELECT DISTINCT episode FROM memory_lines WHERE record {IN1}"),
                &records,
            )?
            .into_iter()
            .collect::<Vec<_>>(),
        );
    }
    match subject {
        Subject::Person(ids) => {
            let who = json(&ids.iter().map(EntityId::as_str).collect::<Vec<_>>());
            n.ids.extend(ids.iter().map(|e| e.as_str().to_owned()));
            n.ids.extend(strings(
                c,
                &format!("SELECT id FROM beliefs WHERE about {IN1}"),
                &who,
            )?);
            n.ids.extend(strings(
                c,
                &format!("SELECT id FROM forecasts WHERE subject {IN1}"),
                &who,
            )?);
            if memory {
                n.ids.extend(strings(
                    c,
                    &format!(
                        "SELECT episode FROM memory_people WHERE entity {IN1}
                         UNION SELECT episode FROM memory_lines WHERE author {IN1}"
                    ),
                    &who,
                )?);
                for text in strings(
                    c,
                    &format!(
                        "SELECT l.text FROM memory_lines l WHERE l.author {IN1}
                         UNION SELECT g.quote FROM memory_goals g WHERE g.entity {IN1}"
                    ),
                    &who,
                )? {
                    sentences(&text, &mut n.text);
                }
            }
            let mut handles = strings(
                c,
                &format!(
                    "SELECT j.value FROM entities e, json_tree(e.keys) j
                     WHERE e.id {IN1} AND j.type = 'text'"
                ),
                &who,
            )?;
            if has_table(c, "ingest_identity")? {
                handles.extend(strings(
                    c,
                    &format!("SELECT handle FROM ingest_identity WHERE entity {IN1}"),
                    &who,
                )?);
            }
            let addresses: Vec<String> = handles.into_iter().filter(|h| is_address(h)).collect();
            n.exact.extend(ids.iter().map(|e| e.as_str().to_owned()));
            n.exact
                .extend(ids.iter().map(|e| format!("entity:{}", e.as_str())));
            n.exact.extend(addresses.iter().map(|h| crate::handle(h)));
            n.text.extend(addresses);
        }
        Subject::Records(_) => {
            n.ids.extend(strings(
                c,
                &format!(
                    "SELECT b.id FROM beliefs b, json_each(b.evidence) e
                     WHERE b.erased = 0 AND e.value {IN1}"
                ),
                &records,
            )?);
        }
    }
    n.ids.retain(|id| id.len() >= MIN_ID);
    Ok(n)
}

/// What erasing `subject` will remove. Nothing is changed.
pub fn plan(db: &Db, subject: &Subject) -> Result<Plan> {
    let needles = needles(db, subject)?;
    let mut plan = db.read_sql(|c| count(c, subject, &needles))?;
    plan.snapshots = db.snapshots()?.len();
    plan.files = files_going(db, subject)?;
    plan.exports = exports::list(db)?;
    Ok(plan)
}

fn count(c: &Connection, subject: &Subject, needles: &Needles) -> rusqlite::Result<Plan> {
    let logs = records_of(c, subject)?;
    let observed = json(&logs[0].1);
    let one = |sql: &str, p: &str| -> rusqlite::Result<usize> {
        c.query_row(sql, [p], |r| r.get::<_, i64>(0))
            .map(|n| n as usize)
    };
    let mut plan = Plan {
        records: logs.iter().map(|(_, s)| s.len()).sum(),
        ..Plan::default()
    };
    let who = match subject {
        Subject::Person(ids) => json(&ids.iter().map(EntityId::as_str).collect::<Vec<_>>()),
        Subject::Records(_) => "[]".to_owned(),
    };
    plan.forecasts = match subject {
        Subject::Person(_) => one(
            &format!("SELECT count(*) FROM forecasts WHERE erased = 0 AND subject {IN1}"),
            &who,
        )?,
        Subject::Records(_) => one(
            &format!(
                "WITH gone AS (SELECT id FROM observed WHERE seq {IN1})
                 SELECT count(*) FROM forecasts WHERE erased = 0 AND (
                   json_extract(question, '$.stimulus') IN gone OR id IN (
                     SELECT forecast FROM resolutions, json_each(resolutions.cites) j
                       WHERE j.value IN gone
                     UNION SELECT forecast FROM corrections, json_each(corrections.cites) j
                       WHERE j.value IN gone))"
            ),
            &observed,
        )?,
    };
    plan.beliefs = match subject {
        Subject::Person(_) => one(
            &format!("SELECT count(DISTINCT id) FROM beliefs WHERE erased = 0 AND about {IN1}"),
            &who,
        )?,
        Subject::Records(_) => one(
            &format!(
                "SELECT count(DISTINCT b.id) FROM beliefs b, json_each(b.evidence) e
                 WHERE b.erased = 0 AND e.value IN (SELECT id FROM observed WHERE seq {IN1})"
            ),
            &observed,
        )?,
    };
    if has_table(c, "memory_episodes")? {
        let ids = json(&needles.ids);
        plan.episodes = one(
            &format!("SELECT count(*) FROM memory_episodes WHERE id {IN1}"),
            &ids,
        )?;
    }
    if has_table(c, "memory_cards")? {
        let cards = cards_using(c, subject, needles)?;
        plan.cards = cards.values().map(BTreeSet::len).sum();
        plan.rebuilt = match subject {
            Subject::Person(ids) => cards
                .keys()
                .filter(|e| !ids.iter().any(|i| i.as_str() == e.as_str()))
                .count(),
            Subject::Records(_) => cards.len(),
        };
    }
    plan.runs = c.query_row(
        &format!(
            "SELECT count(*) FROM runs WHERE replayable = 1 AND (subject IN
               (SELECT value FROM json_each(?2))
             OR EXISTS (SELECT 1 FROM observed o WHERE o.seq {IN1}
                        AND o.at < runs.as_of AND o.recorded_at <= runs.cut))"
        ),
        params![observed, who],
        |r| r.get::<_, i64>(0),
    )? as usize;
    plan.blobs = store::blobs_of(c, &observed)?.len();
    if has_table(c, "gateway_cache")? {
        plan.cached = one("SELECT count(*) FROM gateway_cache WHERE ?1 = ?1", "")?;
    }
    Ok(plan)
}

/// Card versions that used the content, by entity: the person's own, and any whose text
/// holds an erased id or a sentence.
fn cards_using(
    c: &Connection,
    subject: &Subject,
    needles: &Needles,
) -> rusqlite::Result<BTreeMap<String, BTreeSet<i64>>> {
    let matcher = Matcher::new(needles);
    let mut out: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    let own: BTreeSet<&str> = match subject {
        Subject::Person(ids) => ids.iter().map(EntityId::as_str).collect(),
        Subject::Records(_) => BTreeSet::new(),
    };
    let mut q = c.prepare("SELECT entity, version, card FROM memory_cards")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let entity: String = r.get(0)?;
        let version: i64 = r.get(1)?;
        let card: String = r.get(2)?;
        if own.contains(entity.as_str())
            || matcher.json_holds_id(&card)
            || matcher.holds_text(card.as_bytes())
        {
            out.entry(entity).or_default().insert(version);
        }
    }
    // Cards whose beliefs were drawn from what goes are rebuilt too; their versions
    // that hold none of it stay.
    let ids = json(&needles.ids);
    let built_on = strings(
        c,
        &format!(
            "SELECT DISTINCT b.about FROM beliefs b, json_tree(b.evidence) e
               WHERE e.type = 'text' AND e.atom {IN1}
             UNION SELECT DISTINCT m.about FROM memory_links l
               JOIN memory_claims m ON m.belief = l.belief
               WHERE l.record {IN1} OR l.episode {IN1}"
        ),
        &ids,
    )?;
    let carded = strings(
        c,
        "SELECT DISTINCT entity FROM memory_cards WHERE ?1 = ?1",
        "",
    )?;
    for entity in built_on.intersection(&carded) {
        out.entry(entity.clone()).or_default();
    }
    Ok(out)
}

/// Erase a subject from every copy in the data folder. Ask twice first: see
/// [`crate::confirm`].
pub fn erase(db: &Db, subject: &Subject, now: Time) -> Result<Done> {
    erase_with(db, subject, now, Wording::default())
}

/// Erase as a first wording did. For the property tests only.
#[cfg(feature = "first-wording")]
pub fn erase_as_first_worded(
    db: &Db,
    subject: &Subject,
    now: Time,
    flaws: &[FirstWording],
) -> Result<Done> {
    erase_with(
        db,
        subject,
        now,
        Wording {
            append_only: flaws.contains(&FirstWording::AppendOnly),
            delete_rows: flaws.contains(&FirstWording::DeleteRows),
            copies_remain: flaws.contains(&FirstWording::CopiesRemain),
            runs_stay_replayable: flaws.contains(&FirstWording::RunsStayReplayable),
        },
    )
}

fn erase_with(db: &Db, subject: &Subject, now: Time, w: Wording) -> Result<Done> {
    // Only a person has a file in `kinds/`.
    let kinds = matches!(subject, Subject::Person(_)).then(|| db.hold_kinds());
    let _held = db.hold_snapshots();
    let needles = needles(db, subject)?;
    let cards = db.read_sql(|c| {
        if has_table(c, "memory_cards")? {
            cards_using(c, subject, &needles)
        } else {
            Ok(BTreeMap::new())
        }
    })?;
    let files = files_going(db, subject)?;
    let mut done = Done::default();

    // 1. The store's rows, blobs and snapshots, and the library's rows.
    // What names a person in its entity list goes with the entity first.
    let mut targets: Vec<Target> = match subject {
        Subject::Person(ids) => ids.iter().cloned().map(Target::Entity).collect(),
        Subject::Records(_) => Vec::new(),
    };
    let records: BTreeSet<String> = db.read_sql(|c| {
        let mut ids = BTreeSet::new();
        for (table, seqs) in records_of(c, subject)? {
            let of = format!("SELECT id FROM {table} WHERE seq {IN1}");
            ids.extend(strings(c, &of, &json(&seqs))?);
        }
        Ok(ids)
    })?;
    if !records.is_empty() {
        let records = records.into_iter().map(EventId::new).collect();
        targets.push(Target::Records(records));
    }
    let memory_here = db.read_sql(|c| has_table(c, "memory_lines"))?;
    for target in &targets {
        if w.any() {
            #[cfg(feature = "first-wording")]
            {
                let flaws: Vec<store::FirstWording> = [
                    (w.append_only, store::FirstWording::AppendOnly),
                    (w.delete_rows, store::FirstWording::DeleteRows),
                    (w.copies_remain, store::FirstWording::CopiesRemain),
                    (
                        w.runs_stay_replayable,
                        store::FirstWording::RunsStayReplayable,
                    ),
                ]
                .into_iter()
                .filter_map(|(on, f)| on.then_some(f))
                .collect();
                add(&mut done.store, db.erase_as_first_worded(target, &flaws)?);
            }
        } else {
            match target {
                Target::Entity(who) if memory_here => {
                    let erased = Memory::open(db)?.erase(who)?;
                    add(&mut done.store, erased.store);
                    done.memory = Some(match done.memory {
                        Some(m) => memory::Erased {
                            episodes: m.episodes + erased.episodes,
                            beliefs: m.beliefs + erased.beliefs,
                            cards: m.cards + erased.cards,
                            vectors: m.vectors + erased.vectors,
                            goals: m.goals + erased.goals,
                            snapshots: m.snapshots.max(erased.snapshots),
                            store: m.store,
                        },
                        None => erased,
                    });
                }
                _ => add(&mut done.store, db.erase(target)?),
            }
        }
    }
    if w.copies_remain {
        done.exports = exports::list(db)?;
        return Ok(done);
    }

    // 2 and 3. Every other table, the library's episodes and the cache: here and in each
    // snapshot. Snapshots first, so an erasure that stops part way can be run again.
    let ids = json(&needles.ids);
    for path in db.snapshots()? {
        let mut conn = db.open_copy(&path)?;
        let tx = conn.transaction()?;
        copies(&tx, &needles, &ids, &cards)?;
        tx.commit()?;
    }
    let (swept, episodes, cached) = db.write_sql(|tx| copies(tx, &needles, &ids, &cards))?;
    done.swept = swept;
    done.episodes = episodes;
    done.cached = cached;

    // 4. The entity file, and copies in `inbox/`.
    for file in &files {
        match fs::remove_file(db.root().join(file)) {
            Ok(()) => done.files.push(file.clone()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(EraseError::Failed(format!("{file}: {e}"))),
        }
    }
    drop(kinds);

    // 5. Others' cards, rebuilt without it.
    let own: BTreeSet<&str> = match subject {
        Subject::Person(ids) => ids.iter().map(EntityId::as_str).collect(),
        Subject::Records(_) => BTreeSet::new(),
    };
    if memory_here {
        let memory = Memory::open(db)?;
        for entity in cards.keys().filter(|e| !own.contains(e.as_str())) {
            let entity = EntityId::new(entity);
            let rows = memory.rows_of(&entity, now)?;
            memory.write_card(&entity, rows, "rebuilt without erased content", now)?;
            done.rebuilt.push(entity);
        }
    }

    // 6. Read it all back.
    done.exports = exports::list(db)?;
    done.left = scan(db, &needles)?;
    Ok(done)
}

fn add(sum: &mut store::Erased, e: store::Erased) {
    sum.records += e.records;
    sum.ledger += e.ledger;
    sum.beliefs += e.beliefs;
    sum.runs += e.runs;
    sum.blobs += e.blobs;
    sum.snapshots = sum.snapshots.max(e.snapshots);
}

/// Erase the copies outside the store in one database: the library's episodes that held
/// a record, every other table's rows that hold an id, the cache, and card versions that
/// used it. Returns rows swept, episodes and cached responses.
fn copies(
    tx: &Transaction,
    needles: &Needles,
    ids: &str,
    cards: &BTreeMap<String, BTreeSet<i64>>,
) -> rusqlite::Result<(usize, usize, usize)> {
    let episodes = if has_table(tx, "memory_lines")? {
        library(tx, ids)?
    } else {
        0
    };
    if has_table(tx, "memory_cards")? {
        for (entity, versions) in cards {
            tx.execute(
                &format!("DELETE FROM memory_cards WHERE entity = ?2 AND version {IN1}"),
                params![json(versions), entity],
            )?;
        }
    }
    let cached = if has_table(tx, "gateway_cache")? {
        tx.execute("DELETE FROM gateway_cache", [])?
    } else {
        0
    };
    let swept = sweep(tx, needles)?;
    Ok((swept, episodes, cached))
}

/// The library's episodes that held one of the erased records or ids, with their lines,
/// people, search entries and vectors; and goals quoted from them.
fn library(tx: &Transaction, ids: &str) -> rusqlite::Result<usize> {
    let episodes: BTreeSet<String> = {
        let mut q = tx.prepare(&format!(
            "SELECT DISTINCT episode FROM memory_lines WHERE record {IN1}
             UNION SELECT id FROM memory_episodes WHERE id {IN1}"
        ))?;
        let found = q.query_map([ids], |r| r.get(0))?;
        found.collect::<rusqlite::Result<_>>()?
    };
    tx.execute(
        &format!("DELETE FROM memory_goals WHERE record {IN1}"),
        [ids],
    )?;
    if episodes.is_empty() {
        return Ok(0);
    }
    let eps = json(&episodes);
    let items = json(
        &episodes
            .iter()
            .map(|e| format!("episode/{e}"))
            .collect::<Vec<_>>(),
    );
    for table in ["memory_vectors", "memory_uses", "memory_search"] {
        tx.execute(&format!("DELETE FROM {table} WHERE item {IN1}"), [&items])?;
    }
    tx.execute(
        "INSERT INTO memory_search (memory_search) VALUES ('optimize')",
        [],
    )?;
    tx.execute(
        &format!("DELETE FROM memory_links WHERE episode {IN1}"),
        [&eps],
    )?;
    tx.execute(
        &format!("DELETE FROM memory_lines WHERE episode {IN1}"),
        [&eps],
    )?;
    tx.execute(
        &format!("DELETE FROM memory_people WHERE episode {IN1}"),
        [&eps],
    )?;
    tx.execute(
        &format!("DELETE FROM memory_episodes WHERE id {IN1}"),
        [&eps],
    )
}

/// Tables erasure leaves to their owners: the store's (it keeps markers), the library's
/// (it erases by person and by episode above), this crate's book, and a full-text
/// index's own tables.
fn swept_table(name: &str, virtuals: &BTreeSet<String>) -> bool {
    !(store::is_own_table(name)
        || name.starts_with("sqlite_")
        || name.starts_with("memory_")
        || name.starts_with("privacy_")
        || virtuals.contains(name)
        || virtuals.iter().any(|v| {
            name.strip_prefix(v.as_str())
                .is_some_and(|s| s.starts_with('_'))
        }))
}

/// Every table in a database: name, and whether it is virtual.
fn tables(c: &Connection) -> rusqlite::Result<Vec<(String, bool)>> {
    let mut q = c.prepare(
        "SELECT name, coalesce(sql, '') LIKE 'CREATE VIRTUAL TABLE%' FROM sqlite_schema
         WHERE type = 'table' ORDER BY name",
    )?;
    let found = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    found.collect()
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Delete, in every table erasure reaches, the rows that hold an erased id, and the rows
/// that hang off them by a foreign key. Returns how many rows went.
fn sweep(tx: &Transaction, needles: &Needles) -> rusqlite::Result<usize> {
    if needles.ids.is_empty() && needles.exact.is_empty() {
        return Ok(0);
    }
    let matcher = Matcher::new(needles);
    let all = tables(tx)?;
    let virtuals: BTreeSet<String> = all
        .iter()
        .filter(|(_, v)| *v)
        .map(|(n, _)| n.clone())
        .collect();
    let reach: Vec<String> = all
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| swept_table(n, &virtuals))
        .collect();

    let mut gone: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for table in &reach {
        let mut q = tx.prepare(&format!("SELECT rowid, * FROM {}", quoted(table)))?;
        let width = q.column_count();
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let holds = (1..width).any(|i| match r.get_ref(i) {
                Ok(ValueRef::Text(t)) => matcher.holds_id(t),
                _ => false,
            });
            if holds {
                gone.entry(table.clone()).or_default().insert(r.get(0)?);
            }
        }
    }

    // Rows that hang off those, by every foreign key, until no more are found.
    let mut keys: Vec<(String, String, Vec<(String, String)>)> = Vec::new();
    for child in &reach {
        let mut q = tx.prepare(&format!("PRAGMA foreign_key_list({})", quoted(child)))?;
        let mut by_id: BTreeMap<i64, (String, Vec<(String, String)>)> = BTreeMap::new();
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let parent: String = r.get(2)?;
            let from: String = r.get(3)?;
            let to: Option<String> = r.get(4)?;
            let e = by_id.entry(id).or_insert_with(|| (parent, Vec::new()));
            e.1.push((from, to.unwrap_or_else(|| "rowid".into())));
        }
        for (parent, cols) in by_id.into_values() {
            keys.push((child.clone(), parent, cols));
        }
    }
    loop {
        let mut more = 0;
        for (child, parent, cols) in &keys {
            let Some(parents) = gone.get(parent) else {
                continue;
            };
            let on = cols
                .iter()
                .map(|(from, to)| format!("c.{} = p.{}", quoted(from), quoted(to)))
                .collect::<Vec<_>>()
                .join(" AND ");
            let found = ints(
                tx,
                &format!(
                    "SELECT c.rowid FROM {} c JOIN {} p ON {on} WHERE p.rowid {IN1}",
                    quoted(child),
                    quoted(parent)
                ),
                &json(parents),
            )?;
            let set = gone.entry(child.clone()).or_default();
            for rowid in found {
                more += usize::from(set.insert(rowid));
            }
        }
        if more == 0 {
            break;
        }
    }
    tx.pragma_update(None, "defer_foreign_keys", "ON")?;
    let mut swept = 0;
    for (table, rowids) in &gone {
        swept += tx.execute(
            &format!("DELETE FROM {} WHERE rowid {IN1}", quoted(table)),
            [json(rowids)],
        )?;
    }
    Ok(swept)
}

/// The files a subject's erasure deletes beside the database, by their path inside the data
/// folder.
fn files_going(db: &Db, subject: &Subject) -> Result<Vec<String>> {
    let mut files = entity_files(db, subject)?;
    files.extend(inbox_copies(db, subject)?);
    Ok(files)
}

/// Copies in `inbox/` of a raw file that goes. One dropped on Sources stays there until the
/// next sweep, which would read it, and keep it, again. Any other file there is yours.
fn inbox_copies(db: &Db, subject: &Subject) -> Result<Vec<String>> {
    let size = |p: &Path| {
        p.symlink_metadata()
            .ok()
            .filter(|m| m.is_file())
            .map(|m| m.len())
    };
    let mut waiting = read_dir(&db.root().join("inbox"))?;
    waiting.retain(|p| size(p).is_some());
    if waiting.is_empty() {
        return Ok(Vec::new());
    }
    let (going, sizes) = db.read_sql(|c| {
        let going = store::blobs_of(c, &json(&records_of(c, subject)?[0].1))?;
        let sizes = format!("SELECT size FROM blobs WHERE hash {IN1}");
        let sizes = ints(c, &sizes, &json(&going))?;
        Ok((going, sizes))
    })?;
    let mut copies = Vec::new();
    for path in waiting {
        if !size(&path).is_some_and(|n| sizes.contains(&(n as i64))) {
            continue;
        }
        let bytes = fs::read(&path).map_err(|e| EraseError::Failed(format!("inbox: {e}")))?;
        if going.contains(&store::sha256_hex(&bytes)) {
            copies.push(inside(db.root(), &path));
        }
    }
    copies.sort();
    Ok(copies)
}

/// The entity files a subject's erasure deletes, by their path inside the data folder.
fn entity_files(db: &Db, subject: &Subject) -> Result<Vec<String>> {
    let Subject::Person(ids) = subject else {
        return Ok(Vec::new());
    };
    let mut names: BTreeSet<String> = BTreeSet::new();
    for id in ids {
        names.insert(format!("entity-{id}.yaml"));
        let recorded = db.read_sql(|c| {
            if !has_table(c, "intake_versions")? {
                return Ok(BTreeSet::new());
            }
            strings(
                c,
                "SELECT DISTINCT file FROM intake_versions WHERE object = ?1",
                &format!("entity:{id}"),
            )
        })?;
        names.extend(recorded);
    }
    Ok(names
        .into_iter()
        // A plain name in kinds/, and nothing else.
        .filter(|n| !n.contains(['/', '\\']) && n != ".." && n != ".")
        .map(|n| format!("kinds/{n}"))
        .filter(|p| db.root().join(p).is_file())
        .collect())
}

/// Finds erased ids and text in what a copy holds.
struct Matcher {
    /// Ids, alone and quoted as JSON strings.
    ids: BTreeSet<String>,
    /// Whole values only: [`Needles::exact`].
    exact: BTreeSet<String>,
    quoted: Option<AhoCorasick>,
    text: Option<AhoCorasick>,
}

impl Matcher {
    fn new(n: &Needles) -> Matcher {
        let quoted: Vec<String> = n
            .ids
            .iter()
            .map(|id| serde_json::to_string(id).expect("a string serializes"))
            .collect();
        let build =
            |p: Vec<&[u8]>| (!p.is_empty()).then(|| AhoCorasick::new(p).expect("needles build"));
        Matcher {
            ids: n.ids.clone(),
            exact: n.exact.clone(),
            quoted: build(quoted.iter().map(String::as_bytes).collect()),
            text: build(n.text.iter().map(String::as_bytes).collect()),
        }
    }

    /// A value that is an erased id, or JSON that holds one as a string.
    fn holds_id(&self, value: &[u8]) -> bool {
        std::str::from_utf8(value).is_ok_and(|s| self.ids.contains(s) || self.exact.contains(s))
            || self.json_holds_id_bytes(value)
    }

    fn json_holds_id(&self, value: &str) -> bool {
        self.json_holds_id_bytes(value.as_bytes())
    }

    fn json_holds_id_bytes(&self, value: &[u8]) -> bool {
        self.quoted.as_ref().is_some_and(|m| m.is_match(value))
    }

    fn holds_text(&self, value: &[u8]) -> bool {
        self.text.as_ref().is_some_and(|m| m.is_match(value))
    }
}

/// Read the whole data folder back, decrypted, for erased content: every table of the
/// database and of each snapshot, every blob, and every file in `kinds/` and `packs/`
/// and beside the database. Text is looked for everywhere. Ids are looked for outside
/// the store's own tables, where markers keep them on purpose. `inbox/` and exports are
/// yours, and not read.
pub fn scan(db: &Db, needles: &Needles) -> Result<Vec<Hit>> {
    let m = Matcher::new(needles);
    let mut hits = Vec::new();
    hits.extend(db.read_sql(|c| scan_db(c, &m, store::folder::DB_FILE))?);
    for path in db.snapshots()? {
        let conn = db.open_copy(&path)?;
        hits.extend(scan_db(&conn, &m, &inside(db.root(), &path))?);
    }
    let root = db.root();
    for entry in read_dir(&root.join(store::folder::BLOBS))? {
        if let Some(name) = entry.file_name().and_then(|n| n.to_str())
            && let Ok(Some(bytes)) = store::read_blob(root, name)
            && m.holds_text(&bytes)
        {
            hits.push(file_hit(root, &entry));
        }
    }
    let mut files = Vec::new();
    for dir in ["kinds", "packs"] {
        walk(&root.join(dir), &mut files)?;
    }
    for entry in read_dir(root)? {
        let database = entry
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(store::folder::DB_FILE));
        if entry.is_file() && !database {
            files.push(entry);
        }
    }
    for path in files {
        let Ok(bytes) = fs::read(&path) else { continue };
        if m.holds_text(&bytes) || m.json_holds_id_bytes(&bytes) {
            hits.push(file_hit(root, &path));
        }
    }
    hits.sort();
    Ok(hits)
}

fn scan_db(c: &Connection, m: &Matcher, file: &str) -> rusqlite::Result<Vec<Hit>> {
    let mut hits = Vec::new();
    let all = tables(c)?;
    let virtuals: BTreeSet<String> = all
        .iter()
        .filter(|(_, v)| *v)
        .map(|(n, _)| n.clone())
        .collect();
    for (table, is_virtual) in all {
        // Ids are looked for only where the sweep removes them.
        let ids_too = swept_table(&table, &virtuals);
        let sql = if is_virtual {
            format!("SELECT * FROM {}", quoted(&table))
        } else {
            format!("SELECT rowid, * FROM {}", quoted(&table))
        };
        let Ok(mut q) = c.prepare(&sql) else { continue };
        let width = q.column_count();
        let mut rows = q.query([])?;
        let mut count = 0;
        while let Some(r) = rows.next()? {
            let found = (0..width).any(|i| match r.get_ref(i) {
                Ok(ValueRef::Text(t) | ValueRef::Blob(t)) => {
                    m.holds_text(t) || (ids_too && m.holds_id(t))
                }
                _ => false,
            });
            count += usize::from(found);
        }
        if count > 0 {
            hits.push(Hit {
                file: file.to_owned(),
                table: Some(table),
                count,
            });
        }
    }
    Ok(hits)
}

fn inside(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn file_hit(root: &Path, path: &Path) -> Hit {
    Hit {
        file: inside(root, path),
        table: None,
        count: 1,
    }
}

fn read_dir(dir: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_dir(dir) {
        Ok(entries) => Ok(entries.filter_map(|e| e.ok().map(|e| e.path())).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(EraseError::Failed(format!("{}: {e}", dir.display()))),
    }
}

fn walk(dir: &Path, into: &mut Vec<PathBuf>) -> Result<()> {
    for path in read_dir(dir)? {
        if path.is_dir() {
            walk(&path, into)?;
        } else {
            into.push(path);
        }
    }
    Ok(())
}

/// The records a source alone brought in: purging it erases these. A record another
/// source also brought in stays.
pub fn records_of_source(db: &Db, source: &str, before: Option<Time>) -> Result<BTreeSet<EventId>> {
    Ok(db.read_sql(|c| {
        if !has_table(c, "ingest_lines")? {
            return Ok(BTreeSet::new());
        }
        let mut q = c.prepare(
            "SELECT DISTINCT l.record FROM ingest_lines l JOIN observed o ON o.id = l.record
             WHERE l.source = ?1 AND o.erased = 0 AND (?2 IS NULL OR o.at < ?2)
             AND NOT EXISTS (SELECT 1 FROM ingest_lines m
                             WHERE m.record = l.record AND m.source <> ?1)",
        )?;
        let found = q.query_map(params![source, before.map(|t| t.0)], |r| {
            r.get::<_, String>(0).map(EventId::new)
        })?;
        found.collect()
    })?)
}
