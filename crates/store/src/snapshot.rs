//! Snapshots: local copies of the database in `snapshots/`, seven kept (design §04, §15
//! "Losing the one file"). Each is a clean copy made with `VACUUM INTO`, named by the
//! time it was taken; erasure rewrites each without the erased content. No snapshot is
//! taken while an erasure runs ([`Db::hold_snapshots`]). One more is taken at open, before
//! a newer version changes the schema ([`before_update`]).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use kernel::api::StoreError;
use kernel::nouns::Time;
use rusqlite::Connection;

use crate::{Db, Sql, folder, migrate, refuse};

/// How many snapshots are kept. An eighth removes the oldest.
pub const SNAPSHOTS_KEPT: usize = 7;

/// The snapshots kept, by whether they can be rewritten.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// Oldest first.
    pub sound: Vec<PathBuf>,
    /// Damaged, written by a newer version, or not ours to write, and why.
    pub unusable: Vec<(PathBuf, String)>,
}

/// Keeps snapshots and erasures apart. A snapshot is taken with the counts locked, and
/// only when no hold is out.
#[derive(Default)]
pub(crate) struct Gate {
    counts: Mutex<Counts>,
    released: Condvar,
}

#[derive(Default)]
struct Counts {
    holds: usize,
    /// Snapshots asked for that wait for the holds to end.
    waiting: usize,
}

impl Gate {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        self.counts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// While this lives, no snapshot is taken: [`Db::hold_snapshots`].
#[must_use = "snapshots are held back only while this lives"]
pub struct SnapshotsHeld<'a>(&'a Gate);

impl Drop for SnapshotsHeld<'_> {
    fn drop(&mut self) {
        self.0.counts().holds -= 1;
        self.0.released.notify_all();
    }
}

impl Db {
    /// Hold snapshots back until what this returns is dropped. One being taken is
    /// finished first; one asked for meanwhile waits, then copies the database as it is
    /// by then. An erasure holds them from before it lists the snapshots until the
    /// database holds none of what goes: one taken in between would keep it.
    ///
    /// Holds nest. A thread with a hold must not take a snapshot: it would wait for
    /// itself.
    pub fn hold_snapshots(&self) -> SnapshotsHeld<'_> {
        self.gate.counts().holds += 1;
        SnapshotsHeld(&self.gate)
    }

    /// Whether a snapshot was asked for and waits for a hold to end.
    pub fn snapshot_waits(&self) -> bool {
        let counts = self.gate.counts();
        counts.holds > 0 && counts.waiting > 0
    }

    /// Copy the database to `snapshots/`, named by `at`, and remove the oldest beyond
    /// seven. Waits for an erasure that is running to end. A second snapshot at the same
    /// time is refused.
    pub fn snapshot(&self, at: Time) -> Result<PathBuf, StoreError> {
        // Kept locked to the end, so no hold starts on a snapshot half written.
        let mut counts = self.gate.counts();
        while counts.holds > 0 {
            counts.waiting += 1;
            counts = self
                .gate
                .released
                .wait(counts)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            counts.waiting -= 1;
        }
        copy(&self.lock(), self.root(), at, "")
    }

    /// The snapshots kept, oldest first.
    pub fn snapshots(&self) -> Result<Vec<PathBuf>, StoreError> {
        kept(self.root())
    }

    /// The snapshots kept, each opened and checked as the database is at start. For work
    /// nobody asked for, which a file that a crash left half written must not stop.
    pub fn check_snapshots(&self) -> Result<Checked, StoreError> {
        let mut checked = Checked::default();
        for path in self.snapshots()? {
            match self.check_snapshot(&path) {
                Ok(()) => checked.sound.push(path),
                Err(e) => checked.unusable.push((path, e.0)),
            }
        }
        Ok(checked)
    }

    fn check_snapshot(&self, path: &Path) -> Result<(), StoreError> {
        let conn = self.open_copy(path)?;
        let problems = migrate::integrity(&conn);
        if !problems.is_empty() {
            return refuse(problems.join("; "));
        }
        let version = migrate::version(&conn).sql()?;
        if version > migrate::SCHEMA_VERSION {
            return refuse("it was written by a newer version");
        }
        // A write of what is there, taken back: a file that may only be read refuses it.
        conn.execute_batch(&format!("BEGIN; PRAGMA user_version = {version}; ROLLBACK"))
            .sql()
    }
}

/// Copy the database as it is, before a newer version changes its schema: the version that
/// wrote it can still open the copy.
pub(crate) fn before_update(conn: &Connection, root: &Path) -> Result<PathBuf, StoreError> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    copy(conn, root, Time(secs), "-before-update")
}

fn copy(conn: &Connection, root: &Path, at: Time, why: &str) -> Result<PathBuf, StoreError> {
    let dir = root.join(folder::SNAPSHOTS);
    fs::create_dir_all(&dir).map_err(|e| StoreError(e.to_string()))?;
    let path = dir.join(format!("{}{why}.db", at.to_string().replace(':', "-")));
    if path.exists() {
        return refuse(format!("there is already a snapshot at {at}"));
    }
    let target = path
        .to_str()
        .ok_or_else(|| StoreError("the data folder's path is not UTF-8".into()))?;
    conn.execute("VACUUM INTO ?1", [target]).sql()?;
    let mut kept = kept(root)?;
    while kept.len() > SNAPSHOTS_KEPT {
        let oldest = kept.remove(0);
        fs::remove_file(&oldest).map_err(|e| StoreError(e.to_string()))?;
    }
    Ok(path)
}

/// The snapshots in the folder at `root`, oldest first: each name starts with its time.
fn kept(root: &Path) -> Result<Vec<PathBuf>, StoreError> {
    let entries = match fs::read_dir(root.join(folder::SNAPSHOTS)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(StoreError(e.to_string())),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.map_err(|e| StoreError(e.to_string()))?.path();
        if path.extension().is_some_and(|x| x == "db") {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}
