//! `files/`: importers for exports and files (design §10, "Order to build them in",
//! step 1). No sign-in, full history, and they prove the envelope.
//!
//! A [`FileSource`] reads one file in one [`Format`] behind the kernel's
//! [`Source`] trait. Every importer is handed the file's bytes, read once with
//! [`std::fs::read`]; none is given a path it could write to. A file is read whole and
//! checked before any of it is handed on, so a malformed file gives a [`Receipt`] that
//! names what was not read, and no page.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kernel::api::{Cursor, Page, Source, SourceError};
use kernel::nouns::{Event, SourceId, Time};
use sha2::{Digest, Sha256};

pub mod audio;
pub mod automated;
pub mod decimal;
pub mod envelope;
pub mod notices;
pub mod quoted;
pub mod session;
pub mod sniff;
pub mod table;

pub(crate) mod calendar;
mod chat;
mod ledger;
mod mail;
mod ofx;
mod pdf;
mod pst;
pub(crate) mod time;

use envelope::{Origin, Record, envelope, hex};
pub use notices::Notices;
pub use quoted::{by_program, topic_of, words_of};
pub use table::{Mapping, pack_mappings};

/// What kind of file a source reads.
#[derive(Clone, Debug, PartialEq)]
pub enum Format {
    /// A mail archive in mbox form (Thunderbird, Apple Mail, most mail programs).
    Mbox,
    /// Gmail's mbox from Google Takeout: Gmail's thread ids and labels are read too.
    Takeout,
    /// An Outlook data file.
    Pst,
    /// A WhatsApp chat export (`_chat.txt` or `WhatsApp Chat with ….txt`).
    WhatsApp,
    /// A Telegram Desktop export in JSON (`result.json`), one chat or all of them.
    Telegram,
    /// A calendar file (`.ics`).
    Calendar,
    /// A bank or card statement in OFX.
    Ofx,
    /// Quicken's OFX: the same reader.
    Qfx,
    /// A Beancount ledger.
    Beancount,
    /// An hledger or Ledger journal.
    Hledger,
    /// A PDF: its text.
    Pdf,
    /// A CSV file or a spreadsheet read through a column mapping.
    Table(Box<Mapping>),
    /// A coding-agent session log from Claude Code or Codex (issue 135).
    AgentSession,
}

impl Format {
    pub fn name(&self) -> &str {
        match self {
            Format::Mbox => "mbox",
            Format::Takeout => "takeout",
            Format::Pst => "pst",
            Format::WhatsApp => "whatsapp",
            Format::Telegram => "telegram",
            Format::Calendar => "calendar",
            Format::Ofx => "ofx",
            Format::Qfx => "qfx",
            Format::Beancount => "beancount",
            Format::Hledger => "hledger",
            Format::Pdf => "pdf",
            Format::Table(m) => &m.source,
            Format::AgentSession => "agent-session",
        }
    }

    /// Whether the file itself is kept as the original of its records. A session log is
    /// not: it holds the tool calls and their output that are never imported.
    pub fn keeps_original(&self) -> bool {
        !matches!(self, Format::AgentSession)
    }
}

/// What a file cannot tell the importer by itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// Your own addresses, handles, ids and names: what you sent is marked
    /// `is_from_self`, and you count among a chat's members.
    pub me: Vec<String>,
    /// The time zone (IANA) of times a file writes with no zone: chat exports, CSV
    /// statements, floating calendar times.
    pub zone: Option<String>,
    /// The account a file belongs to when the file does not say.
    pub account: Option<String>,
    /// For a chat export whose dates read either way: whether the day comes first.
    pub day_first: Option<bool>,
}

/// One item of a file, and why it was left out or could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where: `line 12`, `message 3 (line 40)`, `row 5`, `page 2`.
    pub at: String,
    pub why: String,
}

impl Problem {
    pub fn new(at: impl Into<String>, why: impl Into<String>) -> Self {
        Problem {
            at: at.into(),
            why: why.into(),
        }
    }
}

/// What a failed receipt says before it lists the problems.
pub const NOT_READ: &str = "What was not read:";

/// What an import did with one file.
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub file: String,
    pub format: String,
    pub bytes: u64,
    /// The hash of the bytes read; empty if the file could not be read at all.
    pub sha256: String,
    /// Records read.
    pub read: usize,
    /// Items left out on purpose, such as a chat's service lines, and why.
    pub skipped: Vec<Problem>,
    /// Empty when the file was read. Otherwise what could not be read: then nothing from
    /// the file is handed on.
    pub not_read: Vec<Problem>,
}

impl Receipt {
    pub fn failed(&self) -> bool {
        !self.not_read.is_empty()
    }
}

impl fmt::Display for Receipt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.failed() {
            write!(
                f,
                "{} ({}): not read, and nothing from it was stored. {NOT_READ}",
                self.file, self.format
            )?;
            for p in &self.not_read {
                write!(f, "\n  {}: {}", p.at, p.why)?;
            }
            return Ok(());
        }
        write!(
            f,
            "{} ({}): {} records read",
            self.file, self.format, self.read
        )?;
        if !self.skipped.is_empty() {
            write!(f, "; {} items left out:", self.skipped.len())?;
            for p in &self.skipped {
                write!(f, "\n  {}: {}", p.at, p.why)?;
            }
        }
        Ok(())
    }
}

/// A file read whole: its records in the envelope, in file order, and its receipt.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub events: Vec<Event>,
    pub receipt: Receipt,
}

impl Import {
    /// The latest source time among the records: how far the file reaches.
    pub fn read_to(&self) -> Option<Time> {
        self.events.iter().map(|e| e.at).max()
    }
}

/// What every parser sees besides the bytes.
pub(crate) struct Context<'a> {
    pub options: &'a Options,
    pub sha256: &'a str,
    pub fetched_at: Time,
}

/// What a parser hands back: records, and items left out with why; or every problem
/// that stops the file being read.
pub(crate) struct Parsed {
    pub records: Vec<Record>,
    pub skipped: Vec<Problem>,
}

pub(crate) type Parse = Result<Parsed, Vec<Problem>>;

/// Whether an address, handle, id or name is one of yours.
pub(crate) fn is_me(options: &Options, who: &str) -> bool {
    let who = envelope::handle(who);
    !who.is_empty() && options.me.iter().any(|m| envelope::handle(m) == who)
}

/// The zone for times the file writes with none, or why it cannot be read without one.
pub(crate) fn zone_of<'a>(options: &'a Options, what: &str) -> Result<&'a str, Vec<Problem>> {
    let zone = options.zone.as_deref().ok_or_else(|| {
        vec![Problem::new(
            "the whole file",
            format!("{what} carry no time zone, and none was given"),
        )]
    })?;
    time::check_zone(zone).map_err(|why| vec![Problem::new("the whole file", why)])?;
    Ok(zone)
}

/// One file, read through one format. Implements the kernel's [`Source`].
pub struct FileSource {
    id: SourceId,
    path: PathBuf,
    format: Format,
    options: Options,
    fetched_at: Time,
    page_size: usize,
    last: Mutex<Option<Arc<Import>>>,
}

/// The cursor of a source that has read nothing yet.
pub fn start(source: &SourceId) -> Cursor {
    Cursor {
        source: source.clone(),
        position: String::new(),
        watermark: Time::EARLIEST,
    }
}

impl FileSource {
    /// `fetched_at` is when the file was handed in; every record carries it, so the same
    /// file read twice gives the same records.
    pub fn new(id: SourceId, path: impl Into<PathBuf>, format: Format, fetched_at: Time) -> Self {
        FileSource {
            id,
            path: path.into(),
            format,
            options: Options::default(),
            fetched_at,
            page_size: 500,
            last: Mutex::new(None),
        }
    }

    pub fn with_options(mut self, options: Options) -> Self {
        self.options = options;
        self
    }

    /// The most records one page carries.
    pub fn with_page_size(mut self, records: usize) -> Self {
        self.page_size = records.max(1);
        self
    }

    pub fn id(&self) -> &SourceId {
        &self.id
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn format(&self) -> &Format {
        &self.format
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Read the whole file. On failure the receipt names what was not read.
    pub fn import(&self) -> Result<Import, Box<Receipt>> {
        let mut receipt = Receipt {
            file: self.path.display().to_string(),
            format: self.format.name().to_owned(),
            bytes: 0,
            sha256: String::new(),
            read: 0,
            skipped: Vec::new(),
            not_read: Vec::new(),
        };
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) => {
                receipt.not_read.push(Problem::new(
                    "the whole file",
                    format!("it cannot be read: {e}"),
                ));
                return Err(Box::new(receipt));
            }
        };
        receipt.bytes = bytes.len() as u64;
        receipt.sha256 = hex(&Sha256::digest(&bytes));
        if let Some(last) = self.cached(&receipt.sha256) {
            return Ok((*last).clone());
        }
        let cx = Context {
            options: &self.options,
            sha256: &receipt.sha256,
            fetched_at: self.fetched_at,
        };
        // A session's records each come with a note, added once they are in the envelope.
        let mut notes = Vec::new();
        let parsed = match &self.format {
            Format::Mbox => mail::mbox(&bytes, &cx, false),
            Format::Takeout => mail::mbox(&bytes, &cx, true),
            Format::Pst => pst::parse(bytes.clone(), &cx),
            Format::WhatsApp => chat::whatsapp(&bytes, &cx),
            Format::Telegram => chat::telegram(&bytes, &cx),
            Format::Calendar => calendar::parse(&bytes, &cx),
            Format::Ofx | Format::Qfx => ofx::parse(&bytes, &cx),
            Format::Beancount => ledger::parse(&bytes, &cx, ledger::Dialect::Beancount),
            Format::Hledger => ledger::parse(&bytes, &cx, ledger::Dialect::Hledger),
            Format::Pdf => pdf::parse(&bytes, &cx),
            Format::Table(mapping) => table::parse(&bytes, &self.path, mapping, &cx),
            Format::AgentSession => session::read(&bytes, &cx).map(|(parsed, read)| {
                notes = read;
                parsed
            }),
        };
        let parsed = match parsed {
            Ok(p) => p,
            Err(problems) => {
                receipt.not_read = problems;
                if receipt.not_read.is_empty() {
                    receipt
                        .not_read
                        .push(Problem::new("the whole file", "it could not be read"));
                }
                return Err(Box::new(receipt));
            }
        };
        let origin = Origin {
            source: self.id.to_string(),
            fetched_at: self.fetched_at,
            raw_ref: format!("blob://{}", receipt.sha256),
        };
        let mut events = enveloped(parsed.records, &origin);
        if !self.format.keeps_original() {
            for e in &mut events {
                e.fields.remove("raw_ref");
            }
        }
        if self.format == Format::AgentSession {
            session::annotate(&mut events, &notes);
        }
        receipt.read = events.len();
        receipt.skipped = parsed.skipped;
        let import = Import { events, receipt };
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(import.clone()));
        Ok(import)
    }

    fn cached(&self, sha256: &str) -> Option<Arc<Import>> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.as_ref()
            .filter(|i| i.receipt.sha256 == sha256)
            .cloned()
    }
}

/// Records in the envelope, in order. A record with the same content key as an earlier
/// one is a second occurrence: the second identical coffee of a day is a second record.
pub(crate) fn enveloped(records: Vec<Record>, origin: &Origin) -> Vec<Event> {
    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    records
        .into_iter()
        .map(|r| {
            let n = seen.entry(r.content_key()).or_insert(0);
            let e = envelope(r, *n, origin);
            *n += 1;
            e
        })
        .collect()
}

/// Where a file source has read to: the hash of the file it read, and the index of the
/// next record.
fn position(sha256: &str, next: usize) -> String {
    format!("sha256:{sha256}@{next}")
}

fn read_position(text: &str) -> Option<(&str, usize)> {
    let (sha, next) = text.strip_prefix("sha256:")?.split_once('@')?;
    Some((sha, next.parse().ok()?))
}

impl Source for FileSource {
    /// The next page of the file's records. The cursor names the file's hash: if the
    /// file has changed since, it is read again from the start, and records already held
    /// are linked by their content keys, not added. The watermark moves only when the
    /// last page of a file is handed on, since a file's records need not be in time
    /// order.
    fn read(&self, cursor: &Cursor) -> Result<Page, SourceError> {
        if cursor.source != self.id {
            return Err(SourceError(format!(
                "the cursor is for {}, not {}",
                cursor.source, self.id
            )));
        }
        let import = self.import().map_err(|r| SourceError(r.to_string()))?;
        let sha = &import.receipt.sha256;
        let from = if cursor.position.is_empty() {
            0
        } else {
            let (at_sha, next) = read_position(&cursor.position).ok_or_else(|| {
                SourceError(format!(
                    "`{}` is not a position this source wrote",
                    cursor.position
                ))
            })?;
            if at_sha == sha {
                next.min(import.events.len())
            } else {
                0
            }
        };
        let to = (from + self.page_size).min(import.events.len());
        let mut watermark = cursor.watermark;
        if to == import.events.len()
            && let Some(read_to) = import.read_to()
        {
            watermark = watermark.max(read_to);
        }
        Ok(Page {
            events: import.events[from..to].to_vec(),
            next: Cursor {
                source: self.id.clone(),
                position: position(sha, to),
                watermark,
            },
        })
    }
}
