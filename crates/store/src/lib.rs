//! Where everything is kept (design §04, package 0.2): one SQLite file in a data folder,
//! with three logs kept apart. Append-only, except erasure.
//!
//! - [`Db`] opens a data folder ([`folder`]): `rehearsal.db`, `blobs/`, `snapshots/`,
//!   `inbox/`, `kinds/` and `packs/`. Opening checks that the data is not newer than this
//!   binary and runs SQLite's integrity check before anything is written, then applies
//!   the migrations it lacks.
//! - [`Db`] implements the kernel's [`Store`](kernel::api::Store): the observed, proposed
//!   and simulated logs, the ledger (forecasts, resolutions, correction rows and scores,
//!   each filed under its set-up key) and belief versions. One call writes records and
//!   their cursor in one transaction.
//! - The database itself refuses an update or a delete on a log row, except the one
//!   update erasure makes (`src/sql/0001.sql`) and, on an observed row, the one masking
//!   makes (`src/sql/0008.sql`).
//! - Relations ([`Db::put_relation`]): typed, dated links between stored entities, kept
//!   beside them and checked against the kinds stored (`src/sql/0004.sql`).
//! - The pack install record ([`Db::archive_pack`]): which packs are archived
//!   (`src/sql/0005.sql`).
//! - Projections are rebuilt from the logs: the full-text index over current records,
//!   and one typed table per kind holding each entity's state ([`Projections`]).
//! - Snapshots: local copies of the database, seven kept.
//! - Erasure ([`Db::erase`]): content goes from every copy, each row stays with a
//!   content-free marker, and runs that used the content are marked not replayable.
//! - Masking ([`Db::mask`], #147): a credential in a stored observed record is
//!   replaced by a marker in place, in every copy of its text; the row and its id stay.
//! - Encryption at rest ([`key`], package 6.3): with a key for the folder, the database
//!   and its snapshots are SQLCipher files and each blob is sealed on its own. A folder
//!   written before encryption is encrypted in place with [`encrypt_in_place`].
//!
//! Erasure is not a kernel verb and is not on `Store`. Library crates reach their own
//! tables (jobs, the schedule) through [`Db::read_sql`] and [`Db::write_sql`].

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use kernel::api::StoreError;
use rusqlite::{Connection, OpenFlags, Transaction};

pub use rusqlite;

mod cipher;
mod copies;
mod erase;
pub mod folder;
pub mod key;
mod logs;
mod mask;
mod migrate;
mod packs;
mod project;
mod relations;
mod retention;
mod runs;
mod snapshot;

pub use cipher::{Encrypted, encrypt_in_place};
pub use copies::read_blob;
#[cfg(feature = "first-wording")]
pub use erase::FirstWording;
pub use erase::{Erased, Target, blobs_of};
pub use mask::Masked;
pub use migrate::SCHEMA_VERSION;
pub use project::{Projections, kind_table};
pub use runs::RunRecord;
pub use snapshot::{Checked, SNAPSHOTS_KEPT, SnapshotsHeld};

/// One data folder, open.
pub struct Db {
    root: PathBuf,
    conn: Mutex<Connection>,
    /// The folder's key, when it is encrypted.
    key: Option<key::Key>,
    /// Keeps snapshots out of a running erasure.
    gate: snapshot::Gate,
    /// Keeps readers of `kinds/` out of an erasure that removes a file there.
    kinds: RwLock<()>,
}

/// Why a data folder did not open. Nothing was written to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// There is no database in this folder.
    Missing(PathBuf),
    /// `create` was asked for a folder that already holds a database.
    Exists(PathBuf),
    /// The data was written by a newer version of this program.
    Newer { found: u32, supported: u32 },
    /// The database fails SQLite's integrity check; what it found.
    Corrupt(Vec<String>),
    /// A file or folder could not be read or made.
    Io(String),
    /// SQLite refused something else.
    Sqlite(String),
    /// The database is encrypted and this folder's key was not found, or does not open
    /// it.
    Locked(PathBuf),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Missing(root) => {
                write!(f, "there is no Rehearsal data in {}", root.display())
            }
            OpenError::Exists(root) => {
                write!(f, "{} already holds Rehearsal data", root.display())
            }
            OpenError::Newer { found, supported } => write!(
                f,
                "this data folder was written by a newer version of Rehearsal (schema \
                 {found}; this version reads up to schema {supported}). Install the newer \
                 version to open it; nothing was changed."
            ),
            OpenError::Corrupt(found) => write!(
                f,
                "the database failed its integrity check and was not opened; nothing was \
                 written to it. Restore a snapshot from snapshots/. What the check found: {}",
                found.join("; ")
            ),
            OpenError::Io(why) => write!(f, "the data folder could not be opened: {why}"),
            OpenError::Sqlite(why) => write!(f, "the database could not be opened: {why}"),
            OpenError::Locked(root) => write!(
                f,
                "the data in {} is encrypted and its key is not in this computer's keychain. \
                 Restore the key with your recovery phrase; nothing was changed.",
                root.display()
            ),
        }
    }
}

impl std::error::Error for OpenError {}

fn sqlite_open(e: rusqlite::Error) -> OpenError {
    OpenError::Sqlite(e.to_string())
}

/// SQLite's errors, as the kernel's store error.
pub(crate) trait Sql<T> {
    fn sql(self) -> Result<T, StoreError>;
}

impl<T> Sql<T> for rusqlite::Result<T> {
    fn sql(self) -> Result<T, StoreError> {
        self.map_err(|e| StoreError(e.to_string()))
    }
}

impl<T> Sql<T> for serde_json::Result<T> {
    fn sql(self) -> Result<T, StoreError> {
        self.map_err(|e| StoreError(format!("a stored value: {e}")))
    }
}

pub(crate) fn refuse<T>(why: impl Into<String>) -> Result<T, StoreError> {
    Err(StoreError(why.into()))
}

/// The hex SHA-256 of some bytes: the name a blob of them is kept under.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    copies::hex(&Sha256::digest(bytes))
}

/// Whether a table is the store's own: made by its migrations, or a kind's projection.
/// [`Db::erase`] reaches these; package 6.3's erasure reaches every other table.
pub fn is_own_table(name: &str) -> bool {
    static OWN: std::sync::OnceLock<std::collections::BTreeSet<String>> =
        std::sync::OnceLock::new();
    let own = OWN.get_or_init(|| {
        let made = || -> rusqlite::Result<std::collections::BTreeSet<String>> {
            let mut conn = Connection::open_in_memory()?;
            migrate::up(&mut conn)?;
            let mut q = conn.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")?;
            q.query_map([], |r| r.get(0))?.collect()
        };
        made().expect("the store's migrations run in memory")
    });
    name.starts_with("kind:") || own.contains(name)
}

/// The settings every connection to a store file runs with: deleted content is
/// overwritten with zeros, so erasure leaves no text in free pages; the rollback journal
/// is deleted at each commit; foreign keys hold.
pub(crate) fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get::<_, String>(0))?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

impl Db {
    /// Make a new data folder at `root`, with its folders and an empty database.
    pub fn create(root: &Path) -> Result<Db, OpenError> {
        let path = root.join(folder::DB_FILE);
        if path.exists() {
            return Err(OpenError::Exists(root.to_path_buf()));
        }
        folder::make(root).map_err(|e| OpenError::Io(e.to_string()))?;
        let key = key::find(root).map_err(OpenError::Io)?;
        let mut conn = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(sqlite_open)?;
        if let Some(key) = &key {
            cipher::apply(&conn, key).map_err(sqlite_open)?;
        }
        configure(&conn).map_err(sqlite_open)?;
        migrate::up(&mut conn).map_err(sqlite_open)?;
        Ok(Db {
            root: root.to_path_buf(),
            conn: Mutex::new(conn),
            key,
            gate: snapshot::Gate::default(),
            kinds: RwLock::default(),
        })
    }

    /// Open the data folder at `root`. Before anything is written, it refuses data newer
    /// than this binary and a database that fails the integrity check. Then it applies
    /// the migrations the database lacks, once a copy from before them is in
    /// `snapshots/`, and makes any missing folder.
    pub fn open(root: &Path) -> Result<Db, OpenError> {
        let path = root.join(folder::DB_FILE);
        let db = Self::checked(root, &path, false)?;
        folder::make(root).map_err(|e| OpenError::Io(e.to_string()))?;
        // Blob files an interrupted erasure left behind.
        db.sweep_blobs().map_err(|e| OpenError::Io(e.0))?;
        Ok(db)
    }

    fn checked(root: &Path, path: &Path, read_only: bool) -> Result<Db, OpenError> {
        if !path.is_file() {
            return Err(OpenError::Missing(root.to_path_buf()));
        }
        let access = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        let mut conn = Connection::open_with_flags(path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .map_err(sqlite_open)?;
        let key = if cipher::is_plain(path).map_err(|e| OpenError::Io(e.to_string()))? {
            None
        } else {
            let key = key::find(root)
                .map_err(OpenError::Io)?
                .ok_or_else(|| OpenError::Locked(root.to_path_buf()))?;
            cipher::apply(&conn, &key).map_err(sqlite_open)?;
            // A wrong key reads as a file that is not a database.
            if conn
                .query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
                    r.get::<_, i64>(0)
                })
                .is_err()
            {
                return Err(OpenError::Locked(root.to_path_buf()));
            }
            Some(key)
        };
        // Reads only, until both checks pass.
        let found = migrate::version(&conn).map_err(|e| OpenError::Corrupt(vec![e.to_string()]))?;
        if found > SCHEMA_VERSION {
            return Err(OpenError::Newer {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        let problems = migrate::integrity(&conn);
        if !problems.is_empty() {
            return Err(OpenError::Corrupt(problems));
        }
        if !read_only {
            // An older version refuses the folder once it is migrated. A file with no
            // migration yet holds nothing to keep.
            if found > 0 && found < SCHEMA_VERSION {
                snapshot::before_update(&conn, root).map_err(|e| {
                    OpenError::Io(format!(
                        "this version changes how the data is kept, and a copy from before \
                         the change could not be made: {}; nothing was changed",
                        e.0
                    ))
                })?;
            }
            configure(&conn).map_err(sqlite_open)?;
            migrate::up(&mut conn).map_err(sqlite_open)?;
        }
        Ok(Db {
            root: root.to_path_buf(),
            conn: Mutex::new(conn),
            key,
            gate: snapshot::Gate::default(),
            kinds: RwLock::default(),
        })
    }

    /// Held while the files in `kinds/` are read and what they say is stored. Waits for
    /// an erasure that holds them ([`Db::hold_kinds`]). Do not take it twice on a thread.
    pub fn read_kinds(&self) -> RwLockReadGuard<'_, ()> {
        self.kinds.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hold back every reader of `kinds/` until what this returns is dropped, once those
    /// reading now have stored what they read. Forgetting a person holds them from before
    /// the person's rows go until their file is gone: one that read the file in between
    /// would store the person again.
    pub fn hold_kinds(&self) -> RwLockWriteGuard<'_, ()> {
        self.kinds.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the database is encrypted.
    pub fn encrypted(&self) -> Result<bool, StoreError> {
        Ok(self.key.is_some())
    }

    /// Open another database file of this folder, a snapshot or a copy, with the folder's
    /// key if it is encrypted. For a library crate that keeps its own rows in snapshots.
    pub fn open_copy(&self, path: &Path) -> Result<Connection, StoreError> {
        let conn = cipher::open_file(path, self.key.as_ref())?;
        configure(&conn).sql()?;
        Ok(conn)
    }

    pub(crate) fn key(&self) -> Option<&key::Key> {
        self.key.as_ref()
    }

    /// The data folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The database file in it.
    pub fn db_path(&self) -> PathBuf {
        self.root.join(folder::DB_FILE)
    }

    /// The schema version the database is at.
    pub fn schema_version(&self) -> Result<u32, StoreError> {
        migrate::version(&self.lock()).sql()
    }

    /// Read with SQL, for a library crate's own tables. A log row cannot be changed this
    /// way either: the database refuses it.
    pub fn read_sql<T>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, StoreError> {
        f(&self.lock()).sql()
    }

    /// Write with SQL in one transaction, for a library crate's own tables.
    pub fn write_sql<T>(
        &self,
        f: impl FnOnce(&Transaction) -> rusqlite::Result<T>,
    ) -> Result<T, StoreError> {
        self.tx(|tx| f(tx).sql())
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Run `f` in one immediate transaction: all of it commits, or none of it.
    pub(crate) fn tx<T>(
        &self,
        f: impl FnOnce(&Transaction) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut conn = self.lock();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .sql()?;
        let out = f(&tx)?;
        tx.commit().sql()?;
        Ok(out)
    }
}
