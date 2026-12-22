//! What the guidance you accepted says about what you are doing, and where it disagrees
//! with itself or with what is known about a person (issue 337). Compare, Rehearse, the
//! next step on a person's card and your agent all ask [`look`], so one rule decides what
//! applies.
//!
//! - Only a point in use can apply. A draft and a note never do.
//! - Two points disagree when they speak for opposite sides of one topic
//!   ([`intake::methods::stance`]). What is known about a person is read by the same rule:
//!   the rows of their card, and when in the day their messages came.
//! - For one person, their own records come before a guide. A side you prefer comes before
//!   both, until new evidence arrives. The other side is always named.
//! - Nothing here changes a simulated share.
//!
//! Routes: `GET /guidance?person=<entity>` or `?situation=<id>` for your agent and the
//! terminal, which count what is kept on this machine without its words (#263), and
//! `POST /guidance/settle`.

use super::*;
use crate::intake_routes::access::Kept;
use axum::extract::RawQuery;
use intake::methods::{
    Catalog, Cited, ClaimTie, Compiled, Keep, Library, Settled, Shelf, Stance, State as Standing,
    Statement, stance,
};
use jiff::tz::TimeZone;
use kernel::ledger::digest;
use kernel::nouns::{BeliefState, ChoiceTemplateId};
use memory::{BeliefOrigin, BeliefView, Memory, after_when};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What the guidance is looked up for.
#[derive(Clone, Copy)]
pub(crate) enum About<'a> {
    /// Every choice of a decision, or one of them.
    Decision(&'a situations::Situation, Option<&'a ChoiceTemplateId>),
    /// One person, with no decision open.
    Person(&'a EntityId),
}

/// Where a guide says it, in its own words, with the sources it gives.
#[derive(Clone, Serialize)]
pub(crate) struct Quote {
    pub id: String,
    pub name: String,
    pub chapter: Option<String>,
    pub section: Option<String>,
    pub text: String,
    pub passage: Option<String>,
    /// Whether the words are the guide's or were recalled by a model.
    pub label: &'static str,
    pub sources: Vec<Cited>,
}

impl Quote {
    pub(super) fn of(row: &Statement) -> Quote {
        Quote {
            id: row.id.clone(),
            name: row.name.clone(),
            chapter: row.chapter.clone(),
            section: row.section.clone(),
            text: row.text.clone(),
            passage: row.passage.clone(),
            label: row.source_label(),
            sources: row.sources.clone(),
        }
    }
}

/// A point in use that applies here.
#[derive(Clone, Serialize)]
pub(crate) struct Point {
    #[serde(flatten)]
    pub quote: Quote,
    pub legacy: bool,
    pub title: String,
    /// The choices of the decision it applies to.
    pub choices: Vec<ChoiceTemplateId>,
    /// Whether the answer goes by it. One on the side of a conflict that is not followed
    /// is only named there.
    pub followed: bool,
    #[serde(skip)]
    pub side: Option<Stance>,
}

/// Records for and against, and the days they are from.
#[derive(Clone, Serialize)]
struct Counted {
    #[serde(rename = "for")]
    yes: usize,
    against: usize,
    first: Option<Time>,
    last: Option<Time>,
}

/// One voice in a conflict.
#[derive(Clone, Serialize)]
#[serde(tag = "from", rename_all = "snake_case")]
enum Voice {
    /// A guide: what tends to work for people in general.
    Guide { guide: Quote },
    /// Something you stated about the person.
    You {
        id: String,
        says: String,
        at: Option<Time>,
        records: Counted,
    },
    /// What their records show.
    Records {
        id: String,
        says: String,
        records: Counted,
        /// Whether it is a row of their card, which you can remove there.
        row: bool,
    },
}

#[derive(Clone, Serialize)]
struct Side {
    way: String,
    about: String,
    voices: Vec<Voice>,
}

#[derive(Clone, Serialize)]
struct Answer {
    #[serde(flatten)]
    keep: Keep,
    at: Time,
}

#[derive(Clone, Serialize)]
pub(crate) struct Conflict {
    on: String,
    topic: String,
    person: Option<EntityId>,
    name: Option<String>,
    sides: Vec<Side>,
    /// The side followed. None follows neither, or both once you kept both.
    follows: Option<String>,
    why: String,
    /// How you settled it, while the evidence is what you saw.
    settled: Option<Answer>,
    /// How you settled it before new evidence arrived.
    before: Option<Answer>,
    #[serde(skip)]
    seen: String,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Guidance {
    pub points: Vec<Point>,
    pub conflicts: Vec<Conflict>,
}

impl Conflict {
    /// Whether a point is on a side that is not followed.
    fn sets_aside(&self, id: &str) -> bool {
        let both = matches!(&self.settled, Some(a) if a.keep == Keep::Both);
        let holds = |side: &Side| {
            side.voices
                .iter()
                .any(|v| matches!(v, Voice::Guide { guide } if guide.id == id))
        };
        !both
            && self
                .sides
                .iter()
                .any(|side| Some(&side.way) != self.follows.as_ref() && holds(side))
    }
}

impl Guidance {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.conflicts.is_empty()
    }

    /// The points to go by: those that apply, less the side of a conflict not followed.
    pub fn followed(&self) -> impl Iterator<Item = &Point> {
        self.points.iter().filter(|p| p.followed)
    }

    /// Only what bears on a question about a person.
    pub fn bearing_on(mut self, question: &str, person: &EntityId) -> Guidance {
        let bears = |text: &str| advisor::rehearse::bears_on(question, text, person);
        let topic = stance::read(question).map(|s| s.on);
        self.conflicts.retain(|c| {
            topic.as_ref() == Some(&c.on)
                || c.sides.iter().flat_map(|s| &s.voices).any(|v| match v {
                    Voice::Guide { guide } => bears(&guide.text),
                    Voice::You { says, .. } | Voice::Records { says, .. } => bears(says),
                })
        });
        self.points.retain(|p| {
            bears(&p.quote.text)
                || topic.is_some() && p.side.as_ref().map(|s| &s.on) == topic.as_ref()
        });
        self
    }

    /// As your agent and the terminal read it: what is known about a person kept on this
    /// machine is counted and not told.
    fn at_the_door(mut self, kept: &Kept) -> (Guidance, usize) {
        let held = |c: &Conflict| {
            c.person
                .as_ref()
                .is_some_and(|p| kept.here([p.as_str()], &[]))
                && c.sides
                    .iter()
                    .flat_map(|s| &s.voices)
                    .any(|v| !matches!(v, Voice::Guide { .. }))
        };
        let before = self.conflicts.len();
        self.conflicts.retain(|c| !held(c));
        let withheld = before - self.conflicts.len();
        (self, withheld)
    }
}

pub(super) fn title(row: &Statement) -> String {
    match &row.compiled {
        Some(Compiled::Claim(_)) if row.state == Standing::Note => {
            "Assumed belief · Methods only".into()
        }
        Some(Compiled::Claim(_)) => "Assumed belief".into(),
        Some(Compiled::Move(c)) if c.opens.is_empty() => {
            format!("Choice · {} · Not forecast", c.choice)
        }
        Some(Compiled::Move(c)) => format!("Choice · {}", c.choice),
        Some(Compiled::Cue(c)) => format!("Trigger · {}", c.trigger),
        Some(Compiled::Measure(q)) => format!("Question · {}", q.question),
        None if row.state == Standing::Note => "Note only".into(),
        None if row.state == Standing::InUse => "Advice".into(),
        _ => "Draft".into(),
    }
}

/// Whether a point applies to one choice of a decision. A point you tied applies where the
/// tie says; one linked to a template applies where the template does.
pub(super) fn fits(
    row: &Statement,
    w: &World,
    sit: &situations::Situation,
    c: &situations::Drafted,
) -> bool {
    let subject = c.subject(&sit.subject);
    row.state == Standing::InUse
        && match (&row.tie, &row.compiled) {
            (Some(ClaimTie::Trigger(id)), _) => sit.trigger == *id,
            (Some(ClaimTie::Question(id)), _) => c.opens.iter().any(|q| q.template == *id),
            (Some(_), _) => fits_person(row, w, subject),
            (None, Some(Compiled::Claim(_))) => row.legacy_claim(),
            (None, Some(Compiled::Move(m))) => c.choice == m.choice,
            (None, Some(Compiled::Cue(t))) => t.trigger == sit.trigger,
            (None, Some(Compiled::Measure(q))) => c.forecast().any(|id| *id == q.question),
            (None, None) => false,
        }
}

/// Whether a point applies to someone with no decision open: one tied to them, or to what
/// they are.
fn fits_person(row: &Statement, w: &World, person: &EntityId) -> bool {
    row.state == Standing::InUse
        && match &row.tie {
            Some(ClaimTie::Kind(id)) => w.entities.get(person).is_some_and(|e| e.kind == *id),
            Some(ClaimTie::Person(id)) => person == id && is_person(w, id),
            _ => false,
        }
}

pub(super) fn catalog(s: &Shared) -> Result<Catalog> {
    Catalog::installed(s.db(), wire::packs(s.root()).map_err(anyhow::Error::msg)?)
}

/// Something known about a person.
struct Known {
    voice: Voice,
    side: Stance,
    records: Counted,
}

/// What a row of the card says.
fn row_says(b: &BeliefView) -> String {
    format!(
        "When {}: {}",
        after_when(&b.claim.situation),
        b.claim.behaviour
    )
}

fn counted(b: &BeliefView) -> Counted {
    Counted {
        yes: b.support,
        against: b.against,
        first: b.first_seen,
        last: b.last_seen,
    }
}

/// The fewest messages that say when in the day someone writes, and the share of them
/// that must come in one half of it.
const ENOUGH: usize = 5;
const MOSTLY: f64 = 0.75;

/// When in the day a person's messages came, on this machine's clock, once most of them
/// came in one half of the day.
fn hours(s: &Shared, w: &World, person: &EntityId, name: &str) -> Result<Option<Known>> {
    let db = s.db();
    let mut handles: BTreeSet<String> = ingest::Identities::open(db)?
        .handles_of(person)?
        .into_iter()
        .collect();
    handles.insert(privacy::handle(person.as_str()));
    if let Some(e) = w.entities.get(person) {
        handles.extend(e.keys.values().map(|k| privacy::handle(k)));
    }
    let handles = json!(handles).to_string();
    let times: Vec<i64> = db.read_sql(|c| {
        c.prepare(
            "SELECT o.at FROM observed o
             WHERE o.type = 'message' AND o.erased = 0 AND o.deleted = 0 AND o.recorded_at <= ?1
               AND lower(trim(json_extract(o.fields, '$.sender_id')))
                   IN (SELECT value FROM json_each(?2))
               AND NOT EXISTS (SELECT 1 FROM observed v
                               WHERE v.supersedes = o.id AND v.recorded_at <= ?1)
             ORDER BY o.at",
        )?
        .query_map(store::rusqlite::params![s.now().0, handles], |r| r.get(0))?
        .collect()
    })?;
    if times.len() < ENOUGH {
        return Ok(None);
    }
    let zone = TimeZone::system();
    let early = times
        .iter()
        .filter_map(|at| jiff::Timestamp::from_second(*at).ok())
        .filter(|at| at.to_zoned(zone.clone()).hour() < 12)
        .count();
    let late = times.len() - early;
    let (way, words, yes) = if early > late {
        (stance::EARLY, "before noon", early)
    } else {
        (stance::LATE, "after noon", late)
    };
    if (yes as f64) < MOSTLY * times.len() as f64 {
        return Ok(None);
    }
    let records = Counted {
        yes,
        against: times.len() - yes,
        first: times.first().map(|t| Time(*t)),
        last: times.last().map(|t| Time(*t)),
    };
    Ok(Some(Known {
        voice: Voice::Records {
            id: format!("hours:{person}"),
            says: format!("{yes} of {} messages from {name} came {words}", times.len()),
            records: records.clone(),
            row: false,
        },
        side: Stance {
            on: stance::TIME_OF_DAY.into(),
            way: way.into(),
            against: false,
        },
        records,
    }))
}

/// The rows of the person's card that are open.
fn rows(s: &Shared, person: &EntityId) -> Result<Vec<BeliefView>> {
    let mut rows = Memory::open(s.db())?.beliefs(person, s.now())?;
    rows.retain(|b| b.belief.state != BeliefState::Closed);
    Ok(rows)
}

/// The two sides of a topic, by the side a stance is on. Being against one side of a
/// topic with two is being on the other.
fn way_of(side: &Stance) -> String {
    match side.topic() {
        Some((topic, _)) if side.against => topic
            .ways
            .iter()
            .find(|w| w.id != side.way)
            .map_or_else(|| side.way.clone(), |w| w.id.to_owned()),
        None if side.against => "against".into(),
        _ => side.way.clone(),
    }
}

/// A topic and one of its sides, in words.
fn words(w: &World, on: &str, way: &str) -> (String, String) {
    if let Some(topic) = stance::TOPICS.iter().find(|t| t.id == on) {
        let side = topic.ways.iter().find(|x| x.id == way);
        return (topic.about.into(), side.map_or(way, |x| x.about).to_owned());
    }
    let choice = w.schema.choices.get(&ChoiceTemplateId::new(on));
    let about = choice.map_or(on, |c| c.about.as_str());
    let side = if way == "against" { "Against" } else { "For" };
    (format!("The choice to {about}"), format!("{side} it"))
}

/// The conflicts on each topic between the points that apply and what is known about one
/// person, and between two things known about them.
fn conflicts(
    s: &Shared,
    w: &World,
    shelf: &Shelf,
    points: &[Point],
    person: Option<&EntityId>,
) -> Result<Vec<Conflict>> {
    let mut known = Vec::new();
    let mut out = Vec::new();
    let name = person
        .map(|p| situations::display_name(s.db(), w, p))
        .transpose()?;
    if let (Some(person), Some(name)) = (person, &name) {
        let rows = rows(s, person)?;
        for b in &rows {
            let stated = b.origin == BeliefOrigin::Stated;
            if stated && b.against > 0 {
                out.push(outrun(s, b, person, name)?);
            }
            // A row its own records go against is not known.
            if b.against > 0 && b.against >= b.support && !stated {
                continue;
            }
            let Some(side) = stance::read(&b.claim.behaviour) else {
                continue;
            };
            let id = b.belief.id.to_string();
            let records = counted(b);
            let voice = if stated {
                Voice::You {
                    id,
                    says: row_says(b),
                    at: Some(b.belief.valid_from),
                    records: records.clone(),
                }
            } else {
                Voice::Records {
                    id,
                    says: row_says(b),
                    records: records.clone(),
                    row: true,
                }
            };
            known.push(Known {
                voice,
                side,
                records,
            });
        }
        // Their messages are only counted when something here is about the time of day.
        let timed = |on: &str| on == stance::TIME_OF_DAY;
        if points
            .iter()
            .filter_map(|p| p.side.as_ref())
            .chain(known.iter().map(|k| &k.side))
            .any(|side| timed(&side.on))
        {
            known.extend(hours(s, w, person, name)?);
        }
    }

    let mut topics: BTreeMap<&str, (Vec<&Point>, Vec<&Known>)> = BTreeMap::new();
    for p in points {
        if let Some(side) = &p.side {
            topics.entry(&side.on).or_default().0.push(p);
        }
    }
    for k in &known {
        topics.entry(&k.side.on).or_default().1.push(k);
    }
    for (on, (points, known)) in topics {
        let sides: Vec<(&Stance, Voice, Option<&[ChoiceTemplateId]>)> = known
            .iter()
            .map(|k| (&k.side, k.voice.clone(), None))
            .chain(points.iter().filter_map(|p| {
                let guide = Voice::Guide {
                    guide: p.quote.clone(),
                };
                Some((p.side.as_ref()?, guide, Some(p.choices.as_slice())))
            }))
            .collect();
        // Two points of a decision disagree only over a choice they both apply to.
        let meet = |a: &Option<&[ChoiceTemplateId]>, b: &Option<&[ChoiceTemplateId]>| match (a, b) {
            (Some(a), Some(b)) => (a.is_empty() && b.is_empty()) || a.iter().any(|c| b.contains(c)),
            _ => true,
        };
        let torn: Vec<bool> = sides
            .iter()
            .map(|(a, _, at)| {
                sides
                    .iter()
                    .any(|(b, _, other)| a.opposes(b) && meet(at, other))
            })
            .collect();
        if !torn.iter().any(|t| *t) {
            continue;
        }
        let mut grouped: BTreeMap<String, Vec<Voice>> = BTreeMap::new();
        for ((side, voice, _), torn) in sides.into_iter().zip(torn) {
            if torn {
                grouped.entry(way_of(side)).or_default().push(voice);
            }
        }
        let mut weight: BTreeMap<String, (usize, Option<Time>)> = BTreeMap::new();
        for k in &known {
            let w = weight.entry(way_of(&k.side)).or_default();
            *w = (w.0 + k.records.yes, w.1.max(k.records.last));
        }
        let (follows, why) = decide(&weight, name.as_deref());
        let seen = digest(&(on, &grouped.values().map(|v| json!(v)).collect::<Vec<_>>()));
        out.push(settled(
            Conflict {
                on: on.to_owned(),
                topic: words(w, on, "").0,
                person: person.cloned(),
                name: name.clone(),
                sides: grouped
                    .into_iter()
                    .map(|(way, voices)| Side {
                        about: words(w, on, &way).1,
                        way,
                        voices,
                    })
                    .collect(),
                follows,
                why,
                settled: None,
                before: None,
                seen,
            },
            &shelf.settled,
        ));
    }
    Ok(out
        .into_iter()
        .map(|c| match c.settled {
            Some(_) => c,
            None => settled(c, &shelf.settled),
        })
        .collect())
}

/// Which side is followed when you have not said: what is known about this person before
/// any guide, and between two things known, the one with more records, then the later.
fn decide(
    known: &BTreeMap<String, (usize, Option<Time>)>,
    name: Option<&str>,
) -> (Option<String>, String) {
    let who = name.unwrap_or("this");
    let mut sides: Vec<_> = known.iter().map(|(way, w)| (*w, way)).collect();
    sides.sort();
    match sides.as_slice() {
        [] => (
            None,
            format!("The guides disagree, and nothing recorded about {who} favours one side."),
        ),
        [((records, _), way)] => (
            Some((*way).clone()),
            if *records > 0 {
                format!("{who}'s own records come before a guide.")
            } else {
                format!("What you stated about {who} comes before a guide.")
            },
        ),
        [.., ((less, _), _), ((more, _), way)] => (
            Some((*way).clone()),
            if more > less {
                format!("More records support it: {more} against {less}.")
            } else {
                "As many records support each side, so the later ones count.".into()
            },
        ),
    }
}

/// Something you stated that later records go against: both, with their days.
fn outrun(s: &Shared, b: &BeliefView, person: &EntityId, name: &str) -> Result<Conflict> {
    let id = b.belief.id.to_string();
    let (first, last): (Option<i64>, Option<i64>) = s.db().read_sql(|c| {
        c.query_row(
            "SELECT min(at), max(at) FROM memory_links
             WHERE belief = ?1 AND against = 1 AND recorded_at <= ?2",
            store::rusqlite::params![id, s.now().0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    })?;
    let against = Counted {
        yes: b.against,
        against: b.support,
        first: first.map(Time),
        last: last.map(Time),
    };
    let more = b.against > b.support;
    let plural = |n: usize| if n == 1 { "record" } else { "records" };
    Ok(Conflict {
        on: format!("stated:{id}"),
        topic: format!("What you stated about {name}"),
        person: Some(person.clone()),
        name: Some(name.to_owned()),
        sides: vec![
            Side {
                way: "stated".into(),
                about: "what you stated".into(),
                voices: vec![Voice::You {
                    id: id.clone(),
                    says: row_says(b),
                    at: Some(b.belief.valid_from),
                    records: counted(b),
                }],
            },
            Side {
                way: "records".into(),
                about: "the records since".into(),
                voices: vec![Voice::Records {
                    id: format!("against:{id}"),
                    says: format!("{} {} against it", b.against, plural(b.against)),
                    records: against,
                    row: false,
                }],
            },
        ],
        follows: Some(if more { "records" } else { "stated" }.into()),
        why: if more {
            format!(
                "More records go against it than support it: {} against {}.",
                b.against, b.support
            )
        } else {
            format!(
                "As many records support it as go against it, or more: {} against {}.",
                b.support, b.against
            )
        },
        settled: None,
        before: None,
        seen: digest(&(&id, b.support, b.against, last)),
    })
}

/// Your answer, while the evidence is what you saw. After that the question is open again
/// and says what you had chosen.
fn settled(mut c: Conflict, answers: &[Settled]) -> Conflict {
    let about = c.person.as_ref().map(EntityId::as_str);
    let Some(answer) = answers
        .iter()
        .find(|a| a.on == c.on && a.about.as_deref() == about)
    else {
        return c;
    };
    let kept = Answer {
        keep: answer.keep.clone(),
        at: answer.at,
    };
    if answer.seen != c.seen {
        c.before = Some(kept);
        return c;
    }
    match &answer.keep {
        Keep::Both => {
            c.follows = None;
            c.why = "You kept both.".into();
        }
        Keep::Prefer(way) => {
            c.follows = Some(way.clone());
            c.why = match &c.name {
                Some(name) => format!("You chose this side for {name}."),
                None => "You chose this side.".into(),
            };
        }
        // The point is out of use. What is left is a question of its own.
        Keep::Retire(_) => return c,
    }
    c.settled = Some(kept);
    c
}

/// The points that apply and the conflicts, for a decision or for a person.
pub(crate) fn look(s: &Shared, w: &World, about: About) -> Result<Guidance> {
    // A folder with no guide has nothing to resolve against its packs.
    let any: bool = s.db().read_sql(|c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM proposed WHERE type='methods/entry')",
            [],
            |r| r.get(0),
        )
    })?;
    let mut shelf = if any {
        let catalog = catalog(s)?;
        Library::new(s.db(), s.now())
            .with_catalog(&catalog)
            .shelf()?
    } else {
        Shelf::default()
    };
    // Stable ties keep library order. Each choice gets the same relative ranking.
    shelf
        .statements
        .sort_by_key(|r| r.harmed as i64 - r.helped as i64);
    let mut points: Vec<Point> = shelf
        .statements
        .iter()
        .filter_map(|r| {
            let choices: Vec<ChoiceTemplateId> = match about {
                About::Person(person) => {
                    if !fits_person(r, w, person) {
                        return None;
                    }
                    vec![]
                }
                About::Decision(sit, only) => {
                    let choices: Vec<_> = sit
                        .choices
                        .iter()
                        .filter(|c| only.is_none_or(|only| c.choice == *only))
                        .filter(|c| fits(r, w, sit, c))
                        .map(|c| c.choice.clone())
                        .collect();
                    if choices.is_empty() {
                        return None;
                    }
                    choices
                }
            };
            Some(Point {
                quote: Quote::of(r),
                legacy: r.legacy_claim(),
                title: match &r.compiled {
                    Some(Compiled::Move(c)) if c.opens.is_empty() => {
                        "Choice · Not forecast".to_owned()
                    }
                    Some(Compiled::Move(_)) => "Choice".to_owned(),
                    Some(Compiled::Cue(_)) => "Trigger".to_owned(),
                    Some(Compiled::Measure(_)) => "Question".to_owned(),
                    _ => title(r),
                },
                choices,
                followed: true,
                side: r.side(),
            })
        })
        .collect();
    // The people it is about. One ask can be put to several.
    let mut people: Vec<&EntityId> = Vec::new();
    match about {
        About::Person(person) => people.push(person),
        About::Decision(sit, only) => {
            for c in &sit.choices {
                let subject = c.subject(&sit.subject);
                if only.is_none_or(|only| c.choice == *only) && !people.contains(&subject) {
                    people.push(subject);
                }
            }
            if people.is_empty() {
                people.push(&sit.subject);
            }
        }
    }
    let mut found = Vec::new();
    if people.iter().all(|p| !is_person(w, p)) {
        found = conflicts(s, w, &shelf, &points, None)?;
    } else {
        for person in people.into_iter().filter(|p| is_person(w, p)) {
            // Only the points that apply to a choice about this person.
            let theirs: Vec<Point> = match about {
                About::Person(_) => points.clone(),
                About::Decision(sit, _) => points
                    .iter()
                    .filter_map(|p| {
                        let mut p = p.clone();
                        p.choices.retain(|id| {
                            sit.choices
                                .iter()
                                .any(|c| c.choice == *id && c.subject(&sit.subject) == person)
                        });
                        (!p.choices.is_empty()).then_some(p)
                    })
                    .collect(),
            };
            found.extend(conflicts(s, w, &shelf, &theirs, Some(person))?);
        }
    }
    for p in &mut points {
        p.followed = !found.iter().any(|c| c.sets_aside(&p.quote.id));
    }
    Ok(Guidance {
        points,
        conflicts: found,
    })
}

/// The guidance on a rehearsal: of the choice it practises, or of the person.
pub(crate) fn for_rehearsal(
    s: &Shared,
    w: &World,
    person: &EntityId,
    situation: Option<&str>,
    choice: Option<&ChoiceTemplateId>,
) -> Result<Guidance> {
    let sit = match situation {
        Some(id) => advisor(s, w)?
            .situations()?
            .into_iter()
            .find(|s| s.id == id),
        None => None,
    };
    match &sit {
        Some(sit) => look(s, w, About::Decision(sit, choice)),
        None => look(s, w, About::Person(person)),
    }
}

/// What the guidance says of a rehearsal's last draft, beside the app's own notes on it.
/// None before the first draft, and when nothing applies.
pub(crate) fn on_rehearsal(
    s: &Shared,
    w: &World,
    person: &EntityId,
    situation: Option<&str>,
    choice: Option<&ChoiceTemplateId>,
    turns: &[Value],
) -> Result<Option<Value>> {
    let Some(draft) = turns.last().and_then(|turn| turn["draft"].as_str()) else {
        return Ok(None);
    };
    let found = for_rehearsal(s, w, person, situation, choice)?;
    Ok((!found.is_empty()).then(
        || json!({"points": on_draft(&found, draft), "conflicts": found.conflicts, "note": SHARES}),
    ))
}

/// What a draft does on the topics its words can show.
fn does(draft: &str) -> Vec<(Stance, String)> {
    let read = advisor::rehearse::reading(draft);
    let stance = |on: &str, way: &str| Stance {
        on: on.into(),
        way: way.into(),
        against: false,
    };
    let mut out = Vec::new();
    if read.asks > 1 {
        out.push((
            stance("size_of_request", "whole"),
            format!("Your draft asks for {} things at once", read.asks),
        ));
    }
    if read.long {
        out.push((
            stance("length", "long"),
            format!("Your draft runs to {} words", read.words),
        ));
    }
    match read.opens_with_ask {
        Some(true) => out.push((
            stance("opening", "ask"),
            "Your draft opens with the request".into(),
        )),
        Some(false) => out.push((
            stance("opening", "context"),
            "Your draft puts the request after the context".into(),
        )),
        None => {}
    }
    if read.asks > 0 {
        out.push(if read.names_a_time {
            (
                stance("deadline", "named"),
                "Your draft names a date".into(),
            )
        } else {
            (
                stance("deadline", "open"),
                "Your draft names no date".into(),
            )
        });
    }
    out
}

/// The points to check a draft against, those it goes against first, each with what the
/// draft does where its words show it.
pub(crate) fn on_draft(guidance: &Guidance, draft: &str) -> Vec<Value> {
    let does = does(draft);
    let mut out: Vec<(u8, Value)> = guidance
        .followed()
        .map(|p| {
            let found = p.side.as_ref().and_then(|side| {
                does.iter()
                    .find(|(d, _)| d.on == side.on)
                    .map(|(d, says)| (way_of(d) == way_of(side), says))
            });
            let mut v = json!(p);
            let rank = match found {
                Some((false, says)) => {
                    v["draft"] = json!({"fits": false, "says": says});
                    0
                }
                Some((true, says)) => {
                    v["draft"] = json!({"fits": true, "says": says});
                    1
                }
                None => 2,
            };
            (rank, v)
        })
        .collect();
    out.sort_by_key(|(rank, _)| *rank);
    out.into_iter().map(|(_, v)| v).collect()
}

/// The guidance of an answer. None when nothing applies, so that the answer stands as it
/// does without any.
pub(crate) fn shown(found: &Guidance) -> Option<Value> {
    (!found.is_empty()).then(|| {
        let points: Vec<_> = found.followed().collect();
        json!({"points": points, "conflicts": found.conflicts, "note": SHARES})
    })
}

/// The same for an answer that used some of the points only: a point it did not use is
/// not cited.
pub(crate) fn cited(found: &Guidance, used: &[String]) -> Option<Value> {
    let points: Vec<_> = found
        .followed()
        .filter(|p| used.contains(&p.quote.id))
        .collect();
    (!points.is_empty() || !found.conflicts.is_empty())
        .then(|| json!({"points": points, "conflicts": found.conflicts, "note": SHARES}))
}

/// What the answers say of a share next to a cited guide.
const SHARES: &str = "A guide says what tends to work for people in general. It does not change \
a simulated share.";

/// `GET /guidance?person=<entity>` or `?situation=<id>`, as your agent and the terminal read it.
pub(super) async fn door(State(s): State<Shared>, RawQuery(query): RawQuery) -> Response {
    read(s, move |s| {
        let fields = crate::map::filter::fields(query.as_deref())?;
        let field = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| &**v);
        let w = world(s)?;
        let kept = Kept::stored(s, w.schema.clone())?;
        let host = format!("http://127.0.0.1:{}", s.info().port);
        let (found, about, address) = match (field("situation"), field("person")) {
            (Some(id), None) => {
                let sit = advisor(s, &w)?.situation(id)?;
                (
                    look(s, &w, About::Decision(&sit, None))?,
                    json!({"situation": sit.id}),
                    format!("{host}/s/{}", sit.id),
                )
            }
            (None, Some(person)) => {
                let person = named(s, &w, person)?;
                (
                    look(s, &w, About::Person(&person))?,
                    json!({"person": person}),
                    format!("{host}/world/person/{person}"),
                )
            }
            _ => anyhow::bail!("Name one person or one situation"),
        };
        let (found, withheld) = found.at_the_door(&kept);
        Ok(
            json!({"about": about, "points": found.points, "conflicts": found.conflicts,
            "note": SHARES, "withheld": withheld, "address": address}),
        )
    })
    .await
}

/// A person by their id or their name.
fn named(s: &Shared, w: &World, asked: &str) -> Result<EntityId> {
    let id = EntityId::new(asked);
    if is_person(w, &id) {
        return Ok(id);
    }
    let mut found = Vec::new();
    for id in w.entities.keys().filter(|id| is_person(w, id)) {
        if situations::display_name(s.db(), w, id)?.eq_ignore_ascii_case(asked) {
            found.push(id.clone());
        }
    }
    ensure!(
        found.len() < 2,
        "More than one person has that name. Use the id"
    );
    found.pop().context("No such person")
}

#[derive(Deserialize)]
pub(super) struct Settle {
    /// Where the conflict was shown.
    situation: Option<String>,
    person: Option<EntityId>,
    on: String,
    #[serde(flatten)]
    keep: Keep,
}

/// `POST /guidance/settle`: `{"on": …, "person": …, "situation": …, "keep": "both"}`, or
/// `"keep": "prefer", "side": <way>`, or `"keep": "retire", "side": <point>`. The
/// evidence is read again here, so what is remembered is what was on the screen or newer.
pub(super) async fn settle(State(s): State<Shared>, Json(b): Json<Settle>) -> Response {
    read(s, move |s| {
        let lock = crate::situations::writing(s.root());
        let _one = lock.lock().unwrap_or_else(|p| p.into_inner());
        let w = world(s)?;
        let sit = match &b.situation {
            Some(id) => Some(advisor(s, &w)?.situation(id)?),
            None => None,
        };
        let about = match (&sit, &b.person) {
            (Some(sit), _) => About::Decision(sit, None),
            (None, Some(person)) => About::Person(person),
            _ => anyhow::bail!("Name one person or one situation"),
        };
        let found = look(s, &w, about)?;
        let c = found
            .conflicts
            .iter()
            .find(|c| c.on == b.on && c.person == b.person)
            .context("These no longer disagree")?;
        let known = match &b.keep {
            Keep::Both => true,
            Keep::Prefer(way) => c.sides.iter().any(|side| side.way == *way),
            Keep::Retire(id) => c
                .sides
                .iter()
                .flat_map(|side| &side.voices)
                .any(|v| matches!(v, Voice::Guide { guide } if guide.id == *id)),
        };
        ensure!(known, "Choose one of the two sides that disagree");
        let catalog = catalog(s)?;
        Library::new(s.db(), s.now())
            .with_catalog(&catalog)
            .settle(Settled {
                on: b.on.clone(),
                about: b.person.as_ref().map(ToString::to_string),
                keep: b.keep.clone(),
                seen: c.seen.clone(),
                at: s.now(),
            })?;
        s.events().publish("intake", json!({"methods": true}));
        // As it stands now. None once what is left no longer disagrees.
        let now = look(s, &w, about)?;
        let mut now = now.conflicts.into_iter();
        Ok(json!({"conflict": now.find(|c| c.on == b.on && c.person == b.person)}))
    })
    .await
}
