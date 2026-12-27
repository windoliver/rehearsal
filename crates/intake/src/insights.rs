//! What records add up to. A record says what happened; an insight says what it tells you of
//! somebody or something: how they work, what they are after now, where a project stands, how
//! two of them relate. Your agent hands one in, in its own words, with the records behind it.
//!
//! The words are not copied, so the check is on what they rest on: two or more stored records
//! that no machine sent, each quoted exactly, each tied to what the insight is about. How
//! somebody works is read only from what they wrote or said themselves, on two or more days.
//! There is one insight for each topic of a card, so a new one takes the place of the last
//! and a card never grows into a list. None of them reaches a forecast or a prompt.
//!
//! They have a table of their own, for the reason drafts do: it holds the IDs of the records
//! and quotes them, so erasing a record sweeps its row.
use crate::Intake;
use crate::things::{Cited, Desk, Receipt, flat, holds, says};
use anyhow::{Context, Result, ensure};
use kernel::ledger::digest;
use kernel::nouns::{Event, Span, Time, Value};
use schemars::JsonSchema;
use scoring::observe::{Handles, is_from_self};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The records an insight needs behind it, and the days they are from when it says how
/// somebody is.
const BEHIND: usize = 2;
const SAYS: usize = 240;
const SHORT: usize = 40;
const EXCERPT: usize = 300;
const DAY: i64 = 86_400;
/// The user, as the other end of an insight.
const YOU: &str = "you";

/// Each end has its own column: erasing an entity takes the rows that hold its ID as a value.
pub(crate) const TABLES: &str = "
CREATE TABLE IF NOT EXISTS intake_insights (
 key TEXT PRIMARY KEY, about TEXT NOT NULL, other TEXT, body TEXT NOT NULL, recorded_at INTEGER NOT NULL
) STRICT;";

/// What an insight tells of its subject.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// A person: what they are responsible for, and what people come to them for.
    Role,
    /// A person: what they are trying to get done now, and why. Not a list of tasks.
    Focus,
    /// A person: how they work, as what they do in which situation. Never a type, a label or
    /// a diagnosis.
    Style,
    /// A person: what they care about, as what they push for or come back to.
    Cares,
    /// Anything else: what it is for.
    Purpose,
    /// Anything else: where it stands now.
    State,
    /// Anything else: what could stop it.
    Risk,
    /// Either: how it and `with` relate. With you, what it means for the user.
    Between,
}

impl Topic {
    fn is_of(self, person: bool) -> bool {
        match self {
            Topic::Role | Topic::Focus | Topic::Style | Topic::Cares => person,
            Topic::Purpose | Topic::State | Topic::Risk => !person,
            Topic::Between => true,
        }
    }

    /// It says how somebody is, so one day or somebody else's word is not enough for it.
    fn is_character(self) -> bool {
        matches!(self, Topic::Style | Topic::Cares)
    }

    /// What it says changes with the work, not with who somebody is.
    pub fn moves(self) -> bool {
        matches!(self, Topic::Focus | Topic::State | Topic::Risk)
    }

    /// How long after its newest record it is still shown.
    fn stands(self) -> Span {
        Span(DAY * if self.moves() { 45 } else { 180 })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InsightDraft {
    /// The name or the ID of a person or a thing in World.
    pub about: String,
    pub topic: Topic,
    /// For `between`: the name of the other one, or "you" for the user. The sentence reads
    /// from `about` to it.
    #[serde(default)]
    pub with: Option<String>,
    /// What the records add up to, in your own words: one or two plain sentences of up to 240
    /// characters. No list, and no sentence copied from a record.
    pub says: String,
    /// The same in up to 40 characters, for the map. About 30 of them show under a name. For
    /// `between`, words that stand on a line from `about` to the other one, such as "reviews
    /// the plans of".
    pub short: String,
    /// Two or more records that show it, each with the words that do.
    pub records: Vec<Cited>,
}

/// An insight as it is kept, about the entities by ID.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Insight {
    pub about: String,
    pub topic: Topic,
    /// The other entity. None with [`Topic::Between`] is you.
    pub with: Option<String>,
    pub says: String,
    pub short: String,
    pub records: Vec<Cited>,
    /// When the newest of its records is dated.
    pub at: Time,
}

impl Insight {
    /// Names what you take back. Other words on the same topic make another one.
    pub fn id(&self) -> String {
        digest(&("insight", &self.about, self.topic, &self.with, &self.says))
    }

    /// One place on a card. Two entities relate in one way, whichever of them comes first.
    fn place(&self) -> String {
        let mut ends = [Some(&self.about), self.with.as_ref()];
        ends.sort();
        digest(&("insight about", self.topic, ends))
    }
}

/// Whom a record is by, and whom it ties.
struct Ties<'a> {
    handles: Handles,
    i: &'a Intake<'a>,
}

impl Ties<'_> {
    fn is(&self, handle: &str, card: &str) -> bool {
        self.handles
            .owner(handle)
            .is_some_and(|id| id.as_str() == card)
    }

    /// They wrote it, or speak in it.
    fn by(&self, e: &Event, card: &str) -> bool {
        let wrote = || privacy::author(e).is_some_and(|who| self.is(&who, card));
        !is_from_self(e) && wrote()
            || crate::transcript::speakers(e)
                .iter()
                .any(|s| self.is(&s.key, card))
    }

    /// The chats and threads of these records.
    fn places<'e>(cited: impl Iterator<Item = &'e Event>) -> BTreeSet<&'e str> {
        let fields = ["channel_id", "thread_id"];
        cited
            .flat_map(|e| fields.map(|f| e.fields.get(f)))
            .filter_map(|v| match v {
                Some(Value::Text(place)) if !place.is_empty() => Some(place.as_str()),
                _ => None,
            })
            .collect()
    }

    /// It is by them, to them, or names them.
    fn holds(&self, desk: &Desk, e: &Event, card: &str) -> bool {
        let name = self.i.profiles[card].name.to_lowercase();
        self.by(e, card)
            || privacy::others(e).iter().any(|who| self.is(who, card))
            || desk.index.named(e).contains(card)
            || says(e).any(|text| holds(&text.to_lowercase(), &name))
    }
}

impl Intake<'_> {
    /// The profile with this ID, or the only one with this name.
    pub(crate) fn card_named(&self, called: &str) -> Option<&str> {
        if let Some((id, _)) = self.profiles.get_key_value(called) {
            return Some(id);
        }
        let called = called.to_lowercase();
        let mut found = self
            .profiles
            .iter()
            .filter(|(_, p)| p.name.to_lowercase() == called);
        let one = found.next()?.0;
        found.next().is_none().then_some(one)
    }

    fn insight(&self, desk: &Desk, ties: &Ties, draft: InsightDraft) -> Result<Insight> {
        let card = |name: &str| {
            let name = flat(name);
            let found = self.card_named(&name);
            let found = found.map(|id| self.merged.get(id).map_or(id, String::as_str));
            found.with_context(|| format!("{name} is not in World, or two cards have that name"))
        };
        let about = card(&draft.about)?;
        let profile = &self.profiles[about];
        let (name, topic) = (&profile.name, draft.topic);
        let person = crate::alike::is_person(&profile.entity.kind);
        ensure!(
            topic.is_of(person),
            "{topic:?} is not a topic for {name}. Give {}",
            if person {
                "role, focus, style, cares or between"
            } else {
                "purpose, state, risk or between"
            }
        );
        let with = draft.with.as_deref().map(str::trim);
        ensure!(
            with.is_some_and(|w| !w.is_empty()) == (topic == Topic::Between),
            "Give `with` for between, and for no other topic"
        );
        let with = match with {
            Some(with) if !with.eq_ignore_ascii_case(YOU) => Some(card(with)?),
            _ => None,
        };
        ensure!(with != Some(about), "{name} cannot relate to itself");

        let one_line = |text: &str| !text.trim().contains(['\n', '\r', '•']);
        let (words, short) = (flat(&draft.says), flat(&draft.short));
        ensure!(
            one_line(&draft.says) && !words.is_empty() && words.chars().count() <= SAYS,
            "Say it about {name} in one or two sentences of up to {SAYS} characters, not a list"
        );
        ensure!(
            one_line(&draft.short) && !short.is_empty() && short.chars().count() <= SHORT,
            "Give the short form about {name} in up to {SHORT} characters"
        );

        let mut cited: BTreeMap<&str, (&Event, Cited)> = BTreeMap::new();
        for c in &draft.records {
            let e = desk.cited(&c.record, &c.excerpt)?;
            let excerpt = flat(&c.excerpt);
            ensure!(
                excerpt.chars().count() <= EXCERPT,
                "Quote up to {EXCERPT} characters of record {}",
                c.record
            );
            ensure!(
                !topic.is_character() || ties.by(e, about),
                "Read how {name} is only from what they wrote or said. Record {} is not theirs",
                c.record
            );
            let record = e.id.to_string();
            cited.insert(e.id.as_str(), (e, Cited { record, excerpt }));
        }
        let ends = || std::iter::once(about).chain(with);
        let named: BTreeMap<_, _> = cited
            .iter()
            .filter(|(_, (e, _))| ends().any(|id| ties.holds(desk, e, id)))
            .map(|(id, (e, _))| (*id, *e))
            .collect();
        // A reply seldom names the project it is on. One that does says what its chat is about.
        let thing = ends().any(|id| !crate::alike::is_person(&self.profiles[id].entity.kind));
        let near = Ties::places(named.values().copied());
        for (id, (e, _)) in &cited {
            ensure!(
                named.contains_key(id)
                    || thing && !Ties::places(std::iter::once(*e)).is_disjoint(&near),
                "Record {id} is not by, to or about {name}{}",
                if thing {
                    ". Cite one in the same chat or thread that names it too"
                } else {
                    ""
                }
            );
        }
        ensure!(
            cited.len() >= BEHIND,
            "Cite two or more records for what you say of {name}"
        );
        let days = cited.values().map(|(e, _)| e.at.0.div_euclid(DAY));
        ensure!(
            !topic.is_character() || days.collect::<BTreeSet<_>>().len() >= BEHIND,
            "One day does not show how {name} is. Cite records of two or more days"
        );
        if let Some(with) = with {
            for id in [about, with] {
                ensure!(
                    cited.values().any(|(e, _)| ties.holds(desk, e, id)),
                    "No record you cite is by, to or about {}",
                    self.profiles[id].name
                );
            }
        }
        let bare = words.trim_end_matches('.').to_lowercase();
        ensure!(
            !cited
                .values()
                .any(|(e, _)| says(e).any(|text| text.to_lowercase().contains(&bare))),
            "A record already says that of {name} word for word. Say what the records add up to"
        );
        Ok(Insight {
            about: about.to_owned(),
            topic,
            with: with.map(str::to_owned),
            says: words,
            short,
            at: cited.values().map(|(e, _)| e.at).max().unwrap_or(self.now),
            records: cited.into_values().map(|(_, c)| c).collect(),
        })
    }

    /// The insights of a hand-in, checked and not kept yet, each under its place.
    pub(crate) fn conclude(
        &self,
        desk: &Desk,
        drafts: Vec<InsightDraft>,
        out: &mut Receipt,
    ) -> Result<BTreeMap<String, Insight>> {
        let mut kept = BTreeMap::new();
        if drafts.is_empty() {
            return Ok(kept);
        }
        let past = self.past_drafts()?;
        let ties = Ties {
            handles: Handles::of_world(&self.world()),
            i: self,
        };
        for draft in drafts {
            let found = self.insight(desk, &ties, draft)?;
            let with = match (found.topic, &found.with) {
                (Topic::Between, None) => " you".into(),
                (_, Some(with)) => format!(" {with}"),
                _ => String::new(),
            };
            let topic = format!("{:?}", found.topic).to_lowercase();
            let label = format!("{} · {topic}{with}", found.about);
            if past.contains(&found.id()) {
                out.skipped
                    .push(format!("{label} · the user took back these words before"));
                continue;
            }
            out.insights.push(label);
            kept.insert(found.place(), found);
        }
        Ok(kept)
    }

    pub(crate) fn keep_insights(&self, kept: BTreeMap<String, Insight>) -> Result<()> {
        let rows = kept
            .iter()
            .map(|(place, i)| Ok((place, &i.about, &i.with, serde_json::to_string(i)?)))
            .collect::<Result<Vec<_>>>()?;
        self.db.write_sql(|tx| {
            for row in &rows {
                tx.execute(
                    "INSERT OR REPLACE INTO intake_insights VALUES (?1, ?2, ?3, ?4, ?5)",
                    (row.0, row.1, row.2, &row.3, self.now.0),
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Whether there is any to look for, before a page reads every record.
    pub fn has_insights(&self) -> Result<bool> {
        Ok(self.db.read_sql(|c| {
            c.query_row("SELECT EXISTS(SELECT 1 FROM intake_insights)", [], |r| {
                r.get(0)
            })
        })?)
    }

    /// What stands now: every record behind it is here with the same words, it is not too
    /// old, and you did not take it back. Each is about the cards as they are merged now.
    /// The newest comes first, with the ID that takes it back.
    pub fn insights(&self, records: &[Event]) -> Result<Vec<(String, Insight)>> {
        let rows: Vec<String> = self.db.read_sql(|c| {
            c.prepare("SELECT body FROM intake_insights")?
                .query_map([], |r| r.get(0))?
                .collect()
        })?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let past = self.past_drafts()?;
        let desk = Desk::new(self, records)?;
        let card = |id: &str| {
            let id = self.merged.get(id).map_or(id, String::as_str);
            self.profiles.contains_key(id).then(|| id.to_owned())
        };
        let mut found = vec![];
        for body in rows {
            let mut i: Insight = serde_json::from_str(&body)?;
            // By the words of its row, before a merge gives it other ends.
            let id = i.id();
            let stands = !past.contains(&id)
                && self.now.0 - i.at.0 <= i.topic.stands().0
                && i.records.iter().all(|c| desk.says(&c.record, &c.excerpt));
            let (Some(about), true) = (card(&i.about), stands) else {
                continue;
            };
            let ends = i.with.as_deref().map(card);
            if ends == Some(None) || ends == Some(Some(about.clone())) {
                continue;
            }
            i.about = about;
            i.with = ends.flatten();
            found.push((id, i));
        }
        found.sort_by_key(|(_, i)| std::cmp::Reverse(i.at));
        // Two cards that were merged can each have had one.
        let mut places = BTreeSet::new();
        found.retain(|(_, i)| places.insert(i.place()));
        Ok(found)
    }

    /// Whether `id` was an insight. Its words are not taken again.
    pub(crate) fn ignore_insight(&self, id: &str) -> Result<bool> {
        let rows: Vec<(String, String)> = self.db.read_sql(|c| {
            c.prepare("SELECT key, body FROM intake_insights")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })?;
        for (key, body) in rows {
            let i: Insight = serde_json::from_str(&body)?;
            if i.id() == id {
                self.append(id, None, "ignore")?;
                self.db.write_sql(|tx| {
                    tx.execute("DELETE FROM intake_insights WHERE key = ?1", [&key])
                })?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}
