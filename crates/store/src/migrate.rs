//! Migrations, and the checks made at open before anything is written.
//!
//! SQLite's `user_version` holds how many migrations a database has had. A database with
//! more than this binary knows was written by a newer version, and is refused.

use rusqlite::Connection;

/// Each migration, in order. A new one is appended here; none is ever edited.
const MIGRATIONS: &[&str] = &[
    include_str!("sql/0001.sql"),
    include_str!("sql/0002.sql"),
    include_str!("sql/0003.sql"),
    include_str!("sql/0004.sql"),
    include_str!("sql/0005.sql"),
    include_str!("sql/0006.sql"),
    include_str!("sql/0007.sql"),
    include_str!("sql/0008.sql"),
];

/// The schema version this binary writes and reads.
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

pub(crate) fn version(conn: &Connection) -> rusqlite::Result<u32> {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
}

/// Apply the migrations the database lacks, each in its own transaction with its
/// version.
pub(crate) fn up(conn: &mut Connection) -> rusqlite::Result<()> {
    let have = version(conn)?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(have as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// What SQLite's integrity check finds; empty when the database is sound. A check that
/// cannot run is a finding too.
pub(crate) fn integrity(conn: &Connection) -> Vec<String> {
    let found: rusqlite::Result<Vec<String>> = conn
        .prepare("PRAGMA integrity_check")
        .and_then(|mut q| q.query_map([], |r| r.get(0))?.collect());
    match found {
        Ok(lines) if lines == ["ok"] => Vec::new(),
        Ok(lines) => lines,
        Err(e) => vec![e.to_string()],
    }
}
