//! The library's own tables, beside the store's. Belief versions are not here: they go in
//! the kernel's belief log. A row here that belongs to a belief version (a claim, a step,
//! a change) is written first and counts only once the version it names is in the log, so
//! a crash between the two leaves nothing half done.
//!
//! These tables hold content (episode lines, claims, cards, goals, the search index,
//! vectors, and your edits of your own card); [`crate::forget`] erases a person's from
//! each of them.

use store::Db;

use crate::Result;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS memory_episodes (
    id TEXT PRIMARY KEY CHECK (id <> ''),
    thread TEXT NOT NULL,
    importance REAL NOT NULL CHECK (importance >= 0 AND importance <= 1),
    started_at INTEGER NOT NULL,
    ended_at INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS memory_episodes_recorded ON memory_episodes (recorded_at);

CREATE TABLE IF NOT EXISTS memory_people (
    episode TEXT NOT NULL REFERENCES memory_episodes (id),
    entity TEXT NOT NULL,
    n INTEGER NOT NULL,
    PRIMARY KEY (episode, entity)
) STRICT;
CREATE INDEX IF NOT EXISTS memory_people_entity ON memory_people (entity);

CREATE TABLE IF NOT EXISTS memory_lines (
    episode TEXT NOT NULL REFERENCES memory_episodes (id),
    n INTEGER NOT NULL,
    record TEXT NOT NULL,
    source TEXT NOT NULL,
    at INTEGER NOT NULL,
    author TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (episode, n)
) STRICT;
CREATE INDEX IF NOT EXISTS memory_lines_record ON memory_lines (record);

CREATE TABLE IF NOT EXISTS memory_vectors (
    item TEXT NOT NULL,
    model TEXT NOT NULL,
    dims INTEGER NOT NULL,
    embedding BLOB NOT NULL,
    PRIMARY KEY (item, model)
) STRICT;

CREATE TABLE IF NOT EXISTS memory_uses (
    item TEXT NOT NULL,
    at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS memory_uses_item ON memory_uses (item, at);

CREATE TABLE IF NOT EXISTS memory_claims (
    belief TEXT PRIMARY KEY,
    about TEXT NOT NULL,
    situation TEXT NOT NULL,
    behaviour TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('inferred', 'stated')),
    label TEXT CHECK (label IS NULL OR json_valid(label)),
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS memory_claims_about ON memory_claims (about);

CREATE TABLE IF NOT EXISTS memory_links (
    belief TEXT NOT NULL,
    record TEXT NOT NULL,
    episode TEXT NOT NULL,
    at INTEGER NOT NULL,
    against INTEGER NOT NULL CHECK (against IN (0, 1)),
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (belief, record, against)
) STRICT;
CREATE INDEX IF NOT EXISTS memory_links_episode ON memory_links (episode);

CREATE TABLE IF NOT EXISTS memory_outcomes (
    belief TEXT NOT NULL,
    row TEXT NOT NULL,
    forecast TEXT NOT NULL,
    record TEXT NOT NULL,
    thread TEXT NOT NULL,
    at INTEGER NOT NULL,
    observed REAL NOT NULL,
    stated REAL NOT NULL,
    situation TEXT NOT NULL CHECK (json_valid(situation)),
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (belief, row)
) STRICT;

CREATE TABLE IF NOT EXISTS memory_steps (
    belief TEXT NOT NULL,
    evidence TEXT NOT NULL,
    version INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('step', 'compensate', 'explained')),
    record TEXT NOT NULL,
    thread TEXT NOT NULL,
    at INTEGER NOT NULL,
    row TEXT NOT NULL,
    delta REAL NOT NULL,
    observed REAL,
    stated REAL,
    reverses TEXT,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (belief, evidence)
) STRICT;

CREATE TABLE IF NOT EXISTS memory_changes (
    belief TEXT NOT NULL,
    version INTEGER NOT NULL,
    why TEXT NOT NULL,
    closed TEXT,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (belief, version)
) STRICT;

CREATE TABLE IF NOT EXISTS memory_citations (
    forecast TEXT NOT NULL,
    belief TEXT NOT NULL,
    expects TEXT NOT NULL,
    record TEXT NOT NULL,
    thread TEXT NOT NULL,
    at INTEGER NOT NULL,
    situation TEXT NOT NULL CHECK (json_valid(situation)),
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (forecast, belief)
) STRICT;

CREATE TABLE IF NOT EXISTS memory_cards (
    entity TEXT NOT NULL,
    version INTEGER NOT NULL,
    card TEXT NOT NULL CHECK (json_valid(card)),
    reason TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (entity, version)
) STRICT;

CREATE TABLE IF NOT EXISTS memory_goals (
    entity TEXT NOT NULL,
    goal TEXT NOT NULL,
    quote TEXT NOT NULL,
    record TEXT NOT NULL,
    said_at INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (entity, record, quote)
) STRICT;

CREATE TABLE IF NOT EXISTS memory_proposals (
    id TEXT PRIMARY KEY,
    entity TEXT NOT NULL,
    base INTEGER NOT NULL,
    edit TEXT NOT NULL CHECK (json_valid(edit)),
    reason TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'proposed' CHECK (state IN ('proposed')),
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS memory_proposals_entity ON memory_proposals (entity);

CREATE TABLE IF NOT EXISTS memory_flags (
    entity TEXT NOT NULL,
    live_version INTEGER,
    differences TEXT NOT NULL CHECK (json_valid(differences)),
    rebuilt TEXT NOT NULL CHECK (json_valid(rebuilt)),
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS memory_flags_entity ON memory_flags (entity);

CREATE TABLE IF NOT EXISTS memory_state (
    key TEXT PRIMARY KEY,
    value INTEGER NOT NULL
) STRICT;

CREATE VIRTUAL TABLE IF NOT EXISTS memory_search USING fts5 (item UNINDEXED, text);
INSERT INTO memory_search (memory_search, rank) VALUES ('secure-delete', 1);
";

/// Your edits of your own card ([`crate::voice`]), made after the tables above: a folder
/// made before it gains it on open. `text` is null for a line you removed.
const VOICE: &str = "
CREATE TABLE IF NOT EXISTS memory_voice_edits (
    n INTEGER PRIMARY KEY,
    line TEXT NOT NULL CHECK (line <> ''),
    reader TEXT,
    text TEXT,
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS memory_voice_edits_reader ON memory_voice_edits (reader);
";

/// The last table made, so its presence means all are.
pub(crate) const LAST: &str = "memory_search";

/// The table of your card's edits.
pub(crate) const VOICE_EDITS: &str = "memory_voice_edits";

/// Make the tables if this data folder lacks them.
pub(crate) fn make(db: &Db) -> Result<()> {
    let have: (bool, bool) = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) FILTER (WHERE name = ?1) = 1, count(*) FILTER (WHERE name = ?2) = 1
             FROM sqlite_schema WHERE name IN (?1, ?2)",
            [LAST, VOICE_EDITS],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    })?;
    match have {
        (true, true) => {}
        (true, false) => db.write_sql(|tx| tx.execute_batch(VOICE))?,
        (false, _) => db.write_sql(|tx| tx.execute_batch(&format!("{SCHEMA}{VOICE}")))?,
    }
    Ok(())
}
