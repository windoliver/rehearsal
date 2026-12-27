//! Things your records name, drafted for your yes (#184): any kind you have but a person,
//! whom World finds by address. Your agent hands drafts in, or a connected model reads new
//! records in a scheduled job. Both pass one check: every word shown is copied from a
//! stored record that no machine sent. A draft is in no forecast, prompt or card.
//!
//! Drafts quote records, so they have a table of their own. Erasing a record sweeps every
//! row that holds its ID, and the Proposed log cannot be swept. That log keeps only the
//! key of what you added or ignored.
use crate::alike::New;
use crate::identifiers::{Index, fields, files, routes};
use crate::insights::InsightDraft;
use crate::interview::slug;
use crate::world_import::{ConfirmedIdentifier, RecordIdentifier};
use crate::{Intake, sources};
use anyhow::{Context, Result, ensure};
use gateway::{Answer, Content, Failure, Kind, Outcome, Prompt, Refusal, Request, Tier};
use ingest::Senders;
use kernel::ledger::digest;
use kernel::nouns::{Event, KindId, Time, Value, namespace_of};
use kernel::schema::KindDef;
use kernel::schema::records::TRANSACTION;
use schemars::{JsonSchema, generate::SchemaSettings};
use scoring::observe::Automated;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The most new drafts of each type from one hand-in or one scheduled run.
pub const PER_RUN: usize = 10;
/// A scheduled run stops while this many wait for you.
pub const WAITING: usize = 30;
/// The records a draft needs behind it.
const BEHIND: usize = 2;
/// Model calls in one scheduled run, the records in each, and the characters of each.
const CALLS: usize = 4;
const BATCH: usize = 30;
const CLIP: usize = 600;

pub(crate) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS intake_drafted (
 key TEXT PRIMARY KEY, body TEXT NOT NULL, offered INTEGER NOT NULL, recorded_at INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS intake_read (record TEXT PRIMARY KEY, recorded_at INTEGER NOT NULL) STRICT;";

/// What an agent hands in: the drafts, and what the records add up to ([`crate::insights`]).
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HandIn {
    #[serde(default)]
    pub things: Vec<ThingDraft>,
    #[serde(default)]
    pub statuses: Vec<StatusDraft>,
    #[serde(default)]
    pub insights: Vec<InsightDraft>,
}

impl From<Drafting> for HandIn {
    fn from(Drafting { things, statuses }: Drafting) -> HandIn {
        HandIn {
            things,
            statuses,
            insights: vec![],
        }
    }
}

/// The drafts of a hand-in, and what a model replies with.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Drafting {
    #[serde(default)]
    pub things: Vec<ThingDraft>,
    #[serde(default)]
    pub statuses: Vec<StatusDraft>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThingDraft {
    /// One of the listed kinds.
    pub kind: String,
    /// Its name as a record writes it.
    pub name: String,
    /// One line about it, copied exactly from one of its records.
    pub summary: String,
    /// Every record that shows it.
    pub records: Vec<Cited>,
    /// Values its records hold that belong to this one thing.
    #[serde(default)]
    pub identifiers: Vec<Held>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cited {
    /// The record's ID.
    pub record: String,
    /// Words copied exactly from it.
    pub excerpt: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Held {
    /// Such as channel_id, series, thread_id, tracker_id, file_address or link_address.
    pub field: String,
    pub value: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusDraft {
    /// The name of the thing it is about, or of a person in World.
    pub about: String,
    /// The word the record uses, such as shipped, blocked, paused or cancelled. For a
    /// person, the words that say what they are working on.
    pub status: String,
    /// The record's ID.
    pub record: String,
    /// The sentence that says it, copied exactly.
    pub excerpt: String,
    /// True when the record leaves room for doubt. The user is then asked about it.
    #[serde(default)]
    pub unsure: bool,
}

/// A draft you have not decided on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thing {
    pub kind: KindId,
    pub name: String,
    pub summary: String,
    pub records: BTreeSet<String>,
    pub identifiers: BTreeSet<RecordIdentifier>,
}

impl Thing {
    /// The same however many records come in, so one you ignored stays ignored.
    fn key(&self) -> String {
        digest(&("thing", &self.kind, self.entity()))
    }

    /// Names what you review. A record or an identifier more makes another one, so you
    /// never confirm what you did not see.
    pub fn id(&self) -> String {
        digest(&("drafted", self))
    }

    /// Its entity ID once you add it.
    fn entity(&self) -> String {
        slug(&self.name)
    }

    /// What adding it would add, for the names it is compared with (#186).
    pub fn adds(&self) -> New {
        New {
            draft: self.id(),
            entity: self.entity(),
            kind: self.kind.clone(),
            name: self.name.clone(),
        }
    }
}

/// What a record said of something on its day. It is kept as that and never applied.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub status: String,
    /// When the record is dated.
    pub at: Time,
    pub source: String,
}

impl Status {
    pub fn text(&self) -> String {
        format!("Status · {}", self.status)
    }
}

/// A status to confirm, with the record quoted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    /// The entity's ID.
    pub about: String,
    pub said: Status,
    pub record: String,
    pub quote: String,
    /// It waits for your yes. What a record plainly says a person works on does not: their
    /// card shows it with the record, and you can take it back.
    #[serde(default = "asks")]
    pub ask: bool,
}

fn asks() -> bool {
    true
}

impl Said {
    /// One a day: five messages that say it is blocked are one statement.
    pub fn id(&self) -> String {
        let day = self.said.at.0.div_euclid(86_400);
        digest(&("status", &self.about, self.said.status.to_lowercase(), day))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Entry {
    Thing(Thing),
    Status(Said),
}

struct Row {
    entry: Entry,
    /// It waits for you. Otherwise it needs another record, or room under the caps.
    offered: bool,
}

/// What waits for your yes.
#[derive(Default)]
pub struct Offered {
    /// Those with the most records first.
    pub things: Vec<Thing>,
    /// The newest first.
    pub statuses: Vec<Said>,
}

impl Offered {
    /// The records behind one of them.
    pub fn behind(&self, id: &str) -> Option<BTreeSet<String>> {
        let thing = self.things.iter().find(|t| t.id() == id);
        let status = || self.statuses.iter().find(|s| s.id() == id);
        thing
            .map(|t| t.records.clone())
            .or_else(|| Some([status()?.record.clone()].into()))
    }
}

/// What became of a hand-in. It repeats no text of a record.
#[derive(Debug, Default, Serialize)]
pub struct Receipt {
    /// Names of the things that wait for you.
    pub drafted: Vec<String>,
    /// Statuses that wait for you, as `about · status`.
    pub statuses: Vec<String>,
    /// What people are working on, which their cards show already.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<String>,
    /// What records add up to, which the cards and the map show already.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub insights: Vec<String>,
    pub skipped: Vec<String>,
}

/// The shape of `things`, `statuses` or `insights` in a hand-in, as an agent's tool describes it.
pub fn shape(field: &str) -> serde_json::Value {
    let settings = SchemaSettings::draft2020_12().with(|s| s.inline_subschemas = true);
    let handed = settings.into_generator().into_root_schema_for::<HandIn>();
    let mut list = handed.as_value()["properties"][field].clone();
    list["maxItems"] = PER_RUN.into();
    list
}

pub fn drafting_prompt() -> Prompt {
    Prompt {
        name: "intake/things".into(),
        version: 1,
        kind: Kind::Extraction,
        tier: Tier::Small,
        max_tokens: 4000,
        instructions: "List the things these records name that fit one of the kinds listed \
            first. Name each thing as a record writes it and cite every record that shows it, \
            by its ID. Copy the summary and every excerpt exactly from a record. Give an \
            identifier only when it belongs to this one thing, as a channel of its own does. \
            List a status only when a record says in so many words that the thing is, for \
            example, shipped, blocked, paused or cancelled, and list that thing too. Never \
            list a person, a greeting or a general topic. Return empty lists when unsure."
            .into(),
    }
}

pub(crate) fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// What a record says, a field at a time. Never its envelope.
pub(crate) fn says(e: &Event) -> impl Iterator<Item = String> + '_ {
    ["subject", "title", "body_text", "location", "memo"]
        .into_iter()
        .filter_map(|field| e.fields.get(field).and_then(Value::as_text))
        .map(flat)
        .chain(files(e).map(|name| flat(&name)))
        .filter(|text| !text.is_empty())
}

/// When a record is dated. An all-day meeting has a day and no time, which a screen reads
/// from the last second of that day in UTC, as it does a due date.
fn said_at(e: &Event) -> Time {
    match e.fields.get("all_day") {
        Some(Value::Bool(true)) => Time(e.at.0.div_euclid(86_400) * 86_400 + 86_399),
        _ => e.at,
    }
}

fn quotes(e: &Event, excerpt: &str) -> bool {
    !excerpt.is_empty() && says(e).any(|text| text.contains(excerpt))
}

/// Whether `text` holds `name` as whole words: "delivery" does not hold "eli".
pub fn holds(text: &str, name: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(name).any(|(at, _)| {
        let (before, after) = (&text[..at], &text[at + name.len()..]);
        !word(before.chars().next_back()) && !word(after.chars().next())
    })
}

/// The records a draft may cite.
pub(crate) struct Desk<'a> {
    records: BTreeMap<&'a str, &'a Event>,
    pub(crate) index: Index<'a>,
    /// What notices name. World drafts those from the notices, under an id they share.
    noticed: BTreeSet<String>,
}

impl<'a> Desk<'a> {
    pub(crate) fn new(i: &'a Intake<'_>, records: &'a [Event]) -> Result<Self> {
        let automated = Automated::new(Senders::open(i.db)?.overrules()?);
        Ok(Self {
            records: records
                .iter()
                .filter(|e| !e.fields.contains_key("record") && !automated.is(e))
                .map(|e| (e.id.as_str(), e))
                .collect(),
            index: i.record_index(),
            noticed: records
                .iter()
                .filter_map(|e| e.fields.get(crate::named::NAMED)?.as_text())
                .map(privacy::handle)
                .collect(),
        })
    }

    /// Whether the record is still here and still has these words.
    pub(crate) fn says(&self, record: &str, words: &str) -> bool {
        self.records.get(record).is_some_and(|e| quotes(e, words))
    }

    pub(crate) fn cited(&self, record: &str, excerpt: &str) -> Result<&'a Event> {
        let e = *self
            .records
            .get(record)
            .with_context(|| format!("Record {record} is not stored, or a machine sent it"))?;
        ensure!(
            quotes(e, &flat(excerpt)),
            "The excerpt is not in record {record}"
        );
        Ok(e)
    }

    /// An identifier with the source and account of the records that hold it.
    fn held(&self, kind: &KindDef, cited: &[&Event], key: &Held) -> Result<Vec<RecordIdentifier>> {
        let Held { field, value } = key;
        ensure!(
            fields(kind).any(|f| f == field),
            "{} has no identifier {field}",
            kind.kind
        );
        let mut found = vec![];
        for e in cited {
            let mut here = false;
            self.index
                .visit(e, |f| f == field, |_, v| here |= v == value.trim());
            for (source, account_id) in here.then(|| routes(e)).into_iter().flatten() {
                found.push(RecordIdentifier {
                    source,
                    account_id,
                    field: field.clone(),
                    value: value.trim().to_owned(),
                });
            }
        }
        ensure!(!found.is_empty(), "None of its records has {field} {value}");
        Ok(found)
    }

    /// A record as a model reads it.
    fn page(&self, e: &Event) -> String {
        let words = says(e).collect::<Vec<_>>().join("\n");
        let mut out = format!("{}\n{}", e.at, clip(&words, CLIP));
        self.index.visit(
            e,
            |_| true,
            |field, value| {
                if out.len() < 2 * CLIP {
                    out += &format!("\n{field}: {}", clip(value, CLIP));
                }
            },
        );
        out
    }
}

impl Intake<'_> {
    /// The kinds a draft can have: all but people, and none of an archived pack.
    fn draftable(&self) -> Result<Vec<&KindDef>> {
        let archived = self.db.archived_packs()?;
        let kinds = self.schema.kinds.values().filter(|k| {
            let id = k.kind.as_str();
            id.rsplit('/').next() != Some("person")
                && namespace_of(id).is_none_or(|pack| !archived.contains(pack))
        });
        Ok(kinds.collect())
    }

    fn rows(&self) -> Result<BTreeMap<String, Row>> {
        let rows: Vec<(String, String, bool)> = self.db.read_sql(|c| {
            c.prepare("SELECT key, body, offered FROM intake_drafted")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })?;
        rows.into_iter()
            .map(|(key, body, offered)| {
                let entry = serde_json::from_str(&body)?;
                Ok((key, Row { entry, offered }))
            })
            .collect()
    }

    fn keep(&self, rows: &BTreeMap<String, Row>) -> Result<()> {
        let rows = rows
            .iter()
            .map(|(key, row)| Ok((key, serde_json::to_string(&row.entry)?, row.offered)))
            .collect::<Result<Vec<_>>>()?;
        self.db.write_sql(|tx| {
            for (key, body, offered) in &rows {
                tx.execute(
                    "INSERT OR REPLACE INTO intake_drafted VALUES (?1, ?2, ?3, ?4)",
                    (key, body, offered, self.now.0),
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    fn in_world(&self, t: &Thing) -> bool {
        let name = t.name.to_lowercase();
        self.profiles.contains_key(&t.entity())
            || self
                .profiles
                .values()
                .any(|p| p.name.to_lowercase() == name)
    }

    /// A draft as the records and World are now. `None` while it cannot be shown.
    fn current(&self, desk: &Desk, entry: Entry) -> Result<Option<Entry>> {
        Ok(match entry {
            Entry::Thing(mut t) => {
                t.records.retain(|r| desk.records.contains_key(r.as_str()));
                // Another card may have taken it since.
                t.identifiers.retain(|key| !desk.index.claimed(key));
                let show = t.records.len() >= BEHIND
                    && t.records.iter().any(|r| desk.says(r, &t.summary))
                    && self.draftable()?.iter().any(|k| k.kind == t.kind)
                    && !self.in_world(&t)
                    && !desk.noticed.contains(&privacy::handle(&t.name));
                show.then_some(Entry::Thing(t))
            }
            Entry::Status(s) => {
                let show = desk.says(&s.record, &s.quote) && self.profiles.contains_key(&s.about);
                show.then_some(Entry::Status(s))
            }
        })
    }

    /// What records said of an entity and of each one merged into it, as you confirmed it.
    /// The newest comes first.
    pub fn statuses_of(&self, id: &str) -> Vec<Status> {
        let merged = self.merged.iter().filter(|(_, into)| *into == id);
        let all = std::iter::once(id).chain(merged.map(|(alias, _)| alias.as_str()));
        let all = all.filter_map(|id| self.profiles.get(id));
        let mut out: Vec<_> = all.flat_map(|p| p.statuses.iter().cloned()).collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.at));
        out
    }

    /// The statements on its card that you confirmed from records: what each says, when
    /// and its source.
    pub fn confirmed_of(&self, id: &str) -> Vec<(String, Time, String)> {
        let statuses = self.statuses_of(id).into_iter();
        let statuses = statuses.map(|s| (s.text(), s.at, s.source));
        let identifiers = self.identifiers_of(id).into_iter();
        let identifiers = identifiers.map(|i| (i.text(), i.since, i.key.source));
        statuses.chain(identifiers).collect()
    }

    /// What records say people are working on, as an agent handed it in, each with the card
    /// it is for. The newest comes first. What waits for your yes is not among them.
    pub fn doing(&self) -> Result<Vec<(&str, Said)>> {
        let mut said: Vec<Said> = self
            .rows()?
            .into_values()
            .filter_map(|row| match row.entry {
                Entry::Status(s) if row.offered && !s.ask => Some(s),
                _ => None,
            })
            .collect();
        if said.is_empty() {
            return Ok(Vec::new());
        }
        let (past, records) = (self.past_drafts()?, self.records()?);
        let desk = Desk::new(self, &records)?;
        said.retain(|s| !past.contains(&s.id()) && desk.says(&s.record, &s.quote));
        said.sort_by_key(|s| std::cmp::Reverse(s.said.at));
        let card = |s: Said| {
            let card = self.merged.get(&s.about).unwrap_or(&s.about);
            let (id, _) = self.profiles.get_key_value(card)?;
            Some((id.as_str(), s))
        };
        Ok(said.into_iter().filter_map(card).collect())
    }

    /// The drafts that wait for you. A status waits until its thing is in World.
    pub fn offered(&self, records: &[Event]) -> Result<Offered> {
        let mut out = Offered::default();
        let mut rows = self.rows()?;
        rows.retain(|_, row| row.offered);
        if rows.is_empty() {
            return Ok(out);
        }
        let past = self.past_drafts()?;
        let desk = Desk::new(self, records)?;
        for (key, row) in rows {
            if past.contains(&key) {
                continue;
            }
            match self.current(&desk, row.entry)? {
                Some(Entry::Thing(t)) => out.things.push(t),
                Some(Entry::Status(s)) if s.ask => out.statuses.push(s),
                Some(Entry::Status(_)) | None => {}
            }
        }
        out.things
            .sort_by(|a, b| (b.records.len(), &a.name).cmp(&(a.records.len(), &b.name)));
        out.statuses.sort_by_key(|s| std::cmp::Reverse(s.said.at));
        Ok(out)
    }

    /// `exact` refuses a draft with anything that does not check out. Otherwise what does
    /// check out is kept, as for a model's reply.
    fn thing(&self, desk: &Desk, draft: ThingDraft, exact: bool) -> Result<Thing> {
        fn pick<T>(found: Result<T>, exact: bool) -> Result<Option<T>> {
            match found {
                Err(_) if !exact => Ok(None),
                found => found.map(Some),
            }
        }
        let kinds = self.draftable()?;
        let mut named = kinds.iter().filter(|k| {
            let id = k.kind.as_str();
            id == draft.kind || id.rsplit('/').next() == Some(&*draft.kind)
        });
        let kind = named.next().filter(|_| named.next().is_none());
        let kind = kind.with_context(|| format!("No one kind is {}", draft.kind))?;
        let (name, summary) = (flat(&draft.name), flat(&draft.summary));
        let mut cited = vec![];
        for c in &draft.records {
            cited.extend(pick(desk.cited(&c.record, &c.excerpt), exact)?);
        }
        let lower = name.to_lowercase();
        ensure!(
            !name.is_empty()
                && name.chars().count() <= 120
                && cited
                    .iter()
                    .any(|e| says(e).any(|text| holds(&text.to_lowercase(), &lower))),
            "Name it as one of its records does: {name}"
        );
        ensure!(
            summary.chars().count() <= 240 && cited.iter().any(|e| quotes(e, &summary)),
            "Copy the summary of {name} from one of its records, in up to 240 characters"
        );
        let mut identifiers = BTreeSet::new();
        for key in &draft.identifiers {
            let held = pick(desk.held(kind, &cited, key), exact)?;
            identifiers.extend(held.into_iter().flatten());
        }
        Ok(Thing {
            kind: kind.kind.clone(),
            name,
            summary,
            records: cited.iter().map(|e| e.id.to_string()).collect(),
            identifiers,
        })
    }

    /// `things` are the entity IDs that drafts will have.
    fn status(&self, desk: &Desk, draft: StatusDraft, things: &BTreeSet<String>) -> Result<Said> {
        let about = flat(&draft.about);
        let id = match self.card_named(&about) {
            Some(id) => id.to_owned(),
            None => slug(&about),
        };
        let kind = self.profiles.get(&id).map(|p| p.entity.kind.as_str());
        ensure!(
            kind.is_some() || things.contains(&id),
            "{about} is not in World or a draft"
        );
        let person = kind.is_some_and(|kind| kind.ends_with("/person"));
        let limit = if person { 120 } else { 40 };
        let e = desk.cited(&draft.record, &draft.excerpt)?;
        let (status, quote) = (flat(&draft.status), flat(&draft.excerpt));
        ensure!(
            !status.is_empty()
                && status.chars().count() <= limit
                && quote.chars().count() <= 300
                && holds(&quote.to_lowercase(), &status.to_lowercase()),
            "Quote the sentence that says {about} is {status}, in up to 300 characters, and \
             copy the status from it in up to {limit}"
        );
        Ok(Said {
            about: id,
            said: Status {
                status,
                at: said_at(e),
                source: sources(e).into_iter().next().unwrap_or_default(),
            },
            record: e.id.to_string(),
            quote,
            ask: draft.unsure || !person,
        })
    }

    fn take(&self, desk: &Desk, drafting: Drafting, exact: bool) -> Result<Receipt> {
        let past = self.past_drafts()?;
        let mut rows = self.rows()?;
        let mut out = Receipt::default();
        let mut changed = BTreeMap::new();
        for draft in drafting.things {
            let mut t = match self.thing(desk, draft, exact) {
                Err(_) if !exact => continue,
                found => found?,
            };
            let key = t.key();
            let why = if past.contains(&key) {
                Some("you decided on it before")
            } else if self.in_world(&t) {
                Some("already in World")
            } else if desk.noticed.contains(&privacy::handle(&t.name)) {
                Some("World drafts it from its notices")
            } else {
                None
            };
            if let Some(why) = why {
                out.skipped.push(format!("{} · {why}", t.name));
                continue;
            }
            let mut offered = exact;
            if let Some(row) = rows.remove(&key) {
                offered |= row.offered;
                if let Entry::Thing(old) = row.entry {
                    t.records.extend(old.records);
                    t.identifiers.extend(old.identifiers);
                }
            }
            ensure!(
                !exact || t.records.len() >= BEHIND,
                "Cite two or more records for {}",
                t.name
            );
            out.drafted.push(t.name.clone());
            let entry = Entry::Thing(t);
            rows.insert(
                key.clone(),
                Row {
                    entry: entry.clone(),
                    offered,
                },
            );
            changed.insert(key, Row { entry, offered });
        }
        let things = rows.values().filter_map(|row| match &row.entry {
            Entry::Thing(t) => Some(t.entity()),
            Entry::Status(_) => None,
        });
        let things = things.collect();
        for draft in drafting.statuses {
            let s = match self.status(desk, draft, &things) {
                Err(_) if !exact => continue,
                found => found?,
            };
            let (id, label) = (s.id(), format!("{} · {}", s.about, s.said.status));
            if past.contains(&id) {
                out.skipped
                    .push(format!("{label} · you decided on it before"));
                continue;
            }
            if s.ask {
                out.statuses.push(label);
            } else {
                out.shown.push(label);
            }
            // The first record to say it that day is the one quoted.
            if !rows.contains_key(&id) {
                let entry = Entry::Status(s);
                changed.insert(
                    id,
                    Row {
                        entry,
                        offered: exact,
                    },
                );
            }
        }
        self.keep(&changed)?;
        Ok(out)
    }

    /// Your agent's drafts. One that does not check out refuses them all, so the agent can
    /// correct it. Nothing is added to World. An insight shows at once on the cards it is
    /// about, with the records behind it, and you can take it back.
    pub fn hand_in(&self, handed: impl Into<HandIn>) -> Result<Receipt> {
        let HandIn {
            things,
            statuses,
            insights,
        } = handed.into();
        let sizes = [things.len(), statuses.len(), insights.len()];
        ensure!(
            sizes.iter().any(|n| *n > 0) && sizes.iter().all(|n| *n <= PER_RUN),
            "Hand in up to {PER_RUN} things, {PER_RUN} statuses and {PER_RUN} insights at a time"
        );
        let records = self.records()?;
        let desk = Desk::new(self, &records)?;
        let mut concluded = Receipt::default();
        let insights = self.conclude(&desk, insights, &mut concluded)?;
        let mut out = self.take(&desk, Drafting { things, statuses }, true)?;
        self.keep_insights(insights)?;
        out.insights = concluded.insights;
        out.skipped.extend(concluded.skipped);
        Ok(out)
    }

    /// Let a model draft from the records it has not read, a few calls at a time. What the
    /// reply has wrong is left out. A refused source waits for the next run, and a spent
    /// budget ends this one.
    pub fn draft_with(
        &self,
        mut call: impl FnMut(&Request) -> Result<Answer<Drafting>, Refusal>,
    ) -> Result<()> {
        let records = self.records()?;
        let waiting = self.offered(&records)?;
        let waiting = waiting.things.len() + waiting.statuses.len();
        if waiting >= WAITING {
            return Ok(());
        }
        let desk = Desk::new(self, &records)?;
        let kinds = self.draftable()?;
        let kinds: Vec<_> = kinds
            .iter()
            .map(|k| format!("{} · {}", k.kind, k.about))
            .collect();
        let read: BTreeSet<String> = self.db.read_sql(|c| {
            c.prepare("SELECT record FROM intake_read")?
                .query_map([], |r| r.get(0))?
                .collect()
        })?;
        // A prompt takes the strictest rule of its sources, so only records of the same ones
        // share it. The newest records come first, and sources take turns.
        let mut unread: BTreeMap<BTreeSet<String>, Vec<&Event>> = BTreeMap::new();
        for e in records.iter().rev() {
            if desk.records.contains_key(e.id.as_str())
                && !read.contains(e.id.as_str())
                && e.kind.as_str() != TRANSACTION
                && says(e).next().is_some()
            {
                unread.entry(sources(e)).or_default().push(e);
            }
        }
        let mut batches: Vec<_> = unread
            .iter()
            .flat_map(|(from, events)| {
                let batches = events.chunks(BATCH).enumerate();
                batches.map(move |(turn, batch)| (turn, from, batch))
            })
            .collect();
        batches.sort_by_key(|(turn, from, _)| (*turn, *from));
        let mut refused = BTreeSet::new();
        let mut calls = 0;
        for (_, from, batch) in batches {
            if calls == CALLS {
                break;
            }
            if refused.contains(from) {
                continue;
            }
            calls += 1;
            let mut request = Request::new(drafting_prompt().name, 0)
                .with(Content::own(format!("Kinds:\n{}", kinds.join("\n"))));
            for e in batch {
                let mut text = desk.page(e);
                for source in from {
                    let text = std::mem::take(&mut text);
                    request =
                        request.with(Content::record(source.as_str().into(), e.id.as_str(), text));
                }
            }
            match call(&request).map(|answer| answer.outcome) {
                Ok(Outcome::Value(drafting)) => {
                    self.take(&desk, drafting, false)?;
                }
                Err(Refusal::NeedsBudget { .. }) => break,
                Ok(Outcome::Failed(why))
                    if !why.iter().any(|f| matches!(f, Failure::Transport(_))) =>
                {
                    // A reply that cannot be read would fail on every run and hold back the
                    // records after it.
                }
                _ => {
                    refused.insert(from);
                    continue;
                }
            }
            self.db.write_sql(|tx| {
                for e in batch {
                    tx.execute(
                        "INSERT OR IGNORE INTO intake_read VALUES (?1, ?2)",
                        (e.id.as_str(), self.now.0),
                    )?;
                }
                Ok(())
            })?;
        }
        self.offer(&desk, WAITING - waiting)
    }

    /// Show you what a model drafted: up to [`PER_RUN`] of each type, those with the most
    /// records first. The rest wait for the next run.
    fn offer(&self, desk: &Desk, mut room: usize) -> Result<()> {
        let past = self.past_drafts()?;
        let (mut things, mut statuses) = (vec![], vec![]);
        for (key, row) in self.rows()? {
            if row.offered || past.contains(&key) {
                continue;
            }
            // A status is hidden until its thing is in World, and shows as soon as it is.
            if let Entry::Status(s) = &row.entry {
                if desk.says(&s.record, &s.quote) {
                    statuses.push((1, key, row));
                }
            } else if let Some(Entry::Thing(t)) = self.current(desk, row.entry.clone())? {
                things.push((t.records.len(), key, row));
            }
        }
        let mut shown = BTreeMap::new();
        for mut drafts in [things, statuses] {
            drafts.sort_by_key(|(records, _, _)| std::cmp::Reverse(*records));
            for (_, key, mut row) in drafts.into_iter().take(PER_RUN.min(room)) {
                room -= 1;
                row.offered = true;
                shown.insert(key, row);
            }
        }
        self.keep(&shown)
    }

    fn decide(&self, key: &str, action: &str) -> Result<()> {
        self.append(key, None, action)?;
        self.db
            .write_sql(|tx| tx.execute("DELETE FROM intake_drafted WHERE key = ?1", [key]))?;
        Ok(())
    }

    /// Add a drafted thing, or put a status on its card. Returns the new entity's ID.
    pub(crate) fn confirm_offered(&mut self, id: &str) -> Result<Option<String>> {
        let records = self.records()?;
        let offered = self.offered(&records)?;
        if let Some(t) = offered.things.iter().find(|t| t.id() == id) {
            let behind = records
                .iter()
                .filter(|e| t.records.contains(e.id.as_str()))
                .flat_map(sources)
                .collect::<BTreeSet<_>>();
            let identifiers = t.identifiers.iter().cloned();
            let identifiers: Vec<ConfirmedIdentifier> =
                identifiers.map(|key| key.stated(self.now)).collect();
            let entity = t.entity();
            self.save_profile(serde_json::from_value(serde_json::json!({
                "entity": {"id": entity, "kind": t.kind, "keys": {}, "stated": {}},
                "name": t.name,
                "description": t.summary,
                "sources": behind,
                "identifiers": identifiers,
            }))?)?;
            self.decide(&t.key(), "confirm")?;
            return Ok(Some(entity));
        }
        let s = offered
            .statuses
            .iter()
            .find(|s| s.id() == id)
            .context("No such pending draft. If the records changed, review it again")?;
        let card = self.merged.get(&s.about).unwrap_or(&s.about);
        let mut p = self.profiles[card].clone();
        if !p.sources.contains(&s.said.source) {
            p.sources.push(s.said.source.clone());
        }
        p.statuses.push(s.said.clone());
        p.statuses.sort_by_key(|s| s.at);
        self.save_profile(p)?;
        self.decide(&s.id(), "confirm")?;
        Ok(None)
    }

    /// Whether `id` was a draft that waited for you. It is not drafted again.
    pub(crate) fn ignore_offered(&self, id: &str) -> Result<bool> {
        let offered = self.offered(&self.records()?)?;
        let thing = offered.things.iter().find(|t| t.id() == id);
        let key = thing.map(Thing::key).or_else(|| {
            let status = offered.statuses.iter().find(|s| s.id() == id);
            status.map(Said::id)
        });
        let key = match key {
            Some(key) => Some(key),
            None => {
                let mut shown = self.doing()?.into_iter().map(|(_, s)| s.id());
                shown.find(|s| s == id)
            }
        };
        if let Some(key) = &key {
            self.decide(key, "ignore")?;
        }
        Ok(key.is_some())
    }
}
