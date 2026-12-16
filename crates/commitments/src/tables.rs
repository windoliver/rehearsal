//! The tables commitments keeps beside the logs. They are projections: what extraction
//! found in records, what was read of later records, and your actions, which are also in
//! the observed log.

use store::Db;

use crate::Result;

const SCHEMA: &str = "
-- One row per promise (design §08 \"One promise\"): owner, what was promised, to whom,
-- in which thread. Times are seconds since 1970.
CREATE TABLE IF NOT EXISTS commitments_items (
    id TEXT PRIMARY KEY,
    seq INTEGER NOT NULL UNIQUE,
    source TEXT NOT NULL,
    thread TEXT,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('you', 'person', 'unnamed')),
    owner TEXT NOT NULL,
    owner_entity TEXT,
    to_kind TEXT NOT NULL CHECK (to_kind IN ('you', 'person', 'unnamed')),
    to_whom TEXT NOT NULL,
    to_entity TEXT,
    what TEXT NOT NULL,
    match_key TEXT NOT NULL,
    sentence TEXT NOT NULL,
    record TEXT NOT NULL,
    unnamed_speaker INTEGER NOT NULL CHECK (unnamed_speaker IN (0, 1)),
    found_at INTEGER NOT NULL,
    listed_at INTEGER NOT NULL,
    due INTEGER,
    review_at INTEGER,
    shows_as TEXT NOT NULL CHECK (shows_as IN ('reply', 'judge')),
    confidence REAL NOT NULL,
    label TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('maybe', 'open', 'done', 'released', 'broken',
                                         'unobserved', 'dismissed', 'expired')),
    kept INTEGER CHECK (kept IN (0, 1)),
    ended_at INTEGER,
    answered TEXT CHECK (answered IN ('confirmed', 'dismissed')),
    p_kept REAL
) STRICT;
CREATE INDEX IF NOT EXISTS commitments_items_thread ON commitments_items (thread);
CREATE INDEX IF NOT EXISTS commitments_items_source ON commitments_items (source, seq);

-- Each record that states a promise. A restatement adds a row here, not an item.
CREATE TABLE IF NOT EXISTS commitments_mentions (
    item TEXT NOT NULL REFERENCES commitments_items (id),
    record TEXT NOT NULL,
    at INTEGER NOT NULL,
    sentence TEXT NOT NULL,
    confidence REAL NOT NULL,
    due INTEGER,
    PRIMARY KEY (item, record)
) STRICT;

-- What happened to an item, and the record or action that shows it: moved, done,
-- released, confirmed, dismissed, corrected, expired, broken, unobserved, and dated (a
-- date read from an ask's text).
CREATE TABLE IF NOT EXISTS commitments_marks (
    seq INTEGER PRIMARY KEY,
    item TEXT NOT NULL REFERENCES commitments_items (id),
    kind TEXT NOT NULL,
    at INTEGER NOT NULL,
    record TEXT,
    due INTEGER,
    by TEXT NOT NULL CHECK (by IN ('extraction', 'rule', 'judge', 'you', 'clock')),
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS commitments_marks_item ON commitments_marks (item, seq);

-- Each later record read for an open item, and what it showed: done, released or
-- neither. A record the judge could not read has no row.
CREATE TABLE IF NOT EXISTS commitments_readings (
    item TEXT NOT NULL REFERENCES commitments_items (id),
    record TEXT NOT NULL,
    at INTEGER NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('done', 'released', 'neither')),
    by TEXT NOT NULL CHECK (by IN ('rule', 'judge')),
    PRIMARY KEY (item, record)
) STRICT;

-- Every record extraction has read, once, and how it went.
CREATE TABLE IF NOT EXISTS commitments_records (
    record TEXT PRIMARY KEY,
    seq INTEGER NOT NULL,
    outcome TEXT NOT NULL,
    read_at INTEGER NOT NULL
) STRICT;

-- The kept-by-date forecasts committed for items, by the digest of their question.
CREATE TABLE IF NOT EXISTS commitments_forecasts (
    forecast TEXT PRIMARY KEY,
    question TEXT NOT NULL UNIQUE,
    item TEXT NOT NULL REFERENCES commitments_items (id),
    committed_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS commitments_forecasts_item ON commitments_forecasts (item);
";

/// The last table made; its presence means the rest are there.
const LAST: &str = "commitments_forecasts";

pub(crate) fn make(db: &Db) -> Result<()> {
    let have: bool = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 1 FROM sqlite_schema WHERE name = ?1",
            [LAST],
            |r| r.get(0),
        )
    })?;
    if !have {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

/// Whether this data folder has ever held commitments, without making its tables.
pub fn present(db: &Db) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 1 FROM sqlite_schema WHERE name = 'commitments_items'",
            [],
            |r| r.get(0),
        )
    })?)
}
