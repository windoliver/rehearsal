//! Masking (#147): a credential in a stored observed record is replaced by a fixed
//! marker in place, with every copy the store keeps of its text. It is erasure of part
//! of a record, the one update besides erasure the observed log allows
//! (`src/sql/0008.sql`). Ingest masks a record before it is stored; this is for records
//! stored before it did.
//!
//! The record keeps its row and its id, so everything that cites it still finds it. Its
//! text fields and content key take the masked ones; the full-text index is rewritten
//! from them and merged, so no old segment keeps a term; embeddings of the old text are
//! dropped; the entities it names are read again; and the snapshots given are masked the
//! same way. Runs whose history held the record are marked not replayable: played again,
//! they would read another text. Raw items in `blobs/` are the restricted originals, and
//! stay.
//!
//! What a credential is, and the masked text, are the caller's (`ingest::credentials`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kernel::api::StoreError;
use kernel::nouns::Event;
use rusqlite::{OptionalExtension, Transaction, params};

use crate::erase::{end_replay, list};
use crate::logs::read_events;
use crate::project::{refresh_entities, text_of};
use crate::{Db, Sql, configure, migrate, refuse};

/// What masking did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Masked {
    /// Records rewritten in the database.
    pub records: usize,
    /// Records whose masked content key another record already held: the record keeps
    /// its id and its masked text, and the one holding the key answers for the item.
    pub keys_dropped: usize,
    /// Snapshots rewritten.
    pub snapshots: usize,
}

impl Db {
    /// Replace the text of stored observed records with the masked text given: each
    /// record's fields as stored (not as read, with evidence redirected) and its content
    /// key, found by its id. A record already as given, or
    /// erased, or not stored, is left. Given in the order to apply them: of records
    /// whose masked keys are the same, the first keeps the key. The database refuses a
    /// change that is not masking. `snapshots` are rewritten first, so masking that stops
    /// part way can be asked for again and finish.
    pub fn mask(&self, masked: &[Event], snapshots: &[PathBuf]) -> Result<Masked, StoreError> {
        let mut rewritten = 0;
        if !masked.is_empty() {
            for snapshot in snapshots {
                if mask_file(snapshot, self.key(), masked)? {
                    rewritten += 1;
                }
            }
        }
        let done = self.tx(|tx| mask_rows(tx, masked))?;
        Ok(Masked {
            snapshots: rewritten,
            ..done
        })
    }
}

/// Mask in a snapshot file. True when it held anything to mask.
fn mask_file(
    path: &Path,
    key: Option<&crate::key::Key>,
    masked: &[Event],
) -> Result<bool, StoreError> {
    let mut conn = crate::cipher::open_file(path, key)?;
    if migrate::version(&conn).sql()? > migrate::SCHEMA_VERSION {
        return refuse(format!("{} was written by a newer version", path.display()));
    }
    configure(&conn).sql()?;
    migrate::up(&mut conn).sql()?;
    let tx = conn.transaction().sql()?;
    let done = mask_rows(&tx, masked)?;
    tx.commit().sql()?;
    Ok(done.records > 0)
}

/// Mask in one database, inside its transaction.
fn mask_rows(tx: &Transaction, masked: &[Event]) -> Result<Masked, StoreError> {
    let mut done = Masked::default();
    let mut named: BTreeSet<String> = BTreeSet::new();
    let mut seqs: BTreeSet<i64> = BTreeSet::new();
    for e in masked {
        let found: Option<(i64, String, Option<String>)> = tx
            .query_row(
                "SELECT seq, entities, content_key FROM observed WHERE id = ?1 AND erased = 0",
                [e.id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .sql()?;
        let Some((seq, entities, stored_key)) = found else {
            continue;
        };
        let mut key = e.content_key.clone();
        if let Some(k) = &key
            && Some(k) != stored_key.as_ref()
        {
            let held: bool = tx
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM observed WHERE content_key = ?1 AND seq <> ?2)",
                    params![k, seq],
                    |r| r.get(0),
                )
                .sql()?;
            if held {
                key = None;
            }
        }
        let fields = serde_json::to_string(&e.fields).sql()?;
        let changed = tx
            .execute(
                "UPDATE observed SET fields = ?1, content_key = ?2
                 WHERE seq = ?3 AND (fields IS NOT ?1 OR content_key IS NOT ?2)",
                params![fields, key, seq],
            )
            .sql()?;
        if changed == 0 {
            continue;
        }
        done.records += 1;
        seqs.insert(seq);
        if key.is_none() && e.content_key.is_some() {
            done.keys_dropped += 1;
        }
        // Only current records are in the index; a version replaced is not. The index
        // holds the record as it is read, with any evidence retention redirected.
        if let Some((_, read)) = read_events(tx, "observed", "seq = ?1", [seq])?.pop() {
            tx.execute(
                "UPDATE search SET text = ?1 WHERE rowid = ?2",
                params![text_of(&read), seq],
            )
            .sql()?;
        }
        tx.execute(
            "UPDATE vectors SET embedding = NULL WHERE record = ?1",
            [seq],
        )
        .sql()?;
        named.extend(serde_json::from_str::<Vec<String>>(&entities).sql()?);
    }
    if done.records > 0 {
        // Merge the index, so no old segment keeps a term.
        tx.execute("INSERT INTO search (search) VALUES ('optimize')", [])
            .sql()?;
        end_replay(tx, &list(&seqs), None)?;
        refresh_entities(tx, &named)?;
    }
    Ok(done)
}
