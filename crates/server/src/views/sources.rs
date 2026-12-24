//! Sources (design §09; package 2.4, sentence 4): each source's status, scope and
//! never-read list, last sync, and a mark on a source that has gone stale. "Sync now"
//! and the place to drop a file are on the screen; they call `POST /sync` and
//! `POST /drop`.
//!
//! Automated senders (issue #128, sentence 3): how many records were marked as a
//! machine's, by sender and why, and your word on a sender either way, which the screen
//! changes with `POST /senders`.
//!
//! A source is stale when nothing new has reached it in [`STALE_AFTER`]: how far it has
//! been read, its watermark, lags the clock (§08 "Source": nothing new in its expected
//! period). While it lags, a silence it could have carried is not settled.

use std::path::Path;

use kernel::nouns::{SourceId, Span, Time};
use privacy::{Book, On, SourceScope};
use serde::Serialize;
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use super::format;
use super::{Figure, Panel, Part, SettingLine, StateBadge, Words, setting_lines};

/// The period after which a source with nothing new is marked stale. Every source has
/// this one period until connectors (package 6.1) bring their own.
pub const STALE_AFTER: Span = Span(5 * 86_400);

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SourcesView {
    pub screen: &'static str,
    pub settings: Vec<SettingLine>,
    pub panels: Panels,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Panels {
    pub sources: Panel<SourceList>,
    pub automated: Panel<AutomatedSenders>,
    pub inbox: Panel<Inbox>,
    pub home: Panel<DataHome>,
    pub never: Panel<NeverRead>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRow {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    pub how: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how_note: Option<String>,
    pub scope: String,
    pub records: String,
    /// How many of its records had a credential masked at ingest (#129), never what it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub records_note: Option<String>,
    pub last_sync: String,
    pub state: StateBadge,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state_note: Option<Words>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SourceList {
    pub rows: Vec<SourceRow>,
    /// Why the records suggest no person. The route fills it in: it is World's count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub once: Option<&'static str>,
    /// How many people the records suggest that you have neither added nor ignored. This is
    /// World's count too.
    pub people: usize,
    pub footnote: String,
}

/// Records a machine sent (issue #128): each sender with a record marked automated, or
/// that you overruled, most records read as automated first.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AutomatedSenders {
    pub rows: Vec<SenderRow>,
    /// "53 records from 4 senders are read as automated."
    pub summary: String,
    pub footnote: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SenderRow {
    pub sender: String,
    /// The records from this sender.
    pub records: String,
    /// Why they are read as a machine's, or your word on the sender.
    pub why: String,
    /// How its records are read now: `automated` or `person`.
    pub reads_as: &'static str,
    /// You overruled the marks; undoing it lets them stand.
    pub yours: bool,
}

pub const AUTOMATED_FOOTNOTE: &str = "Marked records are kept and can be cited. Promise finding, person suggestions and reply forecasts skip them.";

fn automated(db: &Db) -> Result<AutomatedSenders, String> {
    let senders = ingest::Senders::open(db)
        .and_then(|s| s.list())
        .map_err(|e| e.to_string())?;
    let (records, machines) = senders
        .iter()
        .filter(|s| s.automated() > 0)
        .fold((0, 0), |(r, m), s| (r + s.automated(), m + 1));
    let plural = |n: usize, one: &str, many: &str| {
        format!("{} {}", format::count(n), if n == 1 { one } else { many })
    };
    let rows = senders
        .into_iter()
        .map(|s| {
            let marked = s.why.join(" · ");
            let (why, reads_as) = match s.overrule {
                Some(true) => ("you said it is a machine".to_owned(), "automated"),
                Some(false) if marked.is_empty() => {
                    ("you said it is a person".to_owned(), "person")
                }
                Some(false) => (
                    format!("you said it is a person · marked for {marked}"),
                    "person",
                ),
                None => (marked, "automated"),
            };
            SenderRow {
                records: format::count(s.records),
                why,
                reads_as,
                yours: s.overrule.is_some(),
                sender: s.sender,
            }
        })
        .collect();
    Ok(AutomatedSenders {
        rows,
        summary: format!(
            "{} from {} {} read as automated",
            plural(records, "record", "records"),
            plural(machines, "sender", "senders"),
            if records == 1 { "is" } else { "are" }
        ),
        footnote: AUTOMATED_FOOTNOTE.into(),
    })
}

/// Inbox receipts (package 6.2): each item, what it was taken to be, where it was routed,
/// what was stored, and what it waits for from you.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Inbox {
    pub items: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DataHome {
    pub figures: Vec<Figure>,
    pub deletes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NeverRead {
    pub items: Vec<String>,
}

pub const FOOTNOTE: &str =
    "While a source is stale or signed out, a silence it could have carried is not settled.";

/// What the store knows of one source.
struct Seen {
    records: usize,
    /// Records with a credential masked.
    masked: usize,
    methods: Vec<String>,
    watermark: Option<Time>,
    last_sync: Option<Time>,
    last_failed: bool,
}

fn seen(db: &Db, source: &SourceId) -> Result<Seen, String> {
    let s = source.as_str();
    db.read_sql(|c| {
        let records: i64 = c.query_row(
            "SELECT count(DISTINCT l.record) FROM ingest_lines l
             WHERE l.source = ?1 AND EXISTS (SELECT 1 FROM observed o WHERE o.id = l.record)",
            [s],
            |r| r.get(0),
        )?;
        let masked: i64 = c.query_row(
            &format!(
                "SELECT count(DISTINCT l.record) FROM ingest_lines l
                 JOIN observed o ON o.id = l.record
                 WHERE l.source = ?1 AND json_extract(o.fields, '$.{}') > 0",
                ingest::credentials::FIELD
            ),
            [s],
            |r| r.get(0),
        )?;
        let mut q = c.prepare(
            "SELECT DISTINCT json_extract(o.fields, '$.method') FROM ingest_lines l
             JOIN observed o ON o.id = l.record WHERE l.source = ?1",
        )?;
        let methods: Vec<String> = q
            .query_map([s], |r| r.get::<_, Option<String>>(0))?
            .filter_map(|m| m.transpose())
            .collect::<Result<_, _>>()?;
        let watermark: Option<i64> = c
            .query_row(
                "SELECT watermark FROM watermarks WHERE source = ?1",
                [s],
                |r| r.get(0),
            )
            .optional()?;
        let last: Option<(i64, Option<String>)> = c
            .query_row(
                "SELECT j.last_run_at, (SELECT state FROM job_seeds WHERE job = j.id LIMIT 1)
                 FROM jobs j WHERE j.subject = ?1 AND j.last_run_at IS NOT NULL
                 ORDER BY j.last_run_at DESC, j.created_at DESC LIMIT 1",
                params![format!("sync:{s}")],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(Seen {
            records: usize::try_from(records).unwrap_or(0),
            masked: usize::try_from(masked).unwrap_or(0),
            methods,
            watermark: watermark.map(Time).filter(|t| *t != Time::EARLIEST),
            last_sync: last.as_ref().map(|(t, _)| Time(*t)),
            last_failed: last.is_some_and(|(_, seed)| seed.as_deref() == Some("failed")),
        })
    })
    .map_err(|e| e.0)
}

/// The sources that are on and whose watermark lags the clock by more than
/// [`STALE_AFTER`], by name.
pub fn stale(db: &Db, now: Time) -> Result<Vec<String>, String> {
    // The Ledger needs only enabled sources and their watermarks. Avoid
    // scanning the records, parsing their fields or reading sync jobs here.
    Book::open(db).map_err(|e| e.0)?;
    db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT w.source FROM watermarks w
             JOIN privacy_sources p ON p.source = w.source
             WHERE p.enabled AND w.watermark <> ?1 AND w.watermark < ?2
             ORDER BY w.source",
        )?;
        q.query_map([Time::EARLIEST.0, now.0 - STALE_AFTER.0], |r| r.get(0))?
            .collect()
    })
    .map_err(|e| e.0)
}

/// The sources that only an agent reads for the app, by name, and when each last was: its
/// newest record was handed in, and no connection to it is set up here. The app's own sync
/// brings in nothing new from these.
pub(crate) fn handed_in(db: &Db) -> Result<Vec<(SourceId, Option<Time>)>, String> {
    Book::open(db).map_err(|e| e.0)?;
    let rows: Vec<(String, Option<i64>)> = db
        .read_sql(|c| {
            if !c.table_exists(None, "ingest_lines")? {
                return Ok(Vec::new());
            }
            // `+` reads the lines from the newest back, and stops at the first of the source.
            c.prepare(
                "SELECT p.source,
                        (SELECT max(last_run_at) FROM jobs WHERE subject = 'sync:' || p.source)
                 FROM privacy_sources p WHERE p.enabled AND ?1 = (
                     SELECT json_extract(o.fields, '$.method') FROM ingest_lines l
                     JOIN observed o ON o.id = l.record WHERE +l.source = p.source
                     ORDER BY l.seq DESC LIMIT 1)
                 ORDER BY p.source",
            )?
            .query_map([ingest::handoff::METHOD], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
        })
        .map_err(|e| e.0)?;
    let mut out = Vec::new();
    for (name, last) in rows {
        let id = SourceId::new(name);
        if !crate::live::configured(db.root(), &id).map_err(|e| e.to_string())? {
            out.push((id, last.map(Time)));
        }
    }
    Ok(out)
}

fn scope_text(scope: &SourceScope) -> String {
    if scope.allow.iter().any(|r| r.on == On::All) {
        return "everyone in it".into();
    }
    let people = scope.allow.iter().filter(|r| r.on == On::Person).count();
    let channels = scope.allow.iter().filter(|r| r.on == On::Channel).count();
    let mut parts = Vec::new();
    if people > 0 {
        parts.push(format!(
            "{people} {}",
            if people == 1 { "person" } else { "people" }
        ));
    }
    if channels > 0 {
        parts.push(format!(
            "{channels} {}",
            if channels == 1 { "channel" } else { "channels" }
        ));
    }
    if parts.is_empty() {
        "nothing allowed yet".into()
    } else {
        parts.join(", ")
    }
}

fn how(methods: &[String]) -> (String, Option<String>) {
    let file = methods.iter().any(|m| m == "export");
    let agent = methods.iter().any(|m| m == "agent");
    match (file, agent) {
        (true, true) => (
            "Files you added and a coding agent's hand-off".into(),
            Some("read-only".into()),
        ),
        (true, false) => (
            "Export files you added".into(),
            Some("rehearsal add, or dropped here".into()),
        ),
        (false, true) => (
            "Handed in by a coding agent".into(),
            Some("no token stored here".into()),
        ),
        // A pasted link, a coding session's log, and a note or a live connector read
        // through `sources::live`.
        (false, false) if methods.iter().any(|m| m == "upload") => (
            "A public link you supplied".into(),
            Some("fetched once".into()),
        ),
        (false, false) if methods.iter().any(|m| m == "session_log") => (
            "A coding agent's session log".into(),
            Some("read-only".into()),
        ),
        (false, false) if !methods.is_empty() => (
            "A read-only connection".into(),
            Some("reads, never sends".into()),
        ),
        (false, false) => ("Nothing read yet".into(), None),
    }
}

fn row(db: &Db, scope: &SourceScope, now: Time) -> Result<SourceRow, String> {
    let s = seen(db, &scope.source)?;
    let mut area = Vec::new();
    if scope.marks.work {
        area.push("work");
    }
    if scope.marks.sensitive {
        area.push("sensitive");
    }
    let (how, how_note) = how(&s.methods);
    let badge = |text: &str, tone| StateBadge {
        text: text.into(),
        tone,
    };
    let (state, state_note) = if !scope.enabled {
        (
            badge("Off", "neutral"),
            Some(Words::from(if scope.marks.work {
                format!(
                    "work source · on with rehearsal scope enable {}",
                    scope.source
                )
            } else {
                format!("on with rehearsal scope enable {}", scope.source)
            })),
        )
    } else if s.last_failed {
        (
            badge("Sync failed", "serious"),
            Some("the last sync failed · rehearsal sync says why".into()),
        )
    } else {
        match s.watermark {
            None if s.records > 0 => (
                badge("Imported", "neutral"),
                Some("No coverage date. Missing replies stay unconfirmed.".into()),
            ),
            None => (badge("Not read yet", "neutral"), None),
            Some(w) if now.since(w) > STALE_AFTER => (
                badge("Stale", "warn"),
                Some(Words::Parts(vec![
                    "nothing new since ".into(),
                    Part::At { at: w },
                    " · re-export to refresh".into(),
                ])),
            ),
            Some(_) => (badge("Synced", "good"), None),
        }
    };
    let mut row = SourceRow {
        name: scope.source.to_string(),
        area: (!area.is_empty()).then(|| area.join(" · ")),
        how,
        how_note,
        scope: scope_text(scope),
        records: format::count(s.records),
        records_note: (s.masked > 0)
            .then(|| format!("{} with a credential masked", format::count(s.masked))),
        last_sync: s
            .last_sync
            .map(|t| format::ago(t, now))
            .unwrap_or_else(|| "never".into()),
        state,
        state_note,
    };
    crate::live::describe(db.root(), scope, now, &mut row)?;
    Ok(row)
}

fn never(scopes: &[SourceScope]) -> NeverRead {
    let mut items = Vec::new();
    for scope in scopes {
        for rule in &scope.block {
            items.push(match rule.on {
                On::All => format!("all of {}", scope.source),
                _ => format!("{rule} on {}", scope.source),
            });
        }
        if scope.marks.sensitive {
            items.push(format!("{} by hand-off: sensitive", scope.source));
        }
        if scope.marks.work && !scope.enabled {
            items.push(if scope.marks.sensitive {
                format!("{} is a work source and is off", scope.source)
            } else {
                format!("{}: a work source, off until you enable it", scope.source)
            });
        }
    }
    // Attachments are read by type: PDF, calendar, CSV and OFX on; images off (§08).
    items.push("image attachments".into());
    NeverRead { items }
}

fn size_of(path: &Path) -> u64 {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => m.len(),
        Ok(m) if m.is_dir() => std::fs::read_dir(path)
            .map(|entries| entries.flatten().map(|e| size_of(&e.path())).sum())
            .unwrap_or(0),
        _ => 0,
    }
}

fn files_in(path: &Path) -> usize {
    std::fs::read_dir(path)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| {
                    let p = e.path();
                    if p.is_dir() { files_in(&p) } else { 1 }
                })
                .sum()
        })
        .unwrap_or(0)
}

/// The folder as you would type it: under your home folder, with `~`.
fn shown(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn recovery_command(root: &Path) -> String {
    // The agent captures startup output. Only a private terminal can reveal the phrase.
    let quote = |path: &Path| format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"));
    let keychain = std::env::var_os("REHEARSAL_KEYCHAIN")
        .and_then(|p| std::path::absolute(p).ok())
        .map(|p| format!("REHEARSAL_KEYCHAIN={} ", quote(&p)))
        .unwrap_or_default();
    let bin = std::env::current_exe().unwrap_or_else(|_| "rehearsal".into());
    format!(
        "To see it once, run in your own private terminal: {keychain}{} --data {} up",
        quote(&bin),
        quote(root)
    )
}

fn home(db: &Db, root: &Path, sources: usize) -> Result<DataHome, String> {
    let (records, forecasts): (i64, i64) = db
        .read_sql(|c| {
            Ok((
                c.query_row("SELECT count(*) FROM observed", [], |r| r.get(0))?,
                c.query_row("SELECT count(*) FROM forecasts", [], |r| r.get(0))?,
            ))
        })
        .map_err(|e| e.0)?;
    let database = db.db_path();
    let mut size = size_of(&database);
    for suffix in ["-wal", "-shm"] {
        let mut side = database.clone().into_os_string();
        side.push(suffix);
        size += size_of(Path::new(&side));
    }
    let blobs = root.join("blobs");
    let kept = files_in(&blobs);
    let settings = crate::wire::read_settings(root);
    let endpoint = settings
        .endpoints
        .get("default")
        .cloned()
        .unwrap_or_else(|| "local".into());
    let n = |x: i64| format::count(usize::try_from(x).unwrap_or(0));
    let mine = crate::privacy_routes::home(db).map_err(|e| format!("{e:#}"))?;
    Ok(DataHome {
        figures: vec![
            Figure {
                label: "Database".into(),
                value: shown(&database).into(),
            },
            Figure {
                label: "Size".into(),
                // Package 6.3: the folder is encrypted once it has a key.
                value: format!(
                    "{}, {}",
                    format::bytes(size),
                    if mine.encrypted {
                        "encrypted"
                    } else {
                        "not encrypted"
                    }
                )
                .into(),
            },
            Figure {
                label: "Raw files kept".into(),
                value: format!(
                    "{} in blobs/, {}",
                    format::count(kept),
                    format::bytes(size_of(&blobs))
                )
                .into(),
            },
            Figure {
                label: "Model endpoint".into(),
                value: endpoint.into(),
            },
            Figure {
                label: "Telemetry".into(),
                value: "none".into(),
            },
            Figure {
                label: "Outbound actions".into(),
                value: "none".into(),
            },
        ]
        .into_iter()
        .chain(mine.phrase_waiting.then(|| Figure {
            label: "Recovery phrase".into(),
            value: recovery_command(root).into(),
        }))
        .chain((!mine.exports.is_empty()).then(|| {
            Figure {
                label: "Exports made".into(),
                value: format!(
                    "{} · yours to delete",
                    mine.exports
                        .iter()
                        .map(|p| shown(Path::new(p)))
                        .collect::<Vec<_>>()
                        .join(" · ")
                )
                .into(),
            }
        }))
        .collect(),
        deletes: vec![
            format!(
                "{} records from {} {}",
                n(records),
                format::count(sources),
                if sources == 1 { "source" } else { "sources" }
            ),
            format!(
                "{} forecasts, with their resolutions and scores",
                n(forecasts)
            ),
            format!("{} raw files kept in blobs/", format::count(kept)),
            "settings.toml, the snapshots and the folder itself".into(),
        ],
    })
}

/// Sources as of `now`.
pub fn view(db: &Db, now: Time) -> Result<SourcesView, String> {
    let root = db.root().to_path_buf();
    // The scope book's and ingest's tables are made by their own crates on first use.
    ingest::Ingest::open(db).map_err(|e| e.to_string())?;
    let book = Book::open(db).map_err(|e| e.0)?;
    let scopes = book.list().map_err(|e| e.0)?;
    let rows = scopes
        .iter()
        .map(|s| row(db, s, now))
        .collect::<Result<Vec<_>, _>>()?;
    let settings = std::fs::read_to_string(root.join(crate::folder::SETTINGS_FILE))
        .map(|text| setting_lines(&text, |k| k.starts_with("endpoints.")))
        .unwrap_or_default();
    Ok(SourcesView {
        screen: "sources",
        settings,
        panels: Panels {
            sources: Panel::ready(SourceList {
                once: None,
                people: 0,
                rows,
                footnote: FOOTNOTE.into(),
            }),
            automated: Panel::ready(automated(db)?),
            inbox: Panel::ready(Inbox {
                items: crate::inbox_routes::panel(db).map_err(|e| e.to_string())?,
            }),
            home: Panel::ready(home(db, &root, scopes.len())?),
            never: Panel::ready(never(&scopes)),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::how;

    // A note an agent handed in, a pasted link and a live connector each showed "Nothing
    // read yet" beside the records they brought in.
    #[test]
    fn a_source_that_read_records_never_says_nothing_was_read() {
        for method in ["mcp", "upload", "api", "local_db", "bridge", "session_log"] {
            let (said, _) = how(&[method.to_owned()]);
            assert_ne!(said, "Nothing read yet", "{method}");
        }
        assert_eq!(how(&[]).0, "Nothing read yet");
    }
}
