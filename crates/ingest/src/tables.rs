//! The library's own tables, beside the store's. None holds a record's content: lines
//! name the route, episodes and gaps hold ids and times, identity links hold handles.
//! `ingest_keeps` holds a raw item only between its record being planned and kept.
//! `ingest_senders` holds your overrules of a sender's automated mark, by handle.

use store::Db;

use crate::Result;

const SCHEMA: &str = "
-- Both checks of the last append time need the maximum across all sources.
CREATE INDEX IF NOT EXISTS ingest_cursors_recorded ON cursors (recorded_at);

CREATE TABLE IF NOT EXISTS ingest_lines (
    seq INTEGER PRIMARY KEY,
    record TEXT NOT NULL,
    source TEXT NOT NULL,
    account TEXT NOT NULL,
    native TEXT NOT NULL,
    UNIQUE (record, source, account, native)
) STRICT;
CREATE INDEX IF NOT EXISTS ingest_lines_native ON ingest_lines (source, account, native);

CREATE TABLE IF NOT EXISTS ingest_keeps (
    record TEXT NOT NULL,
    source TEXT NOT NULL,
    hash TEXT NOT NULL,
    path TEXT,
    bytes BLOB,
    PRIMARY KEY (record, hash)
) STRICT;
CREATE INDEX IF NOT EXISTS ingest_keeps_source ON ingest_keeps (source);

CREATE TABLE IF NOT EXISTS ingest_episodes (
    record TEXT PRIMARY KEY,
    episode TEXT NOT NULL,
    kind TEXT NOT NULL,
    at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS ingest_episodes_episode ON ingest_episodes (episode, at);

CREATE TABLE IF NOT EXISTS ingest_gaps (
    episode TEXT NOT NULL,
    item TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (episode, item)
) STRICT;

CREATE TABLE IF NOT EXISTS ingest_identity (
    handle TEXT NOT NULL,
    version INTEGER NOT NULL,
    entity TEXT,
    signals TEXT NOT NULL CHECK (json_valid(signals)),
    merge TEXT,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (handle, version)
) STRICT;
CREATE INDEX IF NOT EXISTS ingest_identity_entity ON ingest_identity (entity);

CREATE TABLE IF NOT EXISTS ingest_merges (
    id TEXT PRIMARY KEY,
    from_entity TEXT NOT NULL,
    into_entity TEXT NOT NULL,
    signals TEXT NOT NULL CHECK (json_valid(signals)),
    merged_at INTEGER NOT NULL,
    unmerged_at INTEGER
) STRICT;

-- Issue #128: your word on a sender, a machine (1) or a person (0); NULL takes it back.
CREATE TABLE IF NOT EXISTS ingest_senders (
    sender TEXT NOT NULL,
    version INTEGER NOT NULL,
    automated INTEGER CHECK (automated IN (0, 1)),
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (sender, version)
) STRICT;
";

/// Make the tables if this data folder lacks them.
pub(crate) fn make(db: &Db) -> Result<()> {
    let have: bool = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 3 FROM sqlite_schema
             WHERE name IN ('ingest_merges', 'ingest_cursors_recorded', 'ingest_senders')",
            [],
            |r| r.get(0),
        )
    })?;
    if !have {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    privacy::Book::open(db)?;
    Ok(())
}
