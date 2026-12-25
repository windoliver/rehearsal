//! Exact, field-specific record identifiers shared by intake, the map and the weekly note.
//! A channel, file or thread is never a sender handle. No address is opened or fetched.

use crate::world_import::{ConfirmedIdentifier, RecordIdentifier};
use kernel::nouns::Event;
use kernel::schema::Schema;
use kernel::schema::records::{DOCUMENT, EVENT, MESSAGE};
use sources::files::quoted::above_quote;
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

pub const FIELDS: &[&str] = &[
    "channel_id",
    "series",
    "thread_id",
    "tracker_id",
    "file_address",
    "link_address",
];

pub fn supported(field: &str) -> bool {
    FIELDS.contains(&field)
}

/// A thing that two records can both hold, in the order a label names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    Channel,
    File,
    Link,
    Series,
    Subject,
}

impl What {
    /// What the identifier in `field` names. A tracker number is one entity's own.
    pub fn of(field: &str) -> Option<What> {
        Some(match field {
            "channel_id" => What::Channel,
            "file_address" => What::File,
            "link_address" => What::Link,
            "series" => What::Series,
            _ => return None,
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            What::Channel => "channel",
            What::File => "file",
            What::Link => "link",
            What::Series => "meeting series",
            What::Subject => "subject",
        }
    }
}

fn text<'a>(e: &'a Event, field: &str) -> Option<&'a str> {
    e.fields
        .get(field)?
        .as_text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// The web addresses a text states, as it has them. An address is ASCII, so it ends at
/// the first character that is not, or that no address holds. A full stop or bracket
/// that closes the sentence around it is not part of it.
pub fn addresses(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| !c.is_ascii_graphic() || "<>\"`{}|\\^[]".contains(c))
            .unwrap_or(tail.len());
        let mut url = &tail[..end];
        loop {
            let bare = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
            let bare = match bare.strip_suffix(')') {
                Some(open) if bare.matches('(').count() < bare.matches(')').count() => open,
                _ => bare,
            };
            if bare == url {
                break;
            }
            url = bare;
        }
        if ["http://", "https://"].iter().any(|scheme| {
            url.strip_prefix(scheme)
                .is_some_and(|host| !host.is_empty())
        }) {
            out.push(url);
        }
        rest = &tail[end..];
    }
    out
}

/// Use the complete name for matching, even if the card shortens it for display.
pub fn files(e: &Event) -> impl Iterator<Item = String> + '_ {
    let attached = text(e, "attachments")
        .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(s).ok())
        .unwrap_or_default();
    let own = (e.kind.as_str() == DOCUMENT)
        .then(|| text(e, "title"))
        .flatten();
    attached
        .into_iter()
        .filter_map(|a| a["name"].as_str().map(str::to_owned))
        .chain(own.map(str::to_owned))
        .filter(|name| !name.trim().is_empty())
}

/// Only addresses in what the record says, never its envelope or routing fields. One in an
/// earlier message that a reply quotes, or in a meeting's joining details, is not its own.
/// A chat writes the "&" of an address as "&amp;".
pub fn links(e: &Event) -> impl Iterator<Item = Cow<'_, str>> {
    let chat = chat(e).is_some();
    [
        "subject",
        "title",
        "body_text",
        "location",
        "memo",
        "url",
        "link",
    ]
    .into_iter()
    .filter_map(|field| {
        let said = text(e, field)?;
        Some(if field == "body_text" {
            above_quote(said)
        } else {
            said
        })
    })
    .flat_map(addresses)
    .map(move |url| {
        if chat && url.contains("&amp;") {
            Cow::Owned(url.replace("&amp;", "&"))
        } else {
            Cow::Borrowed(url)
        }
    })
    .chain(text(e, "link_address").map(Cow::Borrowed))
}

/// The chat thread a message is in. A chat message names only who wrote it, and whoever is
/// in its thread can read it. Mail has a subject and names everyone it is for.
pub fn chat_thread(e: &Event) -> Option<&str> {
    let chat = e.kind.as_str() == MESSAGE && text(e, "subject").is_none();
    // Some imports give every message of a channel one thread, with the channel's name.
    let own = |thread: &&str| text(e, "channel_id") != Some(*thread);
    text(e, "thread_id").filter(own).filter(|_| chat)
}

/// The chat a message was said in, by its id.
pub fn chat(e: &Event) -> Option<&str> {
    text(e, "channel_id").filter(|_| e.kind.as_str() == MESSAGE)
}

/// What that chat is called. Slack starts the id of one between two people with a D, and
/// it has no name of its own.
pub fn chat_name(e: &Event) -> Option<&str> {
    let id = chat(e)?;
    text(e, "channel_name").or(id.starts_with('D').then_some(DIRECT))
}

/// What a chat between two people is called.
pub const DIRECT: &str = "Direct messages";

/// Installed pack keys predate account scopes. A card statement with no account
/// only matches records that have no account either.
type Scope<'a> = Option<(&'a str, &'a str)>;
type Owners<'a> = HashMap<Scope<'a>, Option<&'a str>>;

fn scope<'a>(source: &'a str, account: &'a str) -> (&'a str, &'a str) {
    if account.is_empty() {
        ("", "")
    } else {
        (source, account)
    }
}

/// Each route on the record is a separate namespace for identifiers.
pub fn routes(e: &Event) -> BTreeSet<(String, String)> {
    if let Some(via) = text(e, "seen_via") {
        let Ok(lines) = serde_json::from_str::<Vec<ingest::Line>>(via) else {
            return BTreeSet::new();
        };
        if !lines.is_empty() {
            return lines
                .into_iter()
                .map(|l| (l.source, l.account_id))
                .collect();
        }
    }
    BTreeSet::from([(
        text(e, "source").unwrap_or("Observed records").to_owned(),
        String::new(),
    )])
}

/// A second claimant makes this (field, value) ambiguous even for the first owner.
pub struct Index<'a> {
    tracker_events: BTreeSet<&'a str>,
    owners: HashMap<&'a str, HashMap<&'a str, Owners<'a>>>,
}

impl<'a> Index<'a> {
    pub fn new(schema: &'a Schema) -> Self {
        let tracker_events = schema
            .kinds
            .values()
            .filter(|kind| kind.keys.iter().any(|key| key == "tracker_id"))
            .flat_map(|kind| kind.events.keys().map(|event| event.as_str()))
            .collect();
        Self {
            tracker_events,
            owners: HashMap::new(),
        }
    }

    /// A calendar recurrence is a rule like "weekly",
    /// so only the exact event title can stand in for a missing series identifier.
    pub fn visit(
        &self,
        e: &Event,
        wants: impl Fn(&str) -> bool,
        mut see: impl FnMut(&'static str, &str),
    ) {
        for &field in FIELDS {
            if !wants(field) {
                continue;
            }
            let explicit = text(e, field);
            if let Some(value) = explicit
                && field != "link_address"
            {
                see(field, value);
            }
            match field {
                "series" if e.kind.as_str() == EVENT && explicit.is_none() => {
                    if let Some(title) = text(e, "title") {
                        see(field, title);
                    }
                }
                // Tracker exports put the key in the subject of a pack event.
                // Only kinds declaring that key can read their events this way.
                "tracker_id"
                    if explicit.is_none() && self.tracker_events.contains(e.kind.as_str()) =>
                {
                    if let Some(subject) = e.entities.first() {
                        see(field, subject.as_str());
                    }
                }
                "file_address" => {
                    if let Some(file) = text(e, "file") {
                        see(field, file);
                    }
                    for file in files(e) {
                        see(field, file.trim());
                    }
                }
                "link_address" => {
                    for url in links(e) {
                        see(field, &url);
                    }
                }
                _ => {}
            }
        }
    }

    fn claim(&mut self, field: &'a str, value: &'a str, route: Scope<'a>, id: &'a str) {
        if supported(field) {
            let owner = self
                .owners
                .entry(field)
                .or_default()
                .entry(value.trim())
                .or_default()
                .entry(route)
                .or_insert(Some(id));
            if *owner != Some(id) {
                *owner = None;
            }
        }
    }

    pub fn add_entity(&mut self, id: &'a str, entity: &'a kernel::nouns::Entity) {
        for (key, value) in &entity.keys {
            self.claim(key.rsplit(':').next().unwrap_or(key), value, None, id);
        }
    }

    pub fn add(&mut self, id: &'a str, entries: &'a [ConfirmedIdentifier]) {
        for entry in entries {
            let k = &entry.key;
            self.claim(
                &k.field,
                &k.value,
                Some(scope(&k.source, &k.account_id)),
                id,
            );
        }
    }

    pub(crate) fn claimed(&self, k: &RecordIdentifier) -> bool {
        self.owners
            .get(k.field.as_str())
            .and_then(|values| values.get(k.value.as_str()))
            .is_some_and(|owners| {
                owners.contains_key(&None)
                    || owners.contains_key(&Some(scope(&k.source, &k.account_id)))
            })
    }

    pub fn named(&self, e: &Event) -> BTreeSet<&'a str> {
        let mut found = BTreeSet::new();
        let mut via = None;
        if !self.owners.is_empty() {
            self.visit(
                e,
                |field| self.owners.contains_key(field),
                |field, value| {
                    let Some(owners) = self.owners[field].get(value) else {
                        return;
                    };
                    // If a legacy key and a scoped statement disagree, neither wins.
                    let mut claims = BTreeSet::new();
                    claims.extend(owners.get(&None).copied());
                    for (source, account) in via.get_or_insert_with(|| routes(e)).iter() {
                        claims.extend(owners.get(&Some(scope(source, account))).copied());
                    }
                    if claims.len() == 1
                        && let Some(Some(id)) = claims.first()
                    {
                        found.insert(*id);
                    }
                },
            );
        }
        found
    }
}
