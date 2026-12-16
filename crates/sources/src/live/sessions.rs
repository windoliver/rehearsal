//! Coding-agent sessions as a source (issue 135, sentence 2). One source reads the
//! sessions of one project folder, the source's container, and the sessions of folders
//! inside it. Its address is the home folder the agents write their logs in:
//!
//! - Claude Code: `.claude/projects/<folder>/<session>.jsonl`. Only the folders whose
//!   names spell the project's path are opened.
//! - Codex: `.codex/sessions/YYYY/MM/DD/rollout-….jsonl`. A log names its folder on its
//!   first line, so of another project's log only that line is read.
//!
//! Each log is read by the importer of [`crate::files::session`], and a session is kept
//! only when the folder it ran in is the project folder or inside it. The cursor is the
//! latest time a log was changed, in nanoseconds, after [`CURSOR`]: the next read opens
//! only logs changed since. No log is kept whole: it holds the tool calls and their output
//! that are never imported.
//!
//! A cursor written before #274 holds the time alone. A source read then kept every
//! closing message of the agent, so it reads each log once more, and what the agent said
//! other than the question a session waits on is withdrawn.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::*;
use crate::files::session::{self, METHOD};
use crate::files::{Context, Options, enveloped};

/// What a cursor starts with since #274.
const CURSOR: &str = "2:";

impl Reader<'_> {
    pub(super) fn agent_sessions(&self, from: &Cursor) -> Result<Batch, String> {
        let home = Path::new(&self.config.address);
        let project = Path::new(&self.config.container);
        let after: u128 = from
            .position
            .strip_prefix(CURSOR)
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        let options = Options {
            me: vec![self.config.account.clone()],
            ..Options::default()
        };
        let cx = Context {
            options: &options,
            sha256: "",
            fetched_at: self.now,
        };
        let origin = Origin {
            source: from.source.to_string(),
            fetched_at: self.now,
            raw_ref: String::new(),
        };
        let mut newest = after;
        let mut events = Vec::new();
        for (path, codex) in logs(home, project) {
            // When it changed is read before what it holds: a line written meanwhile
            // makes it newer than the cursor, so it is read again next time.
            let Some(changed) = changed(&path) else {
                continue;
            };
            if changed <= after {
                continue;
            }
            if codex && !first_line_in(&path, project) {
                continue;
            }
            // A log that cannot be read now is read when it next changes.
            let Ok(bytes) = fs::read(&path) else { continue };
            let Ok((parsed, notes)) = session::read(&bytes, &cx) else {
                continue;
            };
            if !parsed
                .records
                .first()
                .is_some_and(|r| inside(&r.account_id, project))
            {
                continue;
            }
            let mut read = enveloped(parsed.records, &origin);
            session::annotate(&mut read, &notes);
            for e in &mut read {
                e.fields.remove("raw_ref");
                e.fields.insert("method".into(), Value::Text(METHOD.into()));
            }
            events.extend(read);
            newest = newest.max(changed);
        }
        Ok((events, format!("{CURSOR}{newest}")))
    }
}

/// Whether a session that ran in `folder` belongs to `project`.
fn inside(folder: &str, project: &Path) -> bool {
    !folder.is_empty() && Path::new(folder).starts_with(project)
}

/// When a file last changed, in nanoseconds since the epoch.
fn changed(path: &Path) -> Option<u128> {
    let at = fs::metadata(path).ok()?.modified().ok()?;
    Some(at.duration_since(UNIX_EPOCH).ok()?.as_nanos())
}

/// A path's letters and digits, lower case: how a Claude Code folder name and a project's
/// path are compared, whatever stands in for the slashes and dots.
fn letters(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The logs that may hold the project's sessions, and whether each is Codex's.
fn logs(home: &Path, project: &Path) -> Vec<(PathBuf, bool)> {
    let mut out = Vec::new();
    let want = letters(&project.to_string_lossy());
    if let Ok(dirs) = fs::read_dir(home.join(".claude/projects")) {
        for dir in dirs.flatten() {
            if !letters(&dir.file_name().to_string_lossy()).starts_with(&want) {
                continue;
            }
            out.extend(jsonl(&dir.path()).into_iter().map(|p| (p, false)));
        }
    }
    let mut stack = vec![(home.join(".codex/sessions"), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && depth < 4 {
                stack.push((path, depth + 1));
            } else if path.extension().is_some_and(|x| x == "jsonl") {
                out.push((path, true));
            }
        }
    }
    out.sort();
    out
}

fn jsonl(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "jsonl"))
        .collect()
}

/// Whether a Codex log's first line puts its session in the project.
fn first_line_in(path: &Path, project: &Path) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut first = String::new();
    if BufReader::new(file).read_line(&mut first).is_err() {
        return false;
    }
    serde_json::from_str::<Json>(&first)
        .ok()
        .and_then(|j| j["payload"]["cwd"].as_str().map(|cwd| inside(cwd, project)))
        .unwrap_or(false)
}
