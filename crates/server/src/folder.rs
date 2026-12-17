//! The server's files in the data folder (design §04, "Where everything is kept"):
//! `.lock`, `server.json` and `settings.toml`. None holds content from your records, and
//! each is readable only by you.
//!
//! The lock is an exclusive operating-system lock on `.lock`, held for the server's
//! whole life. The operating system releases it when the process ends, however it ends
//! (design §06, "Starting once"; §08, Server).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const LOCK_FILE: &str = ".lock";
pub const SERVER_FILE: &str = "server.json";
pub const SETTINGS_FILE: &str = "settings.toml";

/// What a running server writes for its clients: where it is, and the token every call
/// carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerFile {
    pub port: u16,
    pub url: String,
    pub token: String,
    pub version: String,
    /// The commit the server's program was built from, as `./start` and `release/build`
    /// give it: its time, then its hash. v0.1.0 and a plain `cargo build` have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// The newest schema the server's program can read. v0.1.0 does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<u32>,
}

/// The exclusive lock on a data folder. Released when dropped, or when the process ends.
#[derive(Debug)]
pub struct FolderLock {
    _file: File,
}

impl FolderLock {
    /// Take the lock if no one holds it. `None` if another process, or another server in
    /// this one, holds it.
    pub fn try_take(root: &Path) -> io::Result<Option<FolderLock>> {
        let file = private(OpenOptions::new().read(true).write(true).create(true))
            .open(root.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(FolderLock { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e),
        }
    }
}

/// No one holds the lock on this folder. A folder that does not exist has no lock.
pub fn lock_is_free(root: &Path) -> bool {
    if !root.is_dir() {
        return true;
    }
    matches!(FolderLock::try_take(root), Ok(Some(_)))
}

/// What `server.json` says, if it is there and reads as one.
pub fn read_server_file(root: &Path) -> Option<ServerFile> {
    serde_json::from_slice(&fs::read(root.join(SERVER_FILE)).ok()?).ok()
}

/// Write `server.json`: readable only by you, and replaced whole, never half-written.
pub(crate) fn write_server_file(root: &Path, json: &serde_json::Value) -> io::Result<()> {
    write_private(&root.join(SERVER_FILE), json.to_string().as_bytes())
}

/// Remove `server.json` if it still names this token: on a clean stop.
pub(crate) fn remove_server_file_of(root: &Path, token: &str) {
    if read_server_file(root).is_some_and(|f| f.token == token) {
        let _ = fs::remove_file(root.join(SERVER_FILE));
    }
}

/// Write a file readable only by you, through a temporary file renamed into place.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|e| io::Error::other(e.to_string()))?;
    let tmp: PathBuf = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        u64::from_le_bytes(nonce)
    ));
    let written = private(OpenOptions::new().write(true).create_new(true))
        .open(&tmp)
        .and_then(|mut f| f.write_all(bytes))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

#[cfg(unix)]
fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    use std::os::unix::fs::OpenOptionsExt;
    options.mode(0o600)
}

#[cfg(not(unix))]
fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}
