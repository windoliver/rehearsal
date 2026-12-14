//! Masking a credential in stored episodes (#147). A record stored before ingest masked
//! credentials reached memory with them, and an episode keeps its own copy of each
//! record's text. The one change an episode takes besides being forgotten is this: a
//! credential in a line is replaced by a marker, so the line is again its record's text,
//! which the store masks in place ([`store::Db::mask`]).
//!
//! The lines, the episode's text in the search index and its vector are rewritten, in the
//! database and the snapshots. Replaced content is overwritten (`secure_delete`) and the
//! index is merged afterwards. Beliefs and cards are a model's words, not a record's, and
//! stay as they are.
//!
//! What a credential is, and the masked text, are the caller's (`ingest::credentials`).

use std::collections::BTreeSet;
use std::path::PathBuf;

use store::Db;
use store::rusqlite::{self, Transaction, params};

use crate::episode::{index, item};
use crate::tables::LAST;
use crate::{MemoryError, Result};

/// Replace the text of each stored line by what `mask` makes of it, in the
/// `snapshots` given and then in the database, so masking that stops part way can be
/// asked for again and finish. Returns the episodes rewritten in the database; a line `mask` leaves as it is
/// is not written, and a folder memory has no tables in is left without them.
pub fn mask_lines(db: &Db, snapshots: &[PathBuf], mask: impl Fn(&str) -> String) -> Result<usize> {
    for path in snapshots {
        let mut conn = db.open_copy(path)?;
        conn.transaction()
            .and_then(|tx| {
                mask_rows(&tx, &mask)?;
                tx.commit()
            })
            .map_err(|e| MemoryError::Store(format!("{}: {e}", path.display())))?;
    }
    Ok(db.write_sql(|tx| mask_rows(tx, &mask))?)
}

/// Mask in one database, inside its transaction.
fn mask_rows(tx: &Transaction, mask: &impl Fn(&str) -> String) -> rusqlite::Result<usize> {
    if !tx.table_exists(None, LAST)? {
        return Ok(0);
    }
    let mut changed: Vec<(String, i64, String)> = Vec::new();
    {
        let mut q = tx.prepare("SELECT episode, n, text FROM memory_lines")?;
        let mut rows = q.query([])?;
        while let Some(r) = rows.next()? {
            let text: String = r.get(2)?;
            let masked = mask(&text);
            if masked != text {
                changed.push((r.get(0)?, r.get(1)?, masked));
            }
        }
    }
    let mut episodes: BTreeSet<&str> = BTreeSet::new();
    for (episode, n, text) in &changed {
        tx.execute(
            "UPDATE memory_lines SET text = ?3 WHERE episode = ?1 AND n = ?2",
            params![episode, n, text],
        )?;
        episodes.insert(episode);
    }
    for episode in &episodes {
        let lines: Vec<String> = tx
            .prepare("SELECT text FROM memory_lines WHERE episode = ?1 ORDER BY n")?
            .query_map([episode], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        index(tx, &item(episode), &lines.join("\n"))?;
    }
    if !episodes.is_empty() {
        // Merge the index, so no old segment keeps a term.
        tx.execute(
            "INSERT INTO memory_search (memory_search) VALUES ('optimize')",
            [],
        )?;
    }
    Ok(episodes.len())
}
