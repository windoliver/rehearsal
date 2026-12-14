//! Inventory and repair file exports made before scope-aware retention (#64).
//! Use today's scope even in snapshots taken before a rule changed. Never
//! interpret an ingest path as permission to delete the user's source file.

mod derived;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::{Event, Time};
use privacy::{Book, SourceScope, Verdict};
use sha2::{Digest, Sha256};
use sources::files::envelope::{METHOD, hex};
use store::rusqlite::params;
use store::{Db, folder};

use crate::stage::{first_line, message_line};
use crate::{IngestError, Result};

type Ids = BTreeSet<String>;

#[derive(Default, PartialEq)]
struct Changes {
    keep: Ids,
    erase: Ids,
    cache: i64,
}

/// A plan contains identifiers and local paths only. Never print filenames,
/// source names, addresses, messages or untrusted record ids.
#[derive(Default, PartialEq)]
pub struct Inventory {
    originals: Ids,
    copies: BTreeMap<PathBuf, Changes>,
    inbox: BTreeMap<PathBuf, String>,
    blobs: Ids,
    records: BTreeMap<String, (String, bool)>,
}

fn valid(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn error(e: impl std::fmt::Display) -> IngestError {
    IngestError::Store(e.to_string())
}

fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    let mut file = File::open(path).map_err(error)?;
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer).map_err(error)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hex(&hash.finalize()))
}

/// The hash of what a blob holds: sealed blobs are opened with the folder's key first
/// (package 6.3).
fn blob_digest(root: &Path, hash: &str) -> Result<String> {
    let bytes = store::read_blob(root, hash)?.ok_or_else(|| error("a blob is missing"))?;
    Ok(hex(&Sha256::digest(&bytes)))
}

fn original_blob(db: &Db, hash: &str, event: &Event) -> Result<bool> {
    let path = db.root().join(folder::BLOBS).join(hash);
    if !path.try_exists().map_err(error)? || !path.symlink_metadata().map_err(error)?.is_file() {
        return Ok(false);
    }
    let Some(bytes) = store::read_blob(db.root(), hash)? else {
        return Ok(false);
    };
    Ok(!serde_json::from_slice::<Event>(&bytes)
        .is_ok_and(|e| e.id == event.id && !e.fields.contains_key("raw_ref")))
}

/// Every record read from a file, as it is held.
fn records(db: &Db) -> Result<impl Iterator<Item = Event>> {
    Ok(held(db)?.filter(from_a_file))
}

fn from_a_file(e: &Event) -> bool {
    e.fields.get("method").and_then(|v| v.as_text()) == Some(METHOD)
}

/// The message an event was read out of (#131), as it is held; none for any other record.
fn message_of<'e>(
    db: &Db,
    event: &Event,
    by_id: &HashMap<&str, &'e Event>,
) -> Result<Option<&'e Event>> {
    let Some(line) = message_line(event) else {
        return Ok(None);
    };
    let ids: Vec<String> = db.read_sql(|c| {
        c.prepare(
            "SELECT l.record FROM ingest_lines l JOIN observed o ON o.id = l.record
             WHERE l.source = ?1 AND l.account = ?2 AND l.native = ?3 ORDER BY o.seq DESC",
        )?
        .query_map(params![line.source, line.account_id, line.native_id], |r| {
            r.get(0)
        })?
        .collect()
    })?;
    Ok(ids.iter().find_map(|id| by_id.get(id.as_str()).copied()))
}

/// Every record that is not erased, however it came.
fn held(db: &Db) -> Result<impl Iterator<Item = Event>> {
    let rows = db.read(
        LogId::Observed,
        &Cut {
            recorded_at: Time::LATEST,
        },
    )?;
    Ok(rows.rows.into_iter().filter_map(|row| match row {
        Row::Event(e) if !e.erased => Some(e),
        _ => None,
    }))
}

// Only files the snapshot writer names, never arbitrary databases beside them.
fn snapshot_name(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    stem.split_once('T').is_some_and(|(day, time)| {
        Time::parse(&format!("{day}T{}", time.replace('-', ":"))).is_ok()
    })
}

impl Inventory {
    /// No migrations, garbage collection or writes, even to old snapshots.
    pub fn inspect(root: &Path, is_drop: fn(&str) -> bool) -> Result<Self> {
        for dir in ["inbox", folder::BLOBS, folder::SNAPSHOTS] {
            let path = root.join(dir);
            if path.is_symlink() {
                return Err(error("expected local application directories"));
            }
        }
        let live = root.join(folder::DB_FILE);
        let db = Db::for_retention(root, &live, true).map_err(error)?;
        let scopes: BTreeMap<_, _> = Book::stored(&db)?
            .into_iter()
            .filter(|s| !s.may_keep_archive())
            .map(|s| (s.source.to_string(), s))
            .collect();
        let mut plan = Self::default();
        if scopes.is_empty() {
            return Ok(plan);
        }
        let mut copies = vec![(live, db)];
        for path in copies[0].1.snapshots()? {
            if snapshot_name(&path) && !path.is_symlink() {
                let db = Db::for_retention(root, &path, true).map_err(error)?;
                copies.push((path, db));
            }
        }
        // A file cursor survives even when every item was blocked. The
        // attachment table alone only names the first record of a batch.
        let mut candidates = Ids::new();
        for (_, db) in &copies {
            db.read_sql(|c| {
                let mut q = c.prepare(
                    "SELECT DISTINCT source,position FROM cursors WHERE position LIKE 'sha256:%@%'",
                )?;
                for row in
                    q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                {
                    let (source, pos) = row?;
                    if scopes.contains_key(&source)
                        && let Some((hash, n)) = pos[7..].split_once('@')
                        && valid(hash)
                        && n.parse::<usize>().is_ok()
                    {
                        candidates.insert(hash.into());
                    }
                }
                if c.table_exists(None, "ingest_keeps")? {
                    let mut q =
                        c.prepare("SELECT source,hash FROM ingest_keeps WHERE path IS NOT NULL AND bytes IS NULL")?;
                    for row in
                        q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                    {
                        let (source, hash) = row?;
                        if scopes.contains_key(&source) && valid(&hash) {
                            candidates.insert(hash);
                        }
                    }
                }
                // After committing a repair but before unlinking, the live
                // citation already resolves to its new individual evidence.
                // The immutable row still names the retired original.
                if c.table_exists(None, "record_evidence")? {
                    let mut q = c.prepare(
                        "SELECT DISTINCT b.hash FROM observed o
                         JOIN record_evidence r ON r.record = o.seq
                         JOIN blobs b ON b.hash = substr(json_extract(o.fields, '$.raw_ref'), 8)
                         WHERE b.erased"
                    )?;
                    for hash in q.query_map([], |r| r.get::<_, String>(0))? {
                        let hash = hash?;
                        if valid(&hash) {
                            candidates.insert(hash);
                        }
                    }
                }
                Ok(())
            })?;
        }
        for (path, db) in copies {
            plan.inspect_copy(path, &db, &mut candidates, &scopes)?;
        }
        if candidates.is_empty() {
            return Ok(plan);
        }
        for hash in &candidates {
            let path = root.join(folder::BLOBS).join(hash);
            if path.try_exists().map_err(error)? {
                if !path.symlink_metadata().map_err(error)?.is_file()
                    || blob_digest(root, hash)? != *hash
                {
                    return Err(error("a blob does not match its content address"));
                }
                plan.blobs.insert(hash.clone());
                plan.originals.insert(hash.clone());
            }
        }
        let dir = root.join("inbox");
        if dir.try_exists().map_err(error)? {
            for entry in fs::read_dir(dir).map_err(error)? {
                let entry = entry.map_err(error)?;
                if !entry.file_type().map_err(error)?.is_file()
                    || !entry.file_name().to_str().is_some_and(is_drop)
                {
                    continue;
                }
                let hash = digest(&entry.path())?;
                if candidates.contains(&hash) {
                    plan.originals.insert(hash.clone());
                    plan.inbox.insert(entry.path(), hash);
                }
            }
        }
        Ok(plan)
    }

    fn inspect_copy(
        &mut self,
        path: PathBuf,
        db: &Db,
        candidates: &mut Ids,
        scopes: &BTreeMap<String, SourceScope>,
    ) -> Result<()> {
        let mut changes = Changes::default();
        let held: Vec<Event> = held(db)?.collect();
        let by_id: HashMap<&str, &Event> = held.iter().map(|e| (e.id.as_str(), e)).collect();
        let scope_of = |e: &Event| first_line(e).and_then(|l| scopes.get(&l.source));
        for e in held.iter().filter(|e| from_a_file(e)) {
            let Some(hash) = e
                .fields
                .get("raw_ref")
                .and_then(|v| v.as_text())
                .and_then(|s| s.strip_prefix("blob://"))
                .filter(|h| valid(h))
            else {
                continue;
            };
            if !candidates.contains(hash) {
                // An interrupted export can have a committed first message
                // but no file cursor yet. Its raw_ref still identifies the
                // original. Already split evidence must survive a second run.
                if scope_of(e).is_none() || !original_blob(db, hash, e)? {
                    continue;
                }
                candidates.insert(hash.into());
            }
            // An event read out of a message follows it, as it did when it came in: it
            // names no sender to be judged by.
            let judged = message_of(db, e, &by_id)?.unwrap_or(e);
            let erase = scope_of(judged).is_some_and(|scope| scope.judge(judged) != Verdict::Read);
            let id = e.id.to_string();
            self.records.insert(id.clone(), (hash.into(), erase));
            self.originals.insert(hash.into());
            if erase {
                changes.erase.insert(id);
            } else {
                changes.keep.insert(id);
            }
        }
        let ids = serde_json::to_string(candidates).expect("hashes");
        let linked: Vec<String> = db.read_sql(|c| {
            let mut sql = String::from(
                "SELECT hash FROM blobs WHERE NOT erased AND hash IN (SELECT value FROM json_each(?1))"
            );
            if c.table_exists(None, "ingest_keeps")? {
                sql.push_str(
                    " UNION SELECT hash FROM ingest_keeps WHERE hash IN (SELECT value FROM json_each(?1))"
                );
            }
            c.prepare(&sql)?.query_map([ids], |r| r.get(0))?.collect()
        })?;
        if !changes.keep.is_empty() || !changes.erase.is_empty() || !linked.is_empty() {
            self.originals.extend(linked);
            changes.cache = db.read_sql(|c| {
                if c.table_exists(None, "gateway_cache")? {
                    c.query_row("SELECT count(*) FROM gateway_cache", [], |r| r.get(0))
                } else {
                    Ok(0)
                }
            })?;
            self.copies.insert(path, changes);
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.originals.is_empty()
    }

    pub fn report(&self) -> String {
        use std::fmt::Write;
        let snapshots = self
            .copies
            .keys()
            .filter(|p| !p.ends_with(folder::DB_FILE))
            .count();
        let cache: i64 = self.copies.values().map(|c| c.cache).sum();
        let mut out = format!(
            "originals={} inbox={} blobs={} snapshots={snapshots} cache={cache}\n",
            self.originals.len(),
            self.inbox.len(),
            self.blobs.len()
        );
        for hash in &self.originals {
            writeln!(out, "archive {hash}").unwrap();
        }
        for (id, (hash, erase)) in &self.records {
            let action = if *erase { "erase" } else { "keep evidence" };
            let safe = if valid(id) {
                id.clone()
            } else {
                hex(&Sha256::digest(id.as_bytes()))
            };
            writeln!(out, "{action} {safe} from {hash}").unwrap();
        }
        out
    }

    /// The caller holds the server folder lock throughout review and repair.
    pub fn apply(self, root: &Path, is_drop: fn(&str) -> bool) -> Result<()> {
        if self != Self::inspect(root, is_drop)? {
            return Err(error("the inventory changed, review it again"));
        }
        let live = root.join(folder::DB_FILE);
        // A retry always has the live provenance until the snapshots are safe.
        for (path, changes) in self
            .copies
            .iter()
            .filter(|(p, _)| **p != live)
            .chain(self.copies.get_key_value(&live))
        {
            let db = Db::for_retention(root, path, false).map_err(error)?;
            let mut kept = BTreeMap::new();
            for mut e in records(&db)?.filter(|e| changes.keep.contains(e.id.as_str())) {
                e.fields.remove("raw_ref");
                let bytes = serde_json::to_vec(&e).map_err(error)?;
                let hash = db.attach(&e.id, &bytes)?;
                if db.blob(&hash)?.as_deref() != Some(bytes.as_slice()) {
                    return Err(error("could not verify preserved evidence"));
                }
                kept.insert(e.id.to_string(), hash);
            }
            db.retire_archives(&self.originals, &kept, &changes.erase, derived::purge)?;
        }
        for (path, hash, blob) in self
            .inbox
            .into_iter()
            .map(|(path, hash)| (path, hash, false))
            .chain(
                self.blobs
                    .into_iter()
                    .map(|hash| (root.join(folder::BLOBS).join(&hash), hash, true)),
            )
        {
            let found = if blob {
                blob_digest(root, &hash)?
            } else {
                digest(&path)?
            };
            if !path.symlink_metadata().map_err(error)?.is_file() || found != hash {
                return Err(error("a file changed during cleanup, review again"));
            }
            fs::remove_file(path).map_err(error)?;
        }
        Ok(())
    }
}
