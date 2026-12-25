//! What the guidance you accepted says about what you are doing, and where it disagrees
//! with itself or with what is known about a person (issue 337). Compare, Rehearse, the
//! next step on a person's card and your agent all ask [`look`], so one rule decides what
//! applies.
//!
//! - Only a point in use can apply. A draft and a note never do.
//! - An answer gives a few points. Where many apply it gives those that fit the words at
//!   hand ([`intake::methods::fit`]), each with why, and counts the others. A decision
//!   gives beside each choice the ones for what that choice does.
//! - Two points disagree when they speak for opposite sides of one topic
//!   ([`intake::methods::stance`]). What is known about a person is read by the same rule:
//!   the rows of their card, and when in the day their messages came.
//! - For one person, their own records come before a guide. A side you prefer comes before
//!   both, until new evidence arrives. The other side is always named.
//! - Nothing here changes a simulated share.
//!
//! Routes: `GET /guidance?person=<entity>` or `?situation=<id>` for your agent and the
//! terminal, which count what is kept on this machine without its words (#263), `POST` of
//! the same with the words at hand, and `POST /guidance/settle`.

use super::citation::Asked;
use super::*;
use crate::intake_routes::access::Kept;
use axum::extract::RawQuery;
use intake::methods::fit::{self, AtHand, Candidate};
use intake::methods::{
    Catalog, Cited, ClaimTie, Compiled, Keep, Kind, Library, Settled, Shelf, Stance,
    State as Standing, Statement, stance,
};
use jiff::tz::TimeZone;
use kernel::ledger::digest;
use kernel::nouns::{BeliefState, ChoiceTemplateId};
use memory::{BeliefOrigin, BeliefView, Memory, after_when};
use serde::{Deserialize, Serialize};
use sources::files::quoted::own_text;
use std::collections::{BTreeMap, BTreeSet};

/// What the guidance is looked up for.
#[derive(Clone, Copy)]
pub(crate) enum About<'a> {
    /// Every choice of a decision, or one of them.
    Decision(&'a situations::Situation, Option<&'a ChoiceTemplateId>),
    /// One person, with no decision open.
    Person(&'a EntityId),
    /// Someone who is not named: what applies to people in general.
    Anyone,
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
    /// Why it is one of the few given, where many apply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip)]
    pub side: Option<Stance>,
    /// It says how things are, and not what to do.
    #[serde(skip)]
    claim: bool,
    /// You tied it to this person or occasion, or linked it to a template.
    #[serde(skip)]
    yours: bool,
    /// The choices it helped, less those it harmed.
    #[serde(skip)]
    record: i64,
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
    /// How many other points of your guides are on this side.
    #[serde(skip_serializing_if = "is_none")]
    more: usize,
}

fn is_none(n: &usize) -> bool {
    *n == 0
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
    /// How many other points apply that the answer does not give.
    pub more: usize,
}

/// With no more points than this an answer gives all of them, as you tied them. From more,
/// it gives the ones that fit the words at hand.
pub(crate) const ROOM: usize = 5;
/// How many points a page gives where many apply.
pub(crate) const MOST: usize = 3;
/// The points a choice can be credited to are ticked one by one, so there can be more.
pub(super) const MOST_TICKED: usize = 8;
/// How many points that a draft goes against are given before those that fit it.
const AGAINST: usize = 2;
/// How many voices a side of a conflict is heard with. The others are counted.
const VOICES: usize = 3;

impl Conflict {
    /// The points of guides on either side.
    fn guides(&self) -> impl Iterator<Item = &str> {
        let voices = self.sides.iter().flat_map(|s| &s.voices);
        voices.filter_map(|v| match v {
            Voice::Guide { guide } => Some(guide.id.as_str()),
            _ => None,
        })
    }

    /// Each side in a few voices: what is known about the person, the points given here,
    /// and then the others, which are counted.
    fn in_short(mut self, given: &[Point]) -> Conflict {
        for side in &mut self.sides {
            side.voices.sort_by_key(|v| match v {
                Voice::Guide { guide } if given.iter().any(|p| p.quote.id == guide.id) => 1,
                Voice::Guide { .. } => 2,
                _ => 0,
            });
            side.more = side.voices.len().saturating_sub(VOICES);
            side.voices.truncate(VOICES);
        }
        self
    }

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
    /// The points to go by: those that apply, less the side of a conflict not followed.
    pub fn followed(&self) -> impl Iterator<Item = &Point> {
        self.points.iter().filter(|p| p.followed)
    }

    /// What an answer gives: all of a few points, and of many the ones that fit the words
    /// at hand, up to `most`, with the conflicts those are part of.
    pub fn fitting(&self, hand: &AtHand, most: usize) -> Guidance {
        self.given(None, hand, most, &[], &[])
    }

    /// What a decision gives beside each of its choices. A point that fits two of them for
    /// different reasons is given twice.
    pub fn for_each(&self, sit: &situations::Situation, asked: &Asked, most: usize) -> Guidance {
        if self.points.len() <= ROOM {
            return self.clone();
        }
        let mut out = Guidance::default();
        for c in &sit.choices {
            let found = self.given(Some(&c.choice), &asked.hand_for(c), most, &[], &[]);
            for p in found.points {
                let same = |q: &&mut Point| (&q.quote.id, &q.why) == (&p.quote.id, &p.why);
                match out.points.iter_mut().find(same) {
                    Some(q) => q.choices.push(c.choice.clone()),
                    None => out.points.push(Point {
                        choices: vec![c.choice.clone()],
                        ..p
                    }),
                }
            }
            for c in found.conflicts {
                if !out
                    .conflicts
                    .iter()
                    .any(|d| (&d.on, &d.person) == (&c.on, &c.person))
                {
                    out.conflicts.push(c);
                }
            }
        }
        let given: BTreeSet<&str> = out.points.iter().map(|p| p.quote.id.as_str()).collect();
        out.more = self.points.len() - given.len();
        out
    }

    /// The same for one choice.
    pub fn for_choice(
        &self,
        sit: &situations::Situation,
        choice: &ChoiceTemplateId,
        asked: &Asked,
        most: usize,
    ) -> Guidance {
        let hand = sit.choices.iter().find(|c| c.choice == *choice);
        let hand = hand.map_or_else(|| asked.hand(), |c| asked.hand_for(c));
        self.fitting(&hand, most)
    }

    /// The same for a draft of yours. Of the points that fit, those it goes against come
    /// first, and guides that disagree on what it does are named.
    fn checking(&self, hand: &AtHand) -> Guidance {
        let does: Vec<Stance> = does(hand.yours).into_iter().map(|(does, _)| does).collect();
        let topics: Vec<&str> = does.iter().map(|does| does.on.as_str()).collect();
        self.given(None, hand, MOST + 1, &does, &topics)
    }

    /// The points that fit, of those for one choice where it is named.
    fn given(
        &self,
        choice: Option<&ChoiceTemplateId>,
        hand: &AtHand,
        most: usize,
        does: &[Stance],
        topics: &[&str],
    ) -> Guidance {
        if self.points.len() <= ROOM {
            return self.clone();
        }
        let applies = |p: &&Point| choice.is_none_or(|c| p.choices.contains(c));
        let all: Vec<&Point> = self.points.iter().filter(applies).collect();
        let candidates: Vec<Candidate> = all
            .iter()
            .map(|p| Candidate {
                guide: &p.quote.name,
                chapter: p.quote.chapter.as_deref(),
                section: p.quote.section.as_deref(),
                text: &p.quote.text,
                claim: p.claim,
                yours: p.yours,
                record: p.record,
            })
            .collect();
        let mut fits = fit::fitting(&candidates, hand);
        let against = |does: &Stance, p: &Point| {
            let side = p.side.as_ref().filter(|side| side.on == does.on);
            p.followed && side.is_some_and(|side| way_of(side) != way_of(does))
        };
        // A point under no heading is for every occasion. One under the heading of another
        // occasion says nothing about this draft.
        let loose = |p: &Point| p.quote.chapter.is_none() && p.quote.section.is_none();
        let mut first: Vec<usize> = Vec::new();
        for does in does {
            let fit = fits.iter().map(|f| f.at);
            let mut fit = fit.chain((0..all.len()).filter(|at| loose(all[*at])));
            first.extend(fit.find(|at| against(does, all[*at])));
        }
        first.truncate(AGAINST);
        for at in &first {
            if !fits.iter().any(|f| f.at == *at) {
                fits.push(fit::Fit { at: *at, why: None });
            }
        }
        fits.sort_by_key(|f| first.iter().position(|at| *at == f.at).unwrap_or(AGAINST));
        fits.truncate(most);
        let points = fits.into_iter().map(|f| Point {
            why: f.why,
            ..all[f.at].clone()
        });
        self.with_only(points.collect(), topics)
    }

    /// These of its points, with the conflicts on these topics and those the points are
    /// part of.
    fn with_only(&self, points: Vec<Point>, topics: &[&str]) -> Guidance {
        // What is known about the person disagrees with itself whatever you write.
        let here = |c: &Conflict| {
            let mut guides = c.guides().peekable();
            guides.peek().is_none()
                || topics.contains(&c.on.as_str())
                || guides.any(|id| points.iter().any(|p| p.quote.id == id))
        };
        let conflicts = self.conflicts.iter().filter(|c| here(c)).cloned();
        Guidance {
            conflicts: conflicts.map(|c| c.in_short(&points)).collect(),
            more: self.points.len() - points.len(),
            points,
        }
    }

    /// Every point of one chapter, by its title.
    fn of_chapter(&self, title: &str) -> Result<Guidance> {
        let title = title.trim().to_lowercase();
        let stands = |p: &&Point| {
            let chapter = p.quote.chapter.as_ref();
            chapter.is_some_and(|c| c.to_lowercase() == title)
        };
        let points: Vec<Point> = self.points.iter().filter(stands).cloned().collect();
        ensure!(
            !points.is_empty(),
            "No chapter with that title applies here. Give one of the titles under chapters"
        );
        Ok(self.with_only(points, &[]))
    }

    /// The titles of the chapters its points stand in, by guide.
    fn chapters(&self) -> BTreeMap<&str, Vec<&str>> {
        let mut seen = BTreeSet::new();
        let mut out: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for q in self.points.iter().map(|p| &p.quote) {
            if let Some(chapter) = q.chapter.as_deref()
                && seen.insert((&q.name, chapter))
            {
                out.entry(&q.name).or_default().push(chapter);
            }
        }
        out
    }

    /// The guidance as an answer carries it, with these of its points. None when nothing
    /// applies, so that the answer stands as it does without any.
    fn with(&self, points: Vec<Value>) -> Option<Value> {
        if points.is_empty() && self.conflicts.is_empty() {
            return None;
        }
        // A draft written for you can follow fewer points than it was given.
        let left = self.points.len() - points.len();
        let mut out = json!({"points": points, "conflicts": self.conflicts, "note": SHARES});
        if self.more > 0 {
            out["more"] = json!(self.more + left);
        }
        Some(out)
    }

    /// Only what bears on a question about a person, and of many points the ones that fit it.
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
        if self.points.len() > ROOM {
            let hand = AtHand {
                about: question,
                ..AtHand::default()
            };
            let topics: Vec<&str> = topic.iter().map(String::as_str).collect();
            return self.given(None, &hand, MOST, &[], &topics);
        }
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

/// Whether a point applies to people in general, as `is_person` tells a person's kind.
fn fits_anyone(row: &Statement) -> bool {
    let Some(ClaimTie::Kind(id)) = &row.tie else {
        return false;
    };
    row.state == Standing::InUse && id.as_str().rsplit('/').next() == Some("person")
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
                        more: 0,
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
                more: 0,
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
                more: 0,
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
                About::Anyone => {
                    if !fits_anyone(r) {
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
                why: None,
                side: r.side(),
                claim: r.kind == Kind::Claim,
                yours: matches!(
                    r.tie,
                    Some(ClaimTie::Person(_) | ClaimTie::Trigger(_) | ClaimTie::Question(_))
                ) || r.tie.is_none() && r.compiled.is_some() && !r.legacy_claim(),
                record: r.helped as i64 - r.harmed as i64,
            })
        })
        .collect();
    // The people it is about. One ask can be put to several.
    let mut people: Vec<&EntityId> = Vec::new();
    match about {
        About::Anyone => {}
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
                About::Person(_) | About::Anyone => points.clone(),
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
        more: 0,
    })
}

/// What a rehearsal is about: who it is with, the decision and choice it practises, and the
/// words it answers.
pub(crate) struct Practised {
    pub person: EntityId,
    situation: Option<situations::Situation>,
    choice: Option<ChoiceTemplateId>,
    pub asked: Asked,
    /// The ask it answers, by its item's id.
    pub item: Option<String>,
    /// The last draft you practised, and what they said to it.
    pub draft: Option<String>,
    reply: Option<String>,
}

impl Practised {
    /// A decision with somebody, before anything is practised.
    pub fn deciding(sit: &situations::Situation, asked: Asked) -> Practised {
        Practised {
            person: sit.subject.clone(),
            situation: None,
            choice: None,
            asked,
            item: None,
            draft: None,
            reply: None,
        }
    }

    /// Read from a rehearsal as a page gets it.
    pub fn read(s: &Shared, w: &World, shown: &Value) -> Result<Practised> {
        let text = |name: &str| shown[name].as_str();
        let situation = match text("situation") {
            Some(id) => Some(advisor(s, w)?.situation(id)?),
            None => None,
        };
        let ask = &shown["ask"];
        let asked = match (ask["record"].as_str(), ask["sentence"].as_str(), &situation) {
            (Some(record), Some(sentence), _) => Asked::item(s.db(), record, sentence, s.now())?,
            (_, _, Some(sit)) => Asked::of(s.db(), sit, s.now())?,
            _ => Asked::default(),
        };
        let last = shown["turns"].as_array().and_then(|turns| turns.last());
        let last = last.unwrap_or(&Value::Null);
        let words = |of: &Value| of.as_str().map(str::to_owned);
        Ok(Practised {
            draft: words(&last["draft"]),
            reply: words(&last["reply"]["predictions"]["shown"]["says"]),
            person: EntityId::new(text("person").unwrap_or_default()),
            choice: text("choice").map(ChoiceTemplateId::new),
            item: ask["item"].as_str().map(str::to_owned),
            situation,
            asked,
        })
    }

    /// The words of the decision it practises.
    pub fn decision(&self) -> Option<&str> {
        self.situation.as_ref().map(|sit| sit.text.as_str())
    }

    /// What the guidance says of it, beside the app's own notes: before the first draft,
    /// what fits the words you answer, and then what your last draft goes against and what
    /// fits it. None when nothing applies.
    pub fn guidance(&self, s: &Shared, w: &World) -> Result<Option<Value>> {
        let about = match &self.situation {
            Some(sit) => About::Decision(sit, self.choice.as_ref()),
            None => About::Person(&self.person),
        };
        let found = look(s, w, about)?;
        let Some(draft) = &self.draft else {
            return Ok(shown(&match (&self.situation, &self.choice) {
                (Some(sit), Some(choice)) => found.for_choice(sit, choice, &self.asked, MOST),
                _ => found.fitting(&self.asked.hand(), MOST),
            }));
        };
        // What they said last is what you answer next: the simulated reply, or the ask.
        let found = found.checking(&AtHand {
            theirs: self.reply.as_ref().unwrap_or(&self.asked.theirs),
            yours: draft,
            ..AtHand::default()
        });
        Ok(found.with(on_draft(&found, draft)))
    }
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

/// The guidance of an answer. None when nothing applies.
pub(crate) fn shown(found: &Guidance) -> Option<Value> {
    found.with(found.followed().map(|p| json!(p)).collect())
}

/// The same for an answer that used some of the points only: a point it did not use is
/// not cited.
pub(crate) fn cited(found: &Guidance, used: &[String]) -> Option<Value> {
    let used = found.followed().filter(|p| used.contains(&p.quote.id));
    found.with(used.map(|p| json!(p)).collect())
}

/// What the answers say of a share next to a cited guide.
const SHARES: &str = "A guide says what tends to work for people in general. It does not change \
a simulated share.";

/// What your agent and the terminal ask guidance for.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wanted {
    #[serde(default)]
    person: Option<String>,
    #[serde(default)]
    situation: Option<String>,
    /// The words you are answering.
    #[serde(default)]
    message: Option<String>,
    /// The words you are about to send.
    #[serde(default)]
    draft: Option<String>,
    /// The title of a chapter to read in full.
    #[serde(default)]
    chapter: Option<String>,
}

/// `GET /guidance?person=<entity>` or `?situation=<id>`. Words alone ask what applies to
/// people in general.
pub(super) async fn door(State(s): State<Shared>, RawQuery(query): RawQuery) -> Response {
    read(s, move |s| {
        let mut wanted = Wanted::default();
        for (name, value) in crate::map::filter::fields(query.as_deref())? {
            match name.as_str() {
                "person" => wanted.person = Some(value),
                "situation" => wanted.situation = Some(value),
                _ => {}
            }
        }
        at_the_door(s, &wanted)
    })
    .await
}

/// `POST /guidance`: the same with the words at hand, `{"person": …, "message": …,
/// "draft": …}`, or for one chapter, `{"person": …, "chapter": …}`.
pub(super) async fn ask(State(s): State<Shared>, Json(b): Json<Wanted>) -> Response {
    read(s, move |s| at_the_door(s, &b)).await
}

/// Guidance as your agent and the terminal read it. Only the words they send choose among
/// many points: those of a decision may be kept on this machine, and which points fit
/// would tell of them.
///
/// The rule that chooses knows a message by the phrases it uses, and most messages use
/// others. So the answer also names every chapter: the agent chooses by what is meant, and
/// asks again for that chapter.
fn at_the_door(s: &Shared, wanted: &Wanted) -> Result<Value> {
    let w = world(s)?;
    let kept = Kept::stored(s, w.schema.clone())?;
    let host = format!("http://127.0.0.1:{}", s.info().port);
    let (all, about, address) = match (&wanted.situation, &wanted.person) {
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
        (None, None) => {
            ensure!(
                wanted.message.is_some() || wanted.draft.is_some() || wanted.chapter.is_some(),
                "Name a person or a situation, or give the words as message or draft"
            );
            (
                look(s, &w, About::Anyone)?,
                json!("people in general"),
                format!("{host}/world?methods=1"),
            )
        }
        _ => anyhow::bail!("Name a person or a situation, not both"),
    };
    // Of a whole mail, its author's own words.
    let own = |text: &Option<String>| own_text(text.as_deref().unwrap_or_default());
    let (message, draft) = (own(&wanted.message), own(&wanted.draft));
    let hand = AtHand {
        theirs: &message,
        yours: &draft,
        ..AtHand::default()
    };
    let found = match &wanted.chapter {
        Some(title) => all.of_chapter(title)?,
        None => all.fitting(&hand, ROOM),
    };
    let (found, withheld) = found.at_the_door(&kept);
    let mut out = json!({"about": about, "points": found.points, "conflicts": found.conflicts,
        "more": found.more, "note": SHARES, "withheld": withheld, "address": address});
    if found.more > 0 && wanted.chapter.is_none() {
        out["chapters"] = json!(all.chapters());
    }
    Ok(out)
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
        let now = now.find(|c| c.on == b.on && c.person == b.person);
        Ok(json!({"conflict": now.map(|c| c.in_short(&[]))}))
    })
    .await
}
