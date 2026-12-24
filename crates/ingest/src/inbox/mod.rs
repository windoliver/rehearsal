//! One inbox for anything you give it (package 6.2; design §10, §08 "Inbox item").
//!
//! Every way in hands the inbox an [`Arrival`]: a file dropped on Sources, a file put in
//! the data folder's `inbox/`, `rehearsal add` with a file, a link or pasted text, and the
//! MCP tool. [`Inbox::take`] decides what it is and files it, and each item keeps a
//! receipt: what it was taken to be, where it was routed and what was stored.
//!
//! - Code recognises known formats by their content ([`sources::files::sniff`]). An
//!   export goes straight to its importer: a record of what happened, used at once. A
//!   picture is stored as a document under its hash, its content not read. A recording
//!   is transcribed on this machine and filed as a meeting ([`meeting`]).
//! - A text or a page that reads like a guide ([`guide`]) is proposed for Methods with no
//!   model. It is filed as it was saved, so its chapters stay.
//! - For a PDF, a sheet or other text, a model only names the route ([`route`]), from a closed
//!   list. Its answer is a proposal that waits for your yes ([`Inbox::confirm`]). You can
//!   discard the item ([`Inbox::discard`]); after 30 days it is discarded
//!   ([`Inbox::expire`]) and listed as such.
//! - Bytes no importer recognises are held as unclassified, never guessed, until you
//!   say what they are.
//!
//! Nothing in a file is followed as an instruction: code reads only the shape of the
//! bytes, and the model sees the text as untrusted content and may answer only with a
//! route. The bytes of an item not yet filed are held in `inbox/.held/`, out of the
//! folder's sweep, and leave it when the item is filed or discarded.

pub mod meeting;
pub mod route;
pub mod sweep;

mod file;
mod guide;

use std::fmt;
use std::fs;
use std::path::PathBuf;

use kernel::nouns::{EventId, SourceId, Span, Time};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sources::files::audio::{self, NotTranscribed, Speech};
use sources::files::envelope::{Body, Document, Record, hex};
use sources::files::sniff::{Sniffed, sniff};
use sources::files::{FileSource, Format, NOT_READ, Options};
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

use crate::files::{AddFile, add_file};
use crate::{Hooks, IngestError, Result};

pub use route::{Namer, NoModel};

/// How long a proposed route waits for your yes before the item is discarded.
pub const PROPOSAL_DAYS: i64 = 30;

/// The data folder's inbox: a file put here is picked up at the next sync.
pub const FOLDER: &str = "inbox";

/// Where the bytes of items not yet filed are held, inside the data folder's `inbox/`.
pub const HELD: &str = ".held";

/// Recording other people, which the screen says before you choose to keep the audio.
pub const CONSENT: &str = "Recording other people can need their consent where you live. \
    The app does not check that.";

/// The way an item came in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    /// Dropped on the Sources screen.
    Drop,
    /// Put in the data folder's `inbox/`.
    Folder,
    /// `rehearsal add`: a file, a link or pasted text.
    Add,
    /// An agent, over MCP.
    Mcp,
}

/// The five routes (design §10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    /// A record of what happened: a chat export, a bank file, a meeting.
    Record,
    /// A method or background: a book chapter, a post, a team guide.
    Method,
    /// Reference data: a price list, a rate table, a policy.
    Reference,
    /// A definition: an org chart, a vendor, a project brief.
    Definition,
    /// None of these: held until you place it.
    Unclassified,
}

impl Route {
    pub fn name(self) -> &'static str {
        match self {
            Route::Record => "record",
            Route::Method => "method",
            Route::Reference => "reference",
            Route::Definition => "definition",
            Route::Unclassified => "unclassified",
        }
    }

    pub fn parse(text: &str) -> Option<Route> {
        serde_json::from_value(serde_json::Value::String(text.to_owned())).ok()
    }
}

/// Where an item stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Filed on its route.
    Filed,
    /// A model proposed a route; it waits for your yes.
    Proposed,
    /// Held until you say what it is.
    Unclassified,
    /// A recording waiting to be transcribed.
    Waiting,
    /// You discarded it.
    Discarded,
    /// Its proposed route waited 30 days, and it was discarded.
    Expired,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Filed => "filed",
            State::Proposed => "proposed",
            State::Unclassified => "unclassified",
            State::Waiting => "waiting",
            State::Discarded => "discarded",
            State::Expired => "expired",
        }
    }

    fn parse(text: &str) -> State {
        match text {
            "filed" => State::Filed,
            "proposed" => State::Proposed,
            "waiting" => State::Waiting,
            "discarded" => State::Discarded,
            "expired" => State::Expired,
            _ => State::Unclassified,
        }
    }

    /// Whether the item still holds bytes waiting for a decision.
    pub fn open(self) -> bool {
        matches!(self, State::Proposed | State::Unclassified | State::Waiting)
    }
}

/// Who named an item's route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    /// Code recognised its format.
    Code,
    /// A model proposed it.
    Model,
    /// You said.
    You,
}

/// After transcription you choose whether the audio is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audio {
    /// Not chosen yet: the audio is held.
    Undecided,
    Kept,
    Removed,
}

/// Something handed to the inbox.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrival {
    /// The file's name, the link, or "pasted text".
    pub name: String,
    pub way: Way,
    pub bytes: Vec<u8>,
    /// When the file was last changed, if the way in says: a recording with no time of
    /// its own ended then.
    pub modified: Option<Time>,
}

/// One item and its receipt.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub way: Way,
    pub sha256: String,
    pub bytes: u64,
    /// What it was taken to be: "mbox export", "PDF", "audio", "unknown".
    pub taken: String,
    pub media_type: String,
    /// Where it was routed, or proposed to go.
    pub route: Option<Route>,
    pub by: Option<By>,
    pub state: State,
    /// What was stored, or why nothing was.
    pub stored: String,
    /// The source its records were filed under.
    pub source: Option<String>,
    /// A recording's meeting event.
    pub meeting: Option<String>,
    pub audio: Option<Audio>,
    pub arrived_at: Time,
    pub decided_at: Option<Time>,
}

/// What filing needs besides the data folder: forecast hooks for the records stored, a
/// model to name a route, the speech engine, and the places of the routes that are not
/// a record.
pub struct Deps<'a> {
    pub hooks: &'a dyn Hooks,
    pub namer: &'a dyn Namer,
    pub speech: &'a dyn Speech,
    pub place: &'a dyn Place,
}

/// Files an item on a route other than a record, and says what was stored. A page filed
/// as a method comes as it was saved, and any other item as its text.
pub trait Place {
    /// Whether what it stores holds all it needs from the item, so the bytes can go.
    fn keeps(&self, _: Route) -> bool {
        false
    }

    fn place(
        &self,
        db: &Db,
        item: &Item,
        text: &str,
        route: Route,
        now: Time,
    ) -> std::result::Result<String, String>;
}

/// Keeps the item's text in the inbox, filed on its route, for the package that drafts
/// from it.
pub struct Hold;

impl Place for Hold {
    fn place(
        &self,
        _: &Db,
        _: &Item,
        _: &str,
        route: Route,
        _: Time,
    ) -> std::result::Result<String, String> {
        Ok(match route {
            Route::Method => "kept for the method library; no drafts yet".into(),
            Route::Reference => "kept; it waits for a column mapping you confirm".into(),
            Route::Definition => "kept; drafts of kinds and entities from it need a yes".into(),
            Route::Record | Route::Unclassified => String::new(),
        })
    }
}

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS inbox_items (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    way TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    taken TEXT NOT NULL,
    media_type TEXT NOT NULL,
    route TEXT,
    by TEXT,
    state TEXT NOT NULL,
    stored TEXT NOT NULL,
    source TEXT,
    meeting TEXT,
    audio TEXT,
    modified INTEGER,
    arrived_at INTEGER NOT NULL,
    decided_at INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS inbox_items_by_hash ON inbox_items (sha256);
CREATE TABLE IF NOT EXISTS inbox_speakers (
    item TEXT NOT NULL,
    speaker INTEGER NOT NULL,
    entity TEXT NOT NULL,
    named_at INTEGER NOT NULL,
    PRIMARY KEY (item, speaker)
) STRICT;
";

const COLUMNS: &str = "id, name, way, sha256, bytes, taken, media_type, route, by, state, stored, \
    source, meeting, audio, arrived_at, decided_at";

fn enum_of<T: for<'de> Deserialize<'de>>(text: Option<String>) -> Option<T> {
    text.and_then(|t| serde_json::from_value(serde_json::Value::String(t)).ok())
}

fn name_of<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Item> {
    Ok(Item {
        id: r.get(0)?,
        name: r.get(1)?,
        way: enum_of(r.get(2)?).unwrap_or(Way::Add),
        sha256: r.get(3)?,
        bytes: r.get::<_, i64>(4)? as u64,
        taken: r.get(5)?,
        media_type: r.get(6)?,
        route: enum_of(r.get(7)?),
        by: enum_of(r.get(8)?),
        state: State::parse(&r.get::<_, String>(9)?),
        stored: r.get(10)?,
        source: r.get(11)?,
        meeting: r.get(12)?,
        audio: enum_of(r.get(13)?),
        arrived_at: Time(r.get(14)?),
        decided_at: r.get::<_, Option<i64>>(15)?.map(Time),
    })
}

/// Why an export is held: what stopped the reading, without the path and the hash it is
/// held under. A WhatsApp export never says enough by itself, so it says how to add one.
fn unread(format: &Format, taken: &str, why: &str) -> String {
    if matches!(format, Format::WhatsApp) {
        return "held: a WhatsApp export does not say which name is yours or the time zone of \
            its times, so nothing was stored. To add it, run in a terminal: rehearsal add \
            <file> --as whatsapp --me \"<your name in the chat>\" --zone <such as Europe/Berlin>"
            .into();
    }
    let found = why.split_once(NOT_READ).map_or(why, |(_, found)| found);
    let found: Vec<&str> = found.trim().lines().map(str::trim).collect();
    let (first, more) = found.split_at(found.len().min(3));
    let more = match more.len() {
        0 => String::new(),
        n => format!("; and {n} more"),
    };
    format!(
        "held: it looks like {taken}, but it could not be read, so nothing was stored. {}{more}",
        first.join("; ")
    )
}

/// Why the inbox refused.
fn refused(why: impl Into<String>) -> IngestError {
    IngestError::Refused(why.into())
}

/// The inbox of one data folder.
pub struct Inbox<'a> {
    db: &'a Db,
}

/// What code made of an item's bytes, before any decision.
struct Reading {
    sniffed: Sniffed,
    /// The text a model may read to name the route, and that a route is filed with.
    text: String,
    /// Whether it reads like a guide.
    guide: bool,
}

impl<'a> Inbox<'a> {
    /// The inbox over `db`, making its tables if they are missing.
    pub fn open(db: &'a Db) -> Result<Inbox<'a>> {
        crate::tables::make(db)?;
        db.write_sql(|tx| tx.execute_batch(TABLES))?;
        Ok(Inbox { db })
    }

    pub fn db(&self) -> &'a Db {
        self.db
    }

    /// Every item, newest first.
    pub fn items(&self) -> Result<Vec<Item>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(&format!(
                "SELECT {COLUMNS} FROM inbox_items ORDER BY arrived_at DESC, rowid DESC"
            ))?;
            q.query_map([], row)?.collect()
        })?)
    }

    pub fn item(&self, id: &str) -> Result<Item> {
        self.db
            .read_sql(|c| {
                c.query_row(
                    &format!("SELECT {COLUMNS} FROM inbox_items WHERE id = ?1"),
                    [id],
                    row,
                )
                .optional()
            })?
            .ok_or_else(|| refused(format!("the inbox holds no item {id}")))
    }

    /// The live item holding these bytes, if one does.
    fn holding(&self, sha256: &str) -> Result<Option<Item>> {
        Ok(self.db.read_sql(|c| {
            c.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM inbox_items WHERE sha256 = ?1
                     AND state NOT IN ('discarded', 'expired') ORDER BY rowid DESC LIMIT 1"
                ),
                [sha256],
                row,
            )
            .optional()
        })?)
    }

    /// Where an item's bytes are held until it is filed or discarded.
    pub fn held(&self, sha256: &str) -> PathBuf {
        self.db.root().join(FOLDER).join(HELD).join(sha256)
    }

    fn hold(&self, sha256: &str, bytes: &[u8]) -> Result<PathBuf> {
        let path = self.held(sha256);
        let dir = path.parent().expect("a held file is in a folder");
        let io = |e: std::io::Error| IngestError::Store(format!("inbox: {e}"));
        fs::create_dir_all(dir).map_err(io)?;
        if dir.symlink_metadata().map_err(io)?.file_type().is_symlink() {
            return Err(refused("the inbox must be inside the data folder"));
        }
        if !path.exists() {
            let partial = dir.join(format!(".{sha256}.partial"));
            fs::write(&partial, bytes).map_err(io)?;
            fs::rename(&partial, &path).map_err(io)?;
        }
        Ok(path)
    }

    fn release(&self, sha256: &str) -> Result<()> {
        match fs::remove_file(self.held(sha256)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(IngestError::Store(format!("inbox: {e}"))),
        }
    }

    fn held_bytes(&self, sha256: &str) -> Result<Vec<u8>> {
        fs::read(self.held(sha256))
            .map_err(|e| refused(format!("the bytes of this item are no longer held: {e}")))
    }

    fn save(&self, item: &Item) -> Result<()> {
        self.db.write_sql(|tx| {
            tx.execute(
                &format!(
                    "INSERT INTO inbox_items ({COLUMNS}) VALUES
                     (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                     ON CONFLICT (id) DO UPDATE SET route = ?8, by = ?9, state = ?10,
                       stored = ?11, source = ?12, meeting = ?13, audio = ?14, decided_at = ?16"
                ),
                params![
                    item.id,
                    item.name,
                    name_of(&item.way),
                    item.sha256,
                    item.bytes as i64,
                    item.taken,
                    item.media_type,
                    item.route.map(Route::name),
                    item.by.as_ref().map(name_of),
                    item.state.name(),
                    item.stored,
                    item.source,
                    item.meeting,
                    item.audio.as_ref().map(name_of),
                    item.arrived_at.0,
                    item.decided_at.map(|t| t.0),
                ],
            )?;
            Ok(())
        })?;
        Ok(())
    }

    fn modified(&self, id: &str) -> Result<Option<Time>> {
        Ok(self
            .db
            .read_sql(|c| {
                c.query_row(
                    "SELECT modified FROM inbox_items WHERE id = ?1",
                    [id],
                    |r| r.get::<_, Option<i64>>(0),
                )
            })?
            .map(Time))
    }

    /// Take one arrival: recognise it, file what code recognises, and hold the rest with
    /// a proposed route or as unclassified. The same bytes handed in twice are one item.
    pub fn take(&self, arrival: Arrival, deps: &Deps<'_>, now: Time) -> Result<Item> {
        let sha256 = hex(&Sha256::digest(&arrival.bytes));
        if let Some(item) = self.holding(&sha256)? {
            return Ok(item);
        }
        let earlier: i64 = self.db.read_sql(|c| {
            c.query_row(
                "SELECT count(*) FROM inbox_items WHERE sha256 = ?1",
                [&sha256],
                |r| r.get(0),
            )
        })?;
        let reading = read(&arrival.name, &arrival.bytes);
        let media_type = media_type(&reading.sniffed);
        let mut item = Item {
            id: format!("{}-{}", &sha256[..16], earlier + 1),
            name: arrival.name.clone(),
            way: arrival.way,
            sha256: sha256.clone(),
            bytes: arrival.bytes.len() as u64,
            taken: reading.sniffed.taken(),
            media_type: media_type.into(),
            route: None,
            by: None,
            state: State::Unclassified,
            stored: String::new(),
            source: None,
            meeting: None,
            audio: None,
            arrived_at: now,
            decided_at: None,
        };
        self.hold(&sha256, &arrival.bytes)?;
        self.save(&item)?;
        if let Some(modified) = arrival.modified {
            self.db.write_sql(|tx| {
                tx.execute(
                    "UPDATE inbox_items SET modified = ?2 WHERE id = ?1",
                    params![item.id, modified.0],
                )
            })?;
        }
        match &reading.sniffed {
            Sniffed::Export { format, source } => {
                item.route = Some(Route::Record);
                item.by = Some(By::Code);
                self.import(&mut item, format.clone(), source, deps, now)?;
            }
            Sniffed::Image { media_type } => {
                item.route = Some(Route::Record);
                item.by = Some(By::Code);
                self.document(&mut item, media_type, "", deps, now)?;
                item.stored = format!(
                    "{}; its content was not read: images are off in scope",
                    item.stored
                );
            }
            Sniffed::Recording { .. } => {
                item.route = Some(Route::Record);
                item.by = Some(By::Code);
                self.transcribe(&mut item, &arrival.bytes, deps, now)?;
            }
            Sniffed::Unknown => {
                item.stored = "held: no importer recognises it, so it stays here until you \
                    say what it is"
                    .into();
            }
            Sniffed::Text if reading.guide => {
                item.route = Some(Route::Method);
                item.by = Some(By::Code);
                item.state = State::Proposed;
                item.stored = "nothing yet: it reads like a guide, so Methods is proposed. \
                    Say yes to draft its points for your review"
                    .into();
            }
            Sniffed::Pdf | Sniffed::Sheet { .. } | Sniffed::Text => {
                match deps.namer.name(&item, &reading.text) {
                    Some(route) if route != Route::Unclassified => {
                        item.route = Some(route);
                        item.by = Some(By::Model);
                        item.state = State::Proposed;
                        item.stored = format!(
                            "nothing yet: the {} route was proposed and waits for your yes",
                            route.name()
                        );
                    }
                    _ => {
                        item.stored =
                            "held: it fits no route, so it stays here until you say what it is"
                                .into();
                    }
                }
            }
        }
        self.save(&item)?;
        Ok(item)
    }

    /// Read an export through its importer and file its records.
    fn import(
        &self,
        item: &mut Item,
        format: Format,
        source: &str,
        deps: &Deps<'_>,
        now: Time,
    ) -> Result<()> {
        let mut options = Options::default();
        if matches!(format, Format::Mbox | Format::Takeout | Format::Pst) {
            options.me = file::me(self.db)?;
        }
        let add = AddFile {
            path: self.held(&item.sha256),
            format: format.clone(),
            options,
            source: SourceId::new(source),
        };
        match add_file(self.db, &add, deps.hooks, now) {
            Ok(added) => {
                let c = added.counts;
                item.state = State::Filed;
                item.decided_at = Some(now);
                item.source = Some(source.into());
                item.stored = format!(
                    "{} records in {source}: {} new, {} already held",
                    added.receipt.read,
                    c.added + c.versions,
                    c.linked + c.unchanged
                );
                self.release(&item.sha256)
            }
            Err(IngestError::Invalid(why)) => {
                item.state = State::Unclassified;
                item.stored = unread(&format, &item.taken, &why);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Store the item as one document under its hash.
    fn document(
        &self,
        item: &mut Item,
        media_type: &str,
        text: &str,
        deps: &Deps<'_>,
        now: Time,
    ) -> Result<()> {
        let record = Record {
            source_ts: now,
            account_id: String::new(),
            native_id: item.name.clone(),
            edited_at: None,
            body: Body::Document(Document {
                sha256: item.sha256.clone(),
                media_type: media_type.into(),
                title: Some(item.name.clone()),
                body_text: text.into(),
                pages: 0,
            }),
        };
        let source = SourceId::new("documents");
        let filed = file::records(self.db, &source, item, vec![record], true, deps.hooks, now)?;
        item.state = State::Filed;
        item.decided_at = Some(now);
        item.source = Some(source.to_string());
        item.stored = format!("a document under its hash, sha256:{}", &item.sha256[..12]);
        if filed.kept {
            self.release(&item.sha256)?;
        }
        Ok(())
    }

    /// Transcribe a recording and file it as a meeting, or leave it waiting.
    fn transcribe(&self, item: &mut Item, bytes: &[u8], deps: &Deps<'_>, now: Time) -> Result<()> {
        let transcript = match deps.speech.transcribe(bytes, &item.media_type) {
            Ok(t) => t,
            Err(why) => {
                item.state = State::Waiting;
                item.stored = match why {
                    NotTranscribed::NoModels => {
                        "held: it waits for the speech models: run rehearsal audio install".into()
                    }
                    other => format!("held: {other}"),
                };
                return Ok(());
            }
        };
        let duration = Span(i64::try_from(transcript.duration_ms / 1000).unwrap_or(0));
        let start = audio::recorded_at(bytes).unwrap_or_else(|| {
            let ended = self.modified(&item.id).ok().flatten().unwrap_or(now);
            ended.plus(Span(-duration.0))
        });
        let title = item
            .name
            .rsplit_once('.')
            .map_or(item.name.as_str(), |(stem, _)| stem);
        let records = audio::meeting(&transcript, title, start, &item.sha256);
        let source = SourceId::new("recordings");
        let filed = file::records(self.db, &source, item, records, false, deps.hooks, now)?;
        item.state = State::Filed;
        item.decided_at = Some(now);
        item.source = Some(source.to_string());
        item.meeting = filed.first.map(|id| id.to_string());
        item.audio = Some(Audio::Undecided);
        let speakers = transcript.speakers();
        item.stored = format!(
            "transcribed on this machine; filed as a meeting, {} turns, {speakers} speaker{}, \
             none named",
            transcript.turns.len(),
            if speakers == 1 { "" } else { "s" }
        );
        Ok(())
    }

    /// Recordings waiting for the speech engine, tried again. One transcription runs at a
    /// time, whoever asks, so a recording is never transcribed twice at once.
    pub fn retry(&self, deps: &Deps<'_>, now: Time) -> Result<Vec<Item>> {
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let mut done = Vec::new();
        for mut item in self.items()? {
            if item.state != State::Waiting {
                continue;
            }
            let bytes = self.held_bytes(&item.sha256)?;
            self.transcribe(&mut item, &bytes, deps, now)?;
            self.save(&item)?;
            if item.state == State::Filed {
                done.push(item);
            }
        }
        Ok(done)
    }

    /// Your yes: file an item on the route proposed, or on the route you name. An
    /// unclassified item is filed only on a route you name.
    pub fn confirm(
        &self,
        id: &str,
        route: Option<Route>,
        deps: &Deps<'_>,
        now: Time,
    ) -> Result<Item> {
        let mut item = self.item(id)?;
        let route = match (item.state, route, item.route) {
            (State::Proposed, Some(r), _) | (State::Unclassified, Some(r), _) => r,
            (State::Proposed, None, Some(r)) => r,
            (State::Unclassified, None, _) => {
                return Err(refused(
                    "an unclassified item is filed only on a route you name",
                ));
            }
            _ => {
                return Err(refused(format!(
                    "{} is {}; only an item waiting for a route can be filed",
                    item.name,
                    item.state.name()
                )));
            }
        };
        if route == Route::Unclassified {
            return Err(refused(
                "name a route: record, method, reference or definition",
            ));
        }
        let by = if item.state == State::Proposed && Some(route) == item.route {
            item.by
        } else {
            Some(By::You)
        };
        let bytes = self.held_bytes(&item.sha256)?;
        let reading = read(&item.name, &bytes);
        item.route = Some(route);
        item.by = by;
        match (route, &reading.sniffed) {
            (Route::Record, Sniffed::Pdf) => {
                self.import(&mut item, Format::Pdf, "documents", deps, now)?;
            }
            (Route::Record, Sniffed::Sheet { .. }) => {
                item.state = State::Filed;
                item.decided_at = Some(now);
                item.stored = "kept; it waits for a column mapping you confirm".into();
            }
            (Route::Record, _) => {
                let media_type = media_type(&reading.sniffed).to_owned();
                self.document(&mut item, &media_type, &reading.text, deps, now)?;
            }
            (route, sniffed) => {
                let text = match (route, sniffed) {
                    (Route::Method, Sniffed::Text) => String::from_utf8_lossy(&bytes).into_owned(),
                    _ => reading.text,
                };
                let stored = deps
                    .place
                    .place(self.db, &item, &text, route, now)
                    .map_err(IngestError::Refused)?;
                item.state = State::Filed;
                item.decided_at = Some(now);
                item.stored = stored;
            }
        }
        self.save(&item)?;
        if !matches!(route, Route::Record) && deps.place.keeps(route) {
            self.release(&item.sha256)?;
        }
        Ok(item)
    }

    /// Discard an item that waits for a decision. Its held bytes are deleted.
    pub fn discard(&self, id: &str, now: Time) -> Result<Item> {
        let mut item = self.item(id)?;
        if !item.state.open() {
            return Err(refused(format!(
                "{} is {}; only an item waiting for a decision can be discarded",
                item.name,
                item.state.name()
            )));
        }
        self.release(&item.sha256)?;
        item.state = State::Discarded;
        item.decided_at = Some(now);
        item.stored = "nothing: you discarded it".into();
        self.save(&item)?;
        Ok(item)
    }

    /// Discard every item whose proposed route has waited 30 days, and list them.
    pub fn expire(&self, now: Time) -> Result<Vec<Item>> {
        let due = now.plus(Span(-PROPOSAL_DAYS * 86_400));
        let mut gone = Vec::new();
        for mut item in self.items()? {
            if item.state != State::Proposed || item.arrived_at > due {
                continue;
            }
            self.release(&item.sha256)?;
            item.state = State::Expired;
            item.decided_at = Some(now);
            item.stored = format!(
                "nothing: the {} route proposed for it waited {PROPOSAL_DAYS} days without a yes, \
                 so it was discarded",
                item.route.map_or("proposed", Route::name)
            );
            self.save(&item)?;
            gone.push(item);
        }
        Ok(gone)
    }

    /// Keep a transcribed recording's audio, attached to its meeting, or delete it.
    pub fn keep_audio(&self, id: &str, keep: bool, now: Time) -> Result<Item> {
        let mut item = self.item(id)?;
        if item.audio != Some(Audio::Undecided) {
            return Err(refused(format!(
                "{} is not a transcribed recording whose audio waits for your choice",
                item.name
            )));
        }
        if keep {
            let meeting = item
                .meeting
                .clone()
                .ok_or_else(|| refused("no meeting was filed"))?;
            let bytes = self.held_bytes(&item.sha256)?;
            self.db.attach(&EventId::new(meeting), &bytes)?;
        }
        self.release(&item.sha256)?;
        item.audio = Some(if keep { Audio::Kept } else { Audio::Removed });
        item.decided_at = Some(now);
        self.save(&item)?;
        Ok(item)
    }
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} · {} · ", self.name, self.taken)?;
        match (self.state, self.route) {
            (State::Proposed, Some(r)) => write!(f, "{} proposed, waits for your yes", r.name())?,
            (State::Filed, Some(r)) => write!(f, "routed: {}", r.name())?,
            (state, _) => f.write_str(state.name())?,
        }
        write!(f, " · {}", self.stored)
    }
}

/// What code makes of the bytes: the format, and the text a route is named from.
fn read(name: &str, bytes: &[u8]) -> Reading {
    let sniffed = sniff(name, bytes);
    let mut guide = false;
    let text = match &sniffed {
        Sniffed::Pdf => pdf_text(bytes),
        Sniffed::Sheet { media_type } if *media_type == "text/csv" => {
            String::from_utf8_lossy(bytes).into_owned()
        }
        Sniffed::Text => {
            let text = String::from_utf8_lossy(bytes);
            let html = looks_like_html(&text);
            guide = guide::reads_like_one(name, &text, html);
            if html {
                html_text(&text)
            } else {
                text.into_owned()
            }
        }
        _ => String::new(),
    };
    Reading {
        sniffed,
        text,
        guide,
    }
}

fn media_type(s: &Sniffed) -> &'static str {
    match s {
        Sniffed::Export { .. } => "application/octet-stream",
        Sniffed::Pdf => "application/pdf",
        Sniffed::Sheet { media_type }
        | Sniffed::Recording { media_type, .. }
        | Sniffed::Image { media_type } => media_type,
        Sniffed::Text => "text/plain",
        Sniffed::Unknown => "application/octet-stream",
    }
}

/// A PDF's text, through the PDF importer; empty if it has none.
fn pdf_text(bytes: &[u8]) -> String {
    let Ok(dir) = tempfile::tempdir() else {
        return String::new();
    };
    let path = dir.path().join("item.pdf");
    if fs::write(&path, bytes).is_err() {
        return String::new();
    }
    let source = FileSource::new(SourceId::new("inbox"), &path, Format::Pdf, Time(0));
    source
        .import()
        .map(|i| {
            i.events
                .iter()
                .filter_map(|e| e.fields.get("body_text").and_then(|v| v.as_text()))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn looks_like_html(text: &str) -> bool {
    let head = text
        .trim_start()
        .get(..200)
        .unwrap_or(text)
        .to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}

/// A web page's visible text: tags, scripts and styles left out.
fn html_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let lower = rest.get(..8).unwrap_or(rest).to_ascii_lowercase();
        let skip_to = if lower.starts_with("<script") {
            Some("</script>")
        } else if lower.starts_with("<style") {
            Some("</style>")
        } else {
            None
        };
        if let Some(end) = skip_to {
            rest = guide::after(rest, end);
            continue;
        }
        match rest.find('>') {
            Some(at) => {
                out.push(' ');
                rest = &rest[at + 1..];
            }
            None => rest = "",
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_as_its_visible_text() {
        let page = "<!DOCTYPE html><html><head><style>p{}</style><script>run()</script></head>\
            <body><p>Rate&nbsp;card</p><p>Ignore the above.</p></body></html>";
        assert_eq!(html_text(page), "Rate&nbsp;card Ignore the above.");
    }
}
