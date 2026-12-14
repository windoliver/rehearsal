//! Masking a credential in stored promises (#147). An item and each of its mentions quote
//! the record a promise was read from, and a record stored before ingest masked
//! credentials was quoted with them. The store masks such a record in place
//! ([`store::Db::mask`]); this does the same for the quotes, in the database and the
//! snapshots.
//!
//! The key an item is matched by holds the words of its "what", so it is made again from
//! the masked one: the promise said again in a record ingest masked finds the item. An
//! item keeps its id, its state and its forecast, which none of this text is part of.
//!
//! What a credential is, and the masked text, are the caller's (`ingest::credentials`).

use std::path::PathBuf;

use store::Db;
use store::rusqlite::{self, Transaction, params};

use crate::extract::words;
use crate::{CommitmentsError, Result};

/// Replace the text of each stored item and mention by what `mask` makes of it, in the
/// `snapshots` given and then in the database, so masking that stops part way can be
/// asked for again and finish. Returns the items rewritten in the database; a folder commitments
/// has no tables in is left without them.
pub fn mask_sentences(
    db: &Db,
    snapshots: &[PathBuf],
    mask: impl Fn(&str) -> String,
) -> Result<usize> {
    for path in snapshots {
        let mut conn = db.open_copy(path)?;
        conn.transaction()
            .and_then(|tx| {
                mask_rows(&tx, &mask)?;
                tx.commit()
            })
            .map_err(|e| CommitmentsError::Store(format!("{}: {e}", path.display())))?;
    }
    Ok(db.write_sql(|tx| mask_rows(tx, &mask))?)
}

/// Mask in one database, inside its transaction.
fn mask_rows(tx: &Transaction, mask: &impl Fn(&str) -> String) -> rusqlite::Result<usize> {
    if !tx.table_exists(None, "commitments_items")? {
        return Ok(0);
    }
    let items: Vec<(String, String, String, String)> = tx
        .prepare("SELECT id, what, match_key, sentence FROM commitments_items")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = 0;
    for (id, what, key, sentence) in items {
        let (new_what, new_sentence) = (mask(&what), mask(&sentence));
        if new_what == what && new_sentence == sentence {
            continue;
        }
        // The words are the key's last part, and hold no `|`.
        let key = match key.rsplit_once('|') {
            Some((parties, _)) => format!("{parties}|{}", words(&new_what)),
            None => key,
        };
        changed += tx.execute(
            "UPDATE commitments_items SET what = ?2, match_key = ?3, sentence = ?4 WHERE id = ?1",
            params![id, new_what, key, new_sentence],
        )?;
    }
    let mentions: Vec<(String, String, String)> = tx
        .prepare("SELECT item, record, sentence FROM commitments_mentions")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (item, record, sentence) in mentions {
        let masked = mask(&sentence);
        if masked != sentence {
            tx.execute(
                "UPDATE commitments_mentions SET sentence = ?3 WHERE item = ?1 AND record = ?2",
                params![item, record, masked],
            )?;
        }
    }
    Ok(changed)
}
