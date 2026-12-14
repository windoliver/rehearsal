//! Snapshots: local copies of the database in `snapshots/`, seven kept (design §04, §15
//! "Losing the one file"). Each is a clean copy made with `VACUUM INTO`, named by the
//! time it was taken; erasure rewrites each without the erased content.

use std::fs;
use std::path::{Path, PathBuf};

use kernel::api::StoreError;
use kernel::nouns::Time;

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

impl Db {
    /// Copy the database to `snapshots/`, named by `at`, and remove the oldest beyond
    /// seven. A second snapshot at the same time is refused.
    pub fn snapshot(&self, at: Time) -> Result<PathBuf, StoreError> {
        let dir = self.root().join(folder::SNAPSHOTS);
        fs::create_dir_all(&dir).map_err(|e| StoreError(e.to_string()))?;
        let path = dir.join(format!("{}.db", at.to_string().replace(':', "-")));
        if path.exists() {
            return refuse(format!("there is already a snapshot at {at}"));
        }
        let target = path
            .to_str()
            .ok_or_else(|| StoreError("the data folder's path is not UTF-8".into()))?;
        self.lock().execute("VACUUM INTO ?1", [target]).sql()?;
        let mut kept = self.snapshots()?;
        while kept.len() > SNAPSHOTS_KEPT {
            let oldest = kept.remove(0);
            fs::remove_file(&oldest).map_err(|e| StoreError(e.to_string()))?;
        }
        Ok(path)
    }

    /// The snapshots kept, oldest first.
    pub fn snapshots(&self) -> Result<Vec<PathBuf>, StoreError> {
        let dir = self.root().join(folder::SNAPSHOTS);
        let entries = match fs::read_dir(&dir) {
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
