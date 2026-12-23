//! Reply windows in working time (§08 "Reply window"): 4 working hours for chat and 2
//! working days for email, set per question template. Working hours are the recipient's
//! when a calendar gives them, otherwise yours: Monday to Friday, 09:00 to 18:00, in the
//! machine's time zone.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kernel::nouns::{EntityId, Span, Time};

/// The window a question template is given: its own horizon, or a length of working time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// The template's `horizon`, on the clock.
    Horizon,
    /// This many working hours.
    WorkingHours(u32),
    /// This many working days: each the length of one working day's hours.
    WorkingDays(u32),
}

/// A chat message: 4 working hours.
pub const CHAT: Window = Window::WorkingHours(4);
/// An email: 2 working days.
pub const EMAIL: Window = Window::WorkingDays(2);

/// When someone works: which days, and from when to when, in one time zone.
#[derive(Clone, Debug)]
pub struct WorkingHours {
    pub zone: TimeZone,
    /// Monday first.
    pub days: [bool; 7],
    /// Minutes after midnight, wall clock.
    pub start: u32,
    pub end: u32,
}

impl WorkingHours {
    /// Monday to Friday, 09:00 to 18:00, in `zone`.
    pub fn office(zone: TimeZone) -> WorkingHours {
        WorkingHours {
            zone,
            days: [true, true, true, true, true, false, false],
            start: 9 * 60,
            end: 18 * 60,
        }
    }

    /// Yours, when no calendar says otherwise: office hours in the machine's time zone.
    pub fn yours() -> WorkingHours {
        WorkingHours::office(TimeZone::system())
    }

    /// The working time in one working day.
    pub fn day(&self) -> Span {
        Span(i64::from(self.end.saturating_sub(self.start)) * 60)
    }

    /// The moment `working` of working time has passed after `from`. Time outside the
    /// working hours does not count. Changes of clock in the zone are the zone's.
    pub fn after(&self, from: Time, working: Span) -> Result<Time, String> {
        if working.0 <= 0 {
            return Ok(from);
        }
        if !self.days.contains(&true) || self.end <= self.start || self.end > 24 * 60 {
            return Err("these working hours hold no working time".into());
        }
        let start = Timestamp::from_second(from.0).map_err(|e| e.to_string())?;
        let mut date = start.to_zoned(self.zone.clone()).date();
        let mut left = working.0;
        // Every working day has some working time, so this many days always suffice.
        let most = 7 * (working.0 / self.day().0.max(1) + 2);
        for _ in 0..most {
            let weekday = date.weekday().to_monday_zero_offset() as usize;
            if self.days[weekday] {
                let open = self.wall(date, self.start)?.max(from.0);
                let close = self.wall(date, self.end)?;
                if open < close {
                    if left <= close - open {
                        return Ok(Time(open + left));
                    }
                    left -= close - open;
                }
            }
            date = date.tomorrow().map_err(|e| e.to_string())?;
        }
        Err("the working time does not end".into())
    }

    /// The last second of what is due `due`. A date given as a day is kept as its last
    /// second in UTC, and here that day ends on this clock.
    pub fn ends(&self, due: Time) -> Time {
        if due.0.rem_euclid(86_400) != 86_399 {
            return due;
        }
        let day = Timestamp::from_second(due.0).map(|t| t.to_zoned(TimeZone::UTC).date());
        day.map_err(|e| e.to_string())
            .and_then(|day| self.wall(day, 24 * 60))
            .map_or(due, |next| Time(next - 1))
    }

    /// The moment a wall-clock time, in minutes after midnight, falls on `date` here.
    fn wall(&self, date: Date, minutes: u32) -> Result<i64, String> {
        let (date, minutes) = if minutes == 24 * 60 {
            (date.tomorrow().map_err(|e| e.to_string())?, 0)
        } else {
            (date, minutes)
        };
        let hour = i8::try_from(minutes / 60).map_err(|e| e.to_string())?;
        let minute = i8::try_from(minutes % 60).map_err(|e| e.to_string())?;
        let zoned = date
            .at(hour, minute, 0, 0)
            .to_zoned(self.zone.clone())
            .map_err(|e| e.to_string())?;
        Ok(zoned.timestamp().as_second())
    }
}

/// Whose working hours a window is counted in: the recipient's when a calendar gives
/// them, otherwise yours.
#[derive(Clone, Debug)]
pub struct Calendars {
    pub yours: WorkingHours,
    pub of: BTreeMap<EntityId, WorkingHours>,
}

impl Default for Calendars {
    fn default() -> Self {
        Calendars {
            yours: WorkingHours::yours(),
            of: BTreeMap::new(),
        }
    }
}

impl Calendars {
    /// Only your hours.
    pub fn only(yours: WorkingHours) -> Calendars {
        Calendars {
            yours,
            of: BTreeMap::new(),
        }
    }

    /// The hours a window for `recipient` is counted in.
    pub fn for_recipient(&self, recipient: &EntityId) -> &WorkingHours {
        self.of.get(recipient).unwrap_or(&self.yours)
    }
}

impl Window {
    /// The due time of a question opened at `opened` for `recipient`: the template's
    /// `horizon`, or the working time counted in the recipient's hours.
    pub fn due(
        &self,
        opened: Time,
        horizon: Span,
        recipient: &EntityId,
        calendars: &Calendars,
    ) -> Result<Time, String> {
        let hours = calendars.for_recipient(recipient);
        match *self {
            Window::Horizon => Ok(opened.plus(horizon)),
            Window::WorkingHours(n) => hours.after(opened, Span(i64::from(n) * 3_600)),
            Window::WorkingDays(n) => hours.after(opened, Span(i64::from(n) * hours.day().0)),
        }
    }
}
