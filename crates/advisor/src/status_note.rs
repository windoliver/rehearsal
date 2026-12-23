//! A draft status note of the week, for someone else (issue 137).
//!
//! The weekly review (package 4.6) is written for you: what was forecast, what happened,
//! what changes. This is the short note you write for a lead: from the week's records,
//! what landed, what is waiting and on whom since when, what you decided, and what is
//! next, at most a set number of lines, grouped by project. Each line cites its record:
//!
//! - landed: a project's `work/landed` record in the week, and a promise that ended done
//!   in the week, citing the record it was made in. A question you answered in a chat is
//!   talk and has no line, unless it named a date;
//! - waiting: a confirmed promise owed to you that is still open, since the record it was
//!   made in;
//! - decided: a choice you took in the week, by you in the app or by a message you sent,
//!   citing the record of the choice;
//! - next: a confirmed promise you owe that is still open, by its date, or an ask made
//!   of you (issue 127) that you have not answered.
//!
//! A line cites its record as the log holds it now: the edited message, and no line once
//! the message is deleted.
//!
//! A line's project is the `work/project` its record names, or reaches through a link
//! that carries it; for a decision, the situation's subject or the record that raised
//! it. A line with no one project goes under "Other". Promises in "maybe" are not listed.
//! No forecast or share appears: the note is words from records, and you add the rest.
//!
//! A door that holds back what is kept on this machine (issue 263) says which lines to
//! leave out before the limit is applied; they are counted, not shown.
//!
//! Drafting reads only. It stores nothing and sends nothing: you edit and copy the text.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kernel::api::{Cut, LogId, Row, Rows, Store};
use kernel::engine::{World, history};
use kernel::nouns::{EntityId, Event, EventId, Span, Time};
use serde::Serialize;
use store::Db;

use crate::situations::asks::ASKED_YOU;
use crate::situations::{Advisor, BY_MESSAGE, Result, TOOK, display_name};
use commitments::{Commitments, Item, Party, State};

/// The lines a note has unless you set another number.
pub const LINES: usize = 12;
/// The most lines a note can be set to.
pub const MAX_LINES: usize = 100;
/// The week a note covers: the seven days up to when it is drafted.
pub const WEEK: Span = Span(7 * 86_400);
/// The kind of entity a note groups by.
pub const PROJECT: &str = "work/project";
/// The record that says a project landed.
pub const LANDED: &str = "work/landed";
/// The heading of the lines tied to no one project.
pub const OTHER: &str = "Other";

/// The four parts of a project's lines, in the order the note gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Landed,
    Waiting,
    Decided,
    Next,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Landed => "landed",
            Part::Waiting => "waiting",
            Part::Decided => "decided",
            Part::Next => "next",
        }
    }
}

/// One line of the note, with the records it cites.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    pub part: Part,
    /// The line as the note shows it, without its citation.
    pub text: String,
    pub cites: Vec<EventId>,
    /// When what it says happened: the record's time, or when the promise was made.
    pub at: Time,
    /// For what is next: its date, if it has one.
    pub due: Option<Time>,
}

impl Line {
    /// Within a part: what is next by its date, undated last; otherwise oldest first.
    fn key(&self) -> (Part, Time, Time, &str) {
        let when = match self.part {
            Part::Next => self.due.unwrap_or(Time::LATEST),
            _ => self.at,
        };
        (self.part, when, self.at, &self.text)
    }
}

/// The lines of one project, or of none.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Group {
    /// None: the lines tied to no one project.
    pub project: Option<EntityId>,
    pub name: String,
    pub lines: Vec<Line>,
}

/// A draft status note of the week.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StatusNote {
    pub from: Time,
    pub to: Time,
    /// The most lines it has.
    pub limit: usize,
    /// The rule that groups and orders its lines, in words.
    pub order: String,
    pub groups: Vec<Group>,
    /// Lines past the limit, left out.
    pub left_out: usize,
    /// Lines kept on this machine, not shown at this door and not counted in the limit.
    pub withheld: usize,
    /// The note as you edit and copy it, each line with its citation.
    pub text: String,
}

/// The rule that groups and orders a note's lines, in words.
pub fn order(limit: usize) -> String {
    format!(
        "Grouped by the project each line's record names, the project with the latest \
         record first; lines that name no one project come last, under \u{201c}{OTHER}\u{201d}. \
         In each: landed, waiting, decided, next; next by its date, then those with no date, \
         oldest first; the rest oldest first. \
         At most {limit} lines; past that, the last in this order are left out."
    )
}

/// Draft the note of the seven days up to `now`, with at most `lines` lines, dates in
/// `zone`. Reads only.
pub fn draft(
    db: &Db,
    world: &World,
    zone: &TimeZone,
    lines: usize,
    now: Time,
) -> Result<StatusNote> {
    draft_with_bindings(db, world, zone, lines, now, |_| Vec::new())
}

/// Also consider explicitly linked record identifiers. Map visibility and
/// links inferred from names never decide the project of a note.
pub fn draft_with_bindings(
    db: &Db,
    world: &World,
    zone: &TimeZone,
    lines: usize,
    now: Time,
    bindings: impl Fn(&Event) -> Vec<EntityId>,
) -> Result<StatusNote> {
    draft_with_citations(
        db,
        world,
        zone,
        lines,
        now,
        bindings,
        |_, _| false,
        |id, _| id.to_string(),
    )
}

/// Format citations only after ordering and truncation, using the same visible
/// records as the draft. The structured lines always retain their record IDs.
/// `held` is given the entities a line is about and the records it cites, and says
/// whether to leave it out.
#[allow(clippy::too_many_arguments)]
pub fn draft_with_citations(
    db: &Db,
    world: &World,
    zone: &TimeZone,
    lines: usize,
    now: Time,
    bindings: impl Fn(&Event) -> Vec<EntityId>,
    mut held: impl FnMut(&[&EntityId], &[&Event]) -> bool,
    mut cite: impl FnMut(&EventId, Option<&Event>) -> String,
) -> Result<StatusNote> {
    let limit = lines.clamp(1, MAX_LINES);
    let from = Time(now.0 - WEEK.0);
    let in_week = |t: Time| t > from && t <= now;
    // The log as of now, as `triggers::observed` reads it. A choice taken in the second
    // its situation was raised is dated a second later, inside its nudge's window
    // (`nudge::stamp`), though it is already stored and listed: its line cites it too.
    let Rows { rows, .. } = db.read(LogId::Observed, &Cut { recorded_at: now })?;
    let stored = || {
        rows.iter().filter_map(|r| match r {
            Row::Event(e) => Some(e),
            _ => None,
        })
    };
    let events = history(stored(), now.plus(Span(1)), now);
    let taken = history(
        stored().filter(|e| e.kind.as_str() == TOOK && e.at > now),
        Time::LATEST,
        now,
    );
    let by_id: BTreeMap<&str, &Event> = events
        .iter()
        .chain(&taken)
        .map(|e| (e.id.as_str(), e))
        .collect();
    let year = date(zone, now).year();
    let day = |t: Time| day(zone, t, year);
    let name = |id: &EntityId| display_name(db, world, id);
    let project_of = |id: &EventId| {
        let event = *by_id.get(id.as_str())?;
        let source = event
            .fields
            .get("record")
            .and_then(|v| v.as_text())
            .and_then(|key| by_id.get(key))
            .copied()
            .unwrap_or(event);
        project(world, event, bindings(source))
    };

    // Each line, under its project, with the other entities it is about.
    let mut found: Vec<(Option<EntityId>, Line, Vec<EntityId>)> = Vec::new();

    // Landed: the projects the tracker shows landed this week.
    for e in events
        .iter()
        .filter(|e| e.kind.as_str() == LANDED && in_week(e.at))
    {
        let p = project(world, e, bindings(e));
        let what = match &p {
            Some(p) => name(p)?,
            None => names(db, world, &e.entities)?,
        };
        found.push((
            p,
            line(
                Part::Landed,
                format!("Landed: {what}, {}", day(e.at)),
                e,
                None,
            ),
            e.entities.clone(),
        ));
    }

    // Promises: kept this week, owed to you, and owed by you.
    if commitments::present(db).map_err(store_error)? {
        let c = Commitments::open(db).map_err(store_error)?;
        for i in c.all().map_err(store_error)? {
            let Some((part, text)) = promise_line(db, world, &i, &in_week, &day)? else {
                continue;
            };
            let Some(record) = current(db, &by_id, &i.record)? else {
                continue;
            };
            let in_chat = by_id
                .get(record.as_str())
                .is_some_and(|e| e.fields.contains_key("channel_id"));
            if part == Part::Landed && in_chat && i.due.is_none() && asked(&i) {
                continue;
            }
            let parties = [&i.owner, &i.to].into_iter().filter_map(|p| match p {
                Party::Person {
                    entity: Some(e), ..
                } => Some(e.clone()),
                _ => None,
            });
            found.push((
                project_of(&record),
                Line {
                    part,
                    text,
                    cites: vec![record],
                    at: if part == Part::Landed {
                        i.ended_at.unwrap_or(i.found_at)
                    } else {
                        i.found_at
                    },
                    due: i.due,
                },
                parties.collect(),
            ));
        }
    }

    // Decided: the choices you took this week, by you or by a message you sent.
    let advisor = Advisor::new(db, world, Vec::new())?;
    for d in advisor.decisions()? {
        let (Some(record), true) = (d.record.as_ref(), in_week(d.at)) else {
            continue;
        };
        if d.by != "you" && d.by != "message" {
            continue;
        }
        let s = advisor.situation(&d.situation)?;
        let about = match d.choice.as_deref() {
            Some(choice) => s
                .choices
                .iter()
                .find(|c| c.choice.as_str() == choice)
                .map_or_else(|| choice.to_owned(), |c| c.words().to_owned()),
            None => "something not listed".to_owned(),
        };
        let by = if d.by == "message" {
            format!(" ({BY_MESSAGE})")
        } else {
            String::new()
        };
        let p = world
            .entities
            .get(&s.subject)
            .filter(|e| e.kind.as_str() == PROJECT)
            .map(|e| e.id.clone())
            .or_else(|| s.raised_by.as_ref().and_then(project_of));
        found.push((
            p,
            Line {
                part: Part::Decided,
                text: format!(
                    "Decided: {about}, on \u{201c}{}\u{201d}, {}{by}",
                    s.text,
                    day(d.at)
                ),
                cites: vec![EventId::new(record.as_str())],
                at: d.at,
                due: None,
            },
            vec![s.subject.clone()],
        ));
    }

    let mut shown = Vec::new();
    let mut withheld = 0;
    for (p, l, about) in found {
        let about: Vec<&EntityId> = p.iter().chain(&about).collect();
        let cited: Vec<&Event> = l
            .cites
            .iter()
            .filter_map(|id| by_id.get(id.as_str()).copied())
            .collect();
        if held(&about, &cited) {
            withheld += 1;
        } else {
            shown.push((p, l));
        }
    }
    let mut groups = group(db, world, shown)?;
    let left_out = keep(&mut groups, limit);
    let text = text(
        &groups,
        withheld,
        &day(from),
        &date_with_year(zone, now),
        |id| cite(id, by_id.get(id.as_str()).copied()),
    );
    Ok(StatusNote {
        from,
        to: now,
        limit,
        order: order(limit),
        groups,
        left_out,
        withheld,
        text,
    })
}

/// The version of a record the log holds now: itself, or the edit that replaced it. None
/// when it was deleted.
pub(crate) fn current(
    db: &Db,
    held: &BTreeMap<&str, &Event>,
    id: &EventId,
) -> Result<Option<EventId>> {
    if held.contains_key(id.as_str()) {
        return Ok(Some(id.clone()));
    }
    let versions: Vec<String> = db.read_sql(|c| {
        c.prepare(
            "WITH RECURSIVE v(id) AS (
                 SELECT ?1 UNION SELECT o.id FROM observed o JOIN v ON o.supersedes = v.id)
             SELECT id FROM v",
        )?
        .query_map([id.as_str()], |r| r.get(0))?
        .collect()
    })?;
    Ok(versions
        .into_iter()
        .find(|v| held.contains_key(v.as_str()))
        .map(EventId::new))
}

/// An ask made of you: you promised nothing, so it is theirs to quote, yours to answer.
fn asked(i: &Item) -> bool {
    i.owner.is_you() && i.label.starts_with(ASKED_YOU)
}

/// A promise's line, if it has one this week: kept this week, still owed to you, or
/// still owed by you. Promises in "maybe", and those between two other people, have none.
fn promise_line(
    db: &Db,
    world: &World,
    i: &Item,
    in_week: &dyn Fn(Time) -> bool,
    day: &dyn Fn(Time) -> String,
) -> Result<Option<(Part, String)>> {
    let party = |p: &Party| -> Result<String> {
        Ok(match p {
            Party::You => "you".to_owned(),
            Party::Person {
                entity: Some(e), ..
            } => display_name(db, world, e)?,
            other => other.name(),
        })
    };
    let mine = i.owner.is_you();
    if !mine && !i.to.is_you() {
        return Ok(None);
    }
    let ask = asked(i);
    let due = || match i.due {
        Some(d) if i.due_from_text => format!("due {}, read from the message", day(d)),
        Some(d) => format!("due {}", day(d)),
        None => "no date set".to_owned(),
    };
    Ok(match i.state {
        State::Done if ask && i.ended_at.is_some_and(in_week) => {
            let when = i.ended_at.map(day).unwrap_or_default();
            Some((
                Part::Landed,
                format!(
                    "Landed: answered {} on \u{201c}{}\u{201d}, {when}",
                    party(&i.to)?,
                    i.what
                ),
            ))
        }
        State::Open if ask => Some((
            Part::Next,
            format!(
                "Next: answer {} on \u{201c}{}\u{201d}, {}",
                party(&i.to)?,
                i.what,
                due()
            ),
        )),
        State::Done if i.ended_at.is_some_and(in_week) => {
            let with = if mine {
                format!("for {}", party(&i.to)?)
            } else {
                format!("by {}", party(&i.owner)?)
            };
            let when = i.ended_at.map(day).unwrap_or_default();
            Some((Part::Landed, format!("Landed: {}, {with}, {when}", i.what)))
        }
        State::Open if mine => Some((
            Part::Next,
            format!("Next: {}, for {}, {}", i.what, party(&i.to)?, due()),
        )),
        State::Open => Some((
            Part::Waiting,
            format!(
                "Waiting on {} since {}: {}",
                party(&i.owner)?,
                day(i.found_at),
                i.what
            ),
        )),
        _ => None,
    })
}

fn line(part: Part, text: String, e: &Event, due: Option<Time>) -> Line {
    Line {
        part,
        text,
        cites: vec![e.id.clone()],
        at: e.at,
        due,
    }
}

/// The one project a record names or reaches through a link that carries it. None when
/// it reaches none, or more than one.
fn project(world: &World, e: &Event, bindings: Vec<EntityId>) -> Option<EntityId> {
    let mut reached = world
        .route(e)
        .into_iter()
        .chain(bindings)
        .filter(|id| {
            world
                .entities
                .get(id)
                .is_some_and(|e| e.kind.as_str() == PROJECT)
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter();
    match (reached.next(), reached.next()) {
        (Some(p), None) => Some(p),
        _ => None,
    }
}

fn names(db: &Db, world: &World, ids: &[EntityId]) -> Result<String> {
    let all = ids
        .iter()
        .map(|id| display_name(db, world, id))
        .collect::<Result<Vec<_>>>()?;
    Ok(all.join(", "))
}

/// The lines in groups: a project's lines in its parts' order, the project with the
/// latest line first, the lines with no one project last.
fn group(db: &Db, world: &World, found: Vec<(Option<EntityId>, Line)>) -> Result<Vec<Group>> {
    let mut by: BTreeMap<Option<EntityId>, Vec<Line>> = BTreeMap::new();
    for (p, l) in found {
        by.entry(p).or_default().push(l);
    }
    let mut groups = Vec::new();
    for (project, mut lines) in by {
        lines.sort_by(|a, b| a.key().cmp(&b.key()));
        let name = match &project {
            Some(p) => display_name(db, world, p)?,
            None => OTHER.to_owned(),
        };
        groups.push(Group {
            project,
            name,
            lines,
        });
    }
    let latest = |g: &Group| g.lines.iter().map(|l| l.at).max().unwrap_or(Time::EARLIEST);
    groups.sort_by(|a, b| {
        a.project
            .is_none()
            .cmp(&b.project.is_none())
            .then(latest(b).cmp(&latest(a)))
            .then(a.name.cmp(&b.name))
    });
    Ok(groups)
}

/// Keep the first `limit` lines in order; drop the groups left empty. Returns how many
/// were left out.
fn keep(groups: &mut Vec<Group>, limit: usize) -> usize {
    let mut room = limit;
    let mut left_out = 0;
    for g in groups.iter_mut() {
        let kept = g.lines.len().min(room);
        left_out += g.lines.len() - kept;
        g.lines.truncate(kept);
        room -= kept;
    }
    groups.retain(|g| !g.lines.is_empty());
    left_out
}

/// The note as you edit and copy it.
fn text(
    groups: &[Group],
    withheld: usize,
    from: &str,
    to: &str,
    mut cite: impl FnMut(&EventId) -> String,
) -> String {
    let mut out = format!("Status, {from} to {to}\n");
    if groups.is_empty() && withheld > 0 {
        out.push_str("\nThis week's lines are kept on this machine and not shown here.\n");
    } else if groups.is_empty() {
        out.push_str(
            "\nNothing landed, waits, was decided or comes next in this week's records.\n",
        );
    }
    for g in groups {
        out.push('\n');
        out.push_str(&g.name);
        out.push('\n');
        for l in &g.lines {
            let cites: Vec<String> = l.cites.iter().map(&mut cite).collect();
            out.push_str(&format!("- {} [{}]\n", l.text, cites.join(", ")));
        }
    }
    out
}

fn date(zone: &TimeZone, t: Time) -> jiff::civil::Date {
    Timestamp::from_second(t.0)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(zone.clone())
        .date()
}

/// A day as the note writes it, such as "Tue 17 Mar", with the year when it is not the
/// note's.
fn day(zone: &TimeZone, t: Time, year: i16) -> String {
    let d = date(zone, t);
    if d.year() == year {
        d.strftime("%a %-d %b").to_string()
    } else {
        d.strftime("%a %-d %b %Y").to_string()
    }
}

fn date_with_year(zone: &TimeZone, t: Time) -> String {
    date(zone, t).strftime("%a %-d %b %Y").to_string()
}

fn store_error(e: commitments::CommitmentsError) -> crate::situations::Error {
    crate::situations::Error::Store(e.to_string())
}
