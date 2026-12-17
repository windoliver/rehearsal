//! `rehearsal down` (design §11): ask the server to stop over its own port, with its
//! token. Nothing is signalled by process id, name or port. A `server.json` with no lock
//! behind it is stale and is deleted.
//!
//! The lock decides. If `down` can take it, no server runs: `server.json`, if there is
//! one, is stale, and is deleted while the lock is held, so no starting server writes
//! its own meanwhile. If the lock is held, the server named in `server.json` is asked to
//! stop; if it does not answer with its token, nothing else is tried and nothing is
//! deleted.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::client;
use crate::folder::{self, FolderLock, SERVER_FILE, ServerFile};

/// What `down` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Down {
    /// The server stopped itself; its lock is free.
    Stopped { url: String },
    /// No server held the lock; the `server.json` it left was deleted.
    Stale,
    /// No server, and no file.
    NotRunning,
}

/// Why `down` did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownError {
    /// The lock is held, and `server.json` is not written yet: a server is starting.
    Starting,
    /// The lock is held, and the server `server.json` names did not stop when asked.
    NoAnswer(String),
    Io(String),
}

impl std::fmt::Display for DownError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DownError::Starting => write!(
                f,
                "a server holds the lock on this data folder and has not written server.json \
                 yet; try again in a moment. Nothing was signalled."
            ),
            DownError::NoAnswer(why) => write!(
                f,
                "the server holding the lock did not stop when asked ({why}). Nothing was \
                 signalled and nothing was deleted."
            ),
            DownError::Io(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for DownError {}

/// How long `down` waits for a server it asked to stop.
const STOP_WAIT: Duration = Duration::from_secs(30);

pub fn down(root: &Path) -> Result<Down, DownError> {
    if !root.is_dir() {
        return Ok(Down::NotRunning);
    }
    let io = |e: std::io::Error| DownError::Io(e.to_string());
    if let Some(lock) = FolderLock::try_take(root).map_err(io)? {
        let path = root.join(SERVER_FILE);
        let found = if path.exists() {
            fs::remove_file(&path).map_err(io)?;
            Down::Stale
        } else {
            Down::NotRunning
        };
        drop(lock);
        return Ok(found);
    }
    let file = folder::read_server_file(root).ok_or(DownError::Starting)?;
    stop(root, &file)?;
    Ok(Down::Stopped { url: file.url })
}

/// Ask the server `file` names to stop, and wait until it has. Never another: one that
/// starts on the folder meanwhile has a token of its own and is left running.
pub fn stop(root: &Path, file: &ServerFile) -> Result<(), DownError> {
    match client::request(file, "POST", "/shutdown", Duration::from_secs(5)) {
        Ok(reply) if reply.status == 202 => {}
        Ok(reply) => return Err(DownError::NoAnswer(format!("it answered {}", reply.status))),
        Err(e) => return Err(DownError::NoAnswer(e.to_string())),
    }
    let deadline = Instant::now() + STOP_WAIT;
    let another = || folder::read_server_file(root).is_some_and(|f| f.token != file.token);
    while !folder::lock_is_free(root) && !another() {
        if Instant::now() > deadline {
            return Err(DownError::NoAnswer(format!(
                "it was asked to stop but still holds the lock after {} s",
                STOP_WAIT.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// A rule as first worded, for the property tests of `[Server]`. Never on in the app.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// `up` trusts `server.json` and takes no folder lock.
    NoFolderLock,
    /// `down` signals the process id `server.json` records, without proving it is ours.
    DownSignalsPid,
}

/// `down` with the rules as first worded. Returns the process id it would signal. It
/// signals nothing itself: the test that calls it delivers the signal to its own
/// in-process servers.
#[cfg(feature = "first-wording")]
pub fn down_as_first_worded(root: &Path, flaws: &[FirstWording]) -> Result<Option<u32>, DownError> {
    if !flaws.contains(&FirstWording::DownSignalsPid) {
        return down(root).map(|_| None);
    }
    let path = root.join(SERVER_FILE);
    let Ok(bytes) = fs::read(&path) else {
        return Ok(None);
    };
    let pid = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("pid")?.as_u64())
        .map(|pid| pid as u32);
    let _ = fs::remove_file(&path);
    Ok(pid)
}
