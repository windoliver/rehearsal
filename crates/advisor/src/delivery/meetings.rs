//! Before a meeting on your calendar (#136): a check-in that lists, for each person in it
//! you have records with, their asks you have not answered, open promises in both
//! directions, and open situations where raising it at the meeting is a choice.
//!
//! - A meeting is a calendar record (type `event`) at its latest version: not deleted,
//!   not cancelled, not all day, and starting after now. Each sitting of a repeating one
//!   is a meeting of its own ([`super::sittings`]).
//! - The people in it are its organiser and its attendees whose address is one of a
//!   person's keys. Its series is the entity its title is a key of, such as the meeting
//!   whose `series` is "weekly planning".
//! - An ask read off a message is an event and also an item you owe (#127). It is listed
//!   once, as their ask, with what they asked for.
//! - Raising it at the meeting is a choice that puts an event of the series' kind on the
//!   clock, such as an item on its agenda. A situation about the series, or about a person
//!   in the meeting, that lists one is listed.
//! - It is made for the batch before the meeting starts, in the run that sends that batch,
//!   and only then. With nothing open it is not made, so nothing is delivered. A meeting
//!   learned of after that batch went out gets none.
//! - It is a check-in: it goes out in a batch and takes no place in the daily limit. Its
//!   date is the meeting's start. A meeting cancelled, moved or deleted before then
//!   closes it.
//!
//! Nothing here calls a model: it reads records, action items and situations. Text from a
//! record is shown as data, never followed.

use commitments::view::Way;
use commitments::{Commitments, State as ItemState};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kernel::engine::World;
use kernel::nouns::{Change, EntityId, Event, EventId, Time, Value};
use scoring::observe::{Handles, handle};
use serde::{Deserialize, Serialize};
use store::Db;

use super::checkins::{CheckIn, CheckInKind, Moved};
use super::sittings::Calendar;
use super::{Delivery, clock, tables};
use crate::situations::asks::{ANSWERED, ASKED_YOU};
use crate::situations::{Advisor, Error, Result, Situation, State, display_name};

/// A calendar record's type in the envelope (§10).
pub const CALENDAR: &str = "event";

/// The meeting a check-in prepares you for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meeting {
    /// The calendar record.
    pub event: EventId,
    pub title: String,
    pub start: Time,
    /// The entity its title is a key of, such as a recurring meeting.
    pub series: Option<EntityId>,
    /// Each person in it with something open, the organiser first, then as invited.
    pub people: Vec<Person>,
    /// Open situations about its series where raising it at the meeting is a choice.
    pub to_raise: Vec<ToRaise>,
}

/// What is open with one person in the meeting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub entity: EntityId,
    pub name: String,
    /// Their asks you have not answered, oldest first.
    pub asks: Vec<OpenAsk>,
    pub you_owe: Vec<Promise>,
    pub owed_to_you: Vec<Promise>,
    /// Open situations about them where raising it at the meeting is a choice.
    pub to_raise: Vec<ToRaise>,
}

/// An ask of theirs with no answer from you after it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenAsk {
    /// The record of the ask.
    pub event: EventId,
    pub at: Time,
    /// What they asked for, when the ask was read off a message (#127).
    pub what: Option<String>,
}

/// An open action item between you and them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Promise {
    pub item: String,
    pub what: String,
    pub due: Option<Time>,
}

/// An open situation, and the choice that raises it at the meeting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToRaise {
    pub situation: String,
    pub text: String,
    pub choice: String,
    pub about: String,
}

impl Meeting {
    fn is_empty(&self) -> bool {
        self.people.is_empty() && self.to_raise.is_empty()
    }

    /// The check-in's words: the meeting, then one line for each person and one for what
    /// to raise there.
    fn text(&self, zone: &TimeZone) -> String {
        let when = jiff::Timestamp::from_second(self.start.0)
            .map(|t| {
                t.to_zoned(zone.clone())
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|_| self.start.to_string());
        let day = |t: Time| clock::date(zone, t).to_string();
        let mut lines = vec![format!("before \"{}\" at {when}.", self.title)];
        for p in &self.people {
            let mut said: Vec<String> = Vec::new();
            said.extend(p.asks.iter().map(|a| match &a.what {
                Some(what) => format!("asked you on {}, not answered: \"{what}\"", day(a.at)),
                None => format!("asked you on {}, not answered", day(a.at)),
            }));
            let promise = |how: &str, x: &Promise| match x.due {
                Some(d) => format!("{how} \"{}\" by {}", x.what, day(d)),
                None => format!("{how} \"{}\"", x.what),
            };
            said.extend(p.you_owe.iter().map(|x| promise("you owe", x)));
            said.extend(p.owed_to_you.iter().map(|x| promise("owes you", x)));
            said.extend(
                p.to_raise
                    .iter()
                    .map(|r| format!("\"{}\" can be raised here", r.text)),
            );
            lines.push(format!("{}: {}.", p.name, said.join("; ")));
        }
        if !self.to_raise.is_empty() {
            let raise: Vec<String> = self
                .to_raise
                .iter()
                .map(|r| format!("\"{}\"", r.text))
                .collect();
            lines.push(format!("To raise here: {}.", raise.join("; ")));
        }
        lines.join("\n")
    }
}

/// A calendar record read as a meeting: its title, start, and the addresses of the
/// people in it, organiser first. None if it is not one, or is cancelled.
pub(super) struct OnCalendar {
    title: String,
    pub(super) start: Time,
    addresses: Vec<String>,
}

/// Whether a calendar record says it is cancelled.
pub fn called_off(e: &Event) -> bool {
    e.fields
        .get("status")
        .and_then(Value::as_text)
        .is_some_and(|s| {
            let s = handle(s);
            s == "cancelled" || s == "canceled"
        })
}

pub(super) fn on_calendar(e: &Event) -> Option<OnCalendar> {
    if !is_on(e) || all_day(e) {
        return None;
    }
    let (title, addresses) = titled(e);
    Some(OnCalendar {
        title,
        start: Time::parse(e.fields.get("start")?.as_text()?).ok()?,
        addresses,
    })
}

/// A calendar record that was neither cancelled nor taken off.
fn is_on(e: &Event) -> bool {
    e.kind.as_str() == CALENDAR && !e.deleted && !e.erased && !called_off(e)
}

fn all_day(e: &Event) -> bool {
    e.fields.get("all_day") == Some(&Value::Bool(true))
}

/// What a calendar record is called, and the addresses in it, the organiser's first.
fn titled(e: &Event) -> (String, Vec<String>) {
    let text = |k: &str| e.fields.get(k).and_then(Value::as_text);
    let mut addresses: Vec<String> = text("sender_id").map(str::to_owned).into_iter().collect();
    addresses.extend(
        text("attendees")
            .and_then(|t| serde_json::from_str::<Vec<String>>(t).ok())
            .unwrap_or_default(),
    );
    (text("title").unwrap_or_default().to_owned(), addresses)
}

/// An event that takes whole days and does not repeat, with its first and its last day. Its
/// record ends on the day after.
fn whole_days(e: &Event) -> Option<(String, Vec<String>, (Date, Date))> {
    if !is_on(e) || !all_day(e) || e.fields.contains_key("recurrence") {
        return None;
    }
    let day = |k: &str| -> Option<Date> { e.fields.get(k)?.as_text()?.parse().ok() };
    let first = day("start")?;
    let last = day("end").and_then(|d| d.yesterday().ok());
    let (title, addresses) = titled(e);
    Some((
        title,
        addresses,
        (first, last.map_or(first, |d| d.max(first))),
    ))
}

fn store(e: impl std::fmt::Display) -> Error {
    Error::Store(e.to_string())
}

/// What your calendar has ahead, and whom of the people you know.
#[derive(Clone, Debug, PartialEq)]
pub struct Ahead {
    /// The calendar record.
    pub event: EventId,
    pub title: String,
    /// When it starts. None when it takes whole days.
    pub start: Option<Time>,
    /// Its first and its last day.
    pub days: (Date, Date),
    /// The organiser first, then as invited.
    pub people: Vec<EntityId>,
}

/// What `events`, the calendar's records, have from `now` until the end of the day `last`,
/// soonest first: the meetings that have not started, and the whole days that are not over.
/// Whole days that repeat are not read.
pub fn ahead(
    db: &Db,
    world: &World,
    events: &[Event],
    zone: &TimeZone,
    now: Time,
    last: Date,
) -> Result<Vec<Ahead>> {
    let handles = Handles::of_world(world);
    let of = |e: &Event, title: String, addresses: &[String], start, days| {
        let mut people: Vec<EntityId> = Vec::new();
        for person in addresses.iter().filter_map(|a| handles.owner(a)) {
            if !people.contains(person) {
                people.push(person.clone());
            }
        }
        Ahead {
            event: e.id.clone(),
            title,
            start,
            days,
            people,
        }
    };
    let until = Time(clock::start_of_next(zone, last).0 - 1);
    let calendar = Calendar::read(db, events, now, zone)?;
    let meetings = calendar.between(now, until).into_iter().filter_map(|s| {
        let m = on_calendar(s.event)?;
        let day = clock::date(zone, s.start);
        Some(of(
            s.event,
            m.title,
            &m.addresses,
            Some(s.start),
            (day, day),
        ))
    });
    let today = clock::date(zone, now);
    let whole = events.iter().filter_map(|e| {
        let (title, addresses, days) = whole_days(e)?;
        (days.1 >= today && days.0 <= last).then(|| of(e, title, &addresses, None, days))
    });
    let mut found: Vec<Ahead> = meetings.chain(whole).collect();
    found.sort_by_key(|a| (a.days.0, a.start));
    Ok(found)
}

impl<'a> Delivery<'a> {
    /// Make the check-in for each meeting whose batch runs now: the batch before it
    /// starts, not sent yet.
    pub(super) fn before_meeting(
        &self,
        advisor: &Advisor<'_>,
        calendar: &Calendar<'_>,
        events: &[Event],
        now: Time,
        moved: &mut Moved,
    ) -> Result<()> {
        let zone = &self.config().zone;
        let batch_times = &self.config().batch_times;
        let last_batch = tables::last_batch(self.db())?;
        let mut read: Option<Open<'a>> = None;
        // A later sitting has another batch before it.
        let Some(next_batch) = clock::next_slot(zone, batch_times, now) else {
            return Ok(());
        };
        for sitting in calendar.between(now, next_batch) {
            let Some(m) = on_calendar(sitting.event) else {
                continue;
            };
            let m = OnCalendar {
                start: sitting.start,
                ..m
            };
            let Some(slot) = clock::last_slot(zone, batch_times, Time(m.start.0 - 1)) else {
                continue;
            };
            if now < slot || last_batch.is_some_and(|b| b >= slot) {
                continue;
            }
            let key = sitting.key;
            if tables::has_key(self.db(), &key)? {
                continue;
            }
            if read.is_none() {
                read = Some(self.open(advisor, events, now)?);
            }
            let open = read.as_ref().expect("read above");
            let meeting = self.prepare(open, sitting.event, m)?;
            if meeting.is_empty() {
                continue;
            }
            let mut c = CheckIn::new(
                key,
                CheckInKind::BeforeMeeting,
                meeting.text(zone),
                slot,
                meeting.start,
                now,
            );
            c.subject = meeting.series.clone();
            c.meeting = Some(meeting);
            self.fire(c, moved)?;
        }
        Ok(())
    }

    /// What is open now, read once for every meeting of a run.
    fn open(&self, advisor: &Advisor<'_>, events: &[Event], now: Time) -> Result<Open<'a>> {
        let items = if commitments::present(self.db()).map_err(store)? {
            Some(Commitments::open(self.db()).map_err(store)?)
        } else {
            None
        };
        Ok(Open {
            handles: Handles::of_world(self.world()),
            asks: events
                .iter()
                .filter(|e| e.kind.as_str() == ASKED_YOU && e.at <= now)
                .cloned()
                .collect(),
            answers: events
                .iter()
                .filter(|e| e.kind.as_str() == ANSWERED && e.at <= now)
                .cloned()
                .collect(),
            items,
            situations: advisor
                .situations()?
                .into_iter()
                .filter(|s| matches!(s.state, State::Raised | State::Shown))
                .collect(),
        })
    }

    /// The meeting, with what is open with each person in it.
    fn prepare(&self, open: &Open<'_>, e: &Event, m: OnCalendar) -> Result<Meeting> {
        let world = self.world();
        let series = open
            .handles
            .owner(&m.title)
            .filter(|id| world.entities.contains_key(*id))
            .cloned();
        let agenda: Vec<_> = series
            .as_ref()
            .and_then(|s| world.schema.kinds.get(&world.entities[s].kind))
            .map(|k| k.events.keys().cloned().collect())
            .unwrap_or_default();
        let to_raise = |about: &EntityId| -> Vec<ToRaise> {
            open.situations
                .iter()
                .filter(|s| &s.subject == about)
                .filter_map(|s| raises(s, world, &agenda))
                .collect()
        };
        let mut people: Vec<Person> = Vec::new();
        for address in &m.addresses {
            let Some(entity) = open.handles.owner(address).cloned() else {
                continue;
            };
            if Some(&entity) == series.as_ref() || people.iter().any(|p| p.entity == entity) {
                continue;
            }
            // What you owe them, each with the record it came from.
            let mut you_owe: Vec<(Option<EventId>, Promise)> = Vec::new();
            let mut owed_to_you = Vec::new();
            if let Some(items) = &open.items {
                for b in items.between(&entity, &open.handles).map_err(store)? {
                    if b.state != ItemState::Open {
                        continue;
                    }
                    let p = Promise {
                        item: b.item,
                        what: b.what,
                        due: b.due,
                    };
                    match b.way {
                        Way::YouOwe => {
                            let from = items.item(&p.item).map_err(store)?.map(|i| i.record);
                            you_owe.push((from, p));
                        }
                        Way::OwedToYou => owed_to_you.push(p),
                    }
                }
            }
            // An ask read off a message is also an item you owe: it is listed once, here.
            let asks = open
                .asks
                .iter()
                .filter(|a| a.touches(&entity))
                .filter(|a| {
                    !open
                        .answers
                        .iter()
                        .any(|x| x.touches(&entity) && x.at > a.at)
                })
                .map(|a| {
                    let record = a.fields.get("record").and_then(Value::as_text);
                    let item = you_owe.iter().position(|(from, _)| {
                        record.is_some() && from.as_ref().map(EventId::as_str) == record
                    });
                    OpenAsk {
                        event: a.id.clone(),
                        at: a.at,
                        what: item.map(|i| you_owe.remove(i).1.what),
                    }
                })
                .collect();
            let person = Person {
                name: display_name(self.db(), world, &entity)?,
                to_raise: to_raise(&entity),
                entity,
                asks,
                you_owe: you_owe.into_iter().map(|(_, p)| p).collect(),
                owed_to_you,
            };
            let empty = person.asks.is_empty()
                && person.you_owe.is_empty()
                && person.owed_to_you.is_empty()
                && person.to_raise.is_empty();
            if !empty {
                people.push(person);
            }
        }
        Ok(Meeting {
            event: e.id.clone(),
            title: m.title,
            start: m.start,
            to_raise: series.as_ref().map(to_raise).unwrap_or_default(),
            series,
            people,
        })
    }
}

/// What is open, as one run reads it.
struct Open<'a> {
    handles: Handles,
    asks: Vec<Event>,
    answers: Vec<Event>,
    items: Option<Commitments<'a>>,
    situations: Vec<Situation>,
}

/// The situation's choice that raises it at the meeting: one that puts an event of the
/// series' kind on the clock.
fn raises(
    s: &Situation,
    world: &kernel::engine::World,
    agenda: &[kernel::nouns::EventType],
) -> Option<ToRaise> {
    let c = s.choices.iter().find(|c| {
        world
            .schema
            .choices
            .get(&c.choice)
            .is_some_and(|t| match &t.change {
                Change::Inject(events) => events.iter().any(|i| agenda.contains(&i.event)),
                _ => false,
            })
    })?;
    Some(ToRaise {
        situation: s.id.clone(),
        text: s.text.clone(),
        choice: c.choice.as_str().to_owned(),
        about: c.words().to_owned(),
    })
}
