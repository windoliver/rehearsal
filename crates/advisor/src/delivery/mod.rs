//! Check-ins and delivery (package 4.6; design §02 "Check-ins", §04 "Nudge" and "Plan",
//! §08 "Nudge and check-in", the defaults "Daily limit", "Batches", "Unanswered check-in"
//! and "Dismissals and answers"; specification `[Nudge]`).
//!
//! What reaches you, when, and what comes back to ask:
//!
//! - [`checkins`]: check-ins are triggers that read the clock. After a choice you took,
//!   the app comes back when the forecast window closes and shows what it forecast beside
//!   what happened; before a date it offers the comparison one working day ahead; the
//!   weekly review runs at the time set (Monday 09:00 by default); a plan record fires at
//!   its cue and lapses at its expiry; and a pack's trigger that raises a check-in fires
//!   here, one open check-in per trigger and subject. A coding-agent session waiting for
//!   your answer is listed under "You owe" (#274), not raised here. When no record can
//!   show a result, a check-in asks one question with fixed answers. Your answer is stored as an
//!   observed event from "you, in the app"; left unanswered for 3 days, the forecast goes
//!   void with the reason "unanswered", and nothing else changes.
//! - The queue and its batches, here: every situation and check-in is a nudge record
//!   with a date. Batches run at the batch times in the machine's time zone, and a server
//!   that was down catches up with one batch, never a backlog. At most 3 new situations
//!   a day; check-ins, and situations raised by action items due within a day, do not
//!   count; anything due today or tomorrow comes anyway as one grouped line. The rest
//!   waits in "later", by due time. Nothing is delivered after its date: what was not
//!   delivered in time is listed as missed.
//! - [`meetings`]: before a meeting on your calendar, a check-in with what is open with
//!   each person in it: their asks you have not answered, promises in both directions,
//!   and situations that can be raised there (#136).
//! - [`links`]: the first step of a choice you took becomes an action item, and an item
//!   that is late or at risk raises a situation, once.
//! - [`notify`]: local notifications, only if you turn them on.
//!
//! Nothing here sends a message to anyone. A notification is a line on this machine, and
//! carries counts, never the text of a record.

pub mod checkins;
pub mod clock;
pub mod links;
pub mod meetings;
pub mod notify;
mod sittings;
mod tables;

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kernel::api::{LogId, Row, Store};
use kernel::engine::World;
use kernel::ledger::digest;
use kernel::nouns::{EntityId, Event, EventId, EventType, Span, Time, Value};
use serde::{Deserialize, Serialize};
use store::Db;

use crate::situations::{Advisor, Result, Situation, State, Verdict};
use crate::triggers::Template;
use clock::Minutes;

pub use checkins::{
    Asked, CheckIn, CheckInKind, CheckInState, ChoiceLine, Compared, ProposalShown, Review,
    ReviewLine,
};
pub use meetings::{Meeting, OpenAsk, Person, Promise, ToRaise};
pub use notify::{Desktop, Note, Notify, Silent};

/// How long a check-in question waits for your answer before its forecast goes void.
pub const UNANSWERED_AFTER: Span = Span(3 * 86_400);

/// What delivery reads from `settings.toml`, and the zone it reads the clock in.
#[derive(Clone, Debug)]
pub struct Config {
    /// New situations a day.
    pub daily_limit: u32,
    /// When batches run, in minutes after midnight on the wall clock.
    pub batch_times: Vec<Minutes>,
    /// The weekly review: the day (Monday 0) and the time. `None`: switched off.
    pub review: Option<(usize, Minutes)>,
    /// Local notifications, off unless you turn them on.
    pub notifications: bool,
    /// What a notification counts: anything due within this.
    pub due_within: Span,
    pub zone: TimeZone,
    /// Your working days, Monday first.
    pub working_days: [bool; 7],
}

impl Default for Config {
    /// The design's defaults: 3 a day; batches at 08:30, 13:00 and 17:30; the review on
    /// Monday at 09:00; notifications off; the machine's time zone; Monday to Friday.
    fn default() -> Config {
        Config {
            daily_limit: 3,
            batch_times: vec![8 * 60 + 30, 13 * 60, 17 * 60 + 30],
            review: Some((0, 9 * 60)),
            notifications: false,
            due_within: Span(24 * 3_600),
            zone: TimeZone::system(),
            working_days: [true, true, true, true, true, false, false],
        }
    }
}

/// What a nudge delivers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NudgeKind {
    Situation,
    CheckIn,
}

impl NudgeKind {
    pub fn name(self) -> &'static str {
        match self {
            NudgeKind::Situation => "situation",
            NudgeKind::CheckIn => "check_in",
        }
    }

    pub fn parse(text: &str) -> Option<NudgeKind> {
        [NudgeKind::Situation, NudgeKind::CheckIn]
            .into_iter()
            .find(|k| k.name() == text)
    }
}

/// Where a nudge stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NudgeState {
    /// Not delivered yet: in "later" once it is ready.
    Waiting,
    Delivered,
    /// Its date passed before it was delivered. Listed, never delivered late.
    Missed,
    /// What it delivers ended before it was delivered: you acted on it elsewhere, or it
    /// closed by itself.
    Ended,
    /// As first worded only: its date passed and nothing listed it.
    Lapsed,
}

impl NudgeState {
    pub fn name(self) -> &'static str {
        match self {
            NudgeState::Waiting => "waiting",
            NudgeState::Delivered => "delivered",
            NudgeState::Missed => "missed",
            NudgeState::Ended => "ended",
            NudgeState::Lapsed => "lapsed",
        }
    }

    pub fn parse(text: &str) -> Option<NudgeState> {
        [
            NudgeState::Waiting,
            NudgeState::Delivered,
            NudgeState::Missed,
            NudgeState::Ended,
            NudgeState::Lapsed,
        ]
        .into_iter()
        .find(|s| s.name() == text)
    }
}

/// A nudge record (§04): a situation or a check-in, when it was delivered, in which
/// batch, and how it closed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nudge {
    pub id: String,
    pub kind: NudgeKind,
    /// The situation or check-in it delivers.
    pub of: String,
    /// It may be delivered from this time.
    pub ready_at: Time,
    /// Its date: nothing is delivered at or after it.
    pub due: Time,
    /// It counts toward the daily limit.
    pub counts: bool,
    /// It may be delivered now: a situation not held back.
    pub eligible: bool,
    pub state: NudgeState,
    pub delivered_at: Option<Time>,
    /// The batch time it went out at.
    pub batch: Option<Time>,
    /// It went out in the grouped line of things due today or tomorrow.
    pub grouped: bool,
    pub closed_at: Option<Time>,
    pub made_at: Time,
}

/// One batch: what went out, in the grouped line, and what waits in "later".
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Batch {
    /// The batch time it stands for. A catch-up batch stands for the latest one missed.
    pub slot: Time,
    pub delivered: Vec<String>,
    pub grouped: Vec<String>,
    pub later: Vec<String>,
    pub notified: bool,
}

/// What one run of delivery did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Delivered {
    /// Nudges listed as missed now.
    pub missed: Vec<String>,
    pub batch: Option<Batch>,
}

/// What one tick did: the check-ins, the queue, and the delivery.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Ticked {
    pub check_ins: checkins::Moved,
    pub queued: Vec<String>,
    pub ended: Vec<String>,
    pub delivered: Delivered,
    pub problems: Vec<String>,
}

/// What reaches you, as a screen shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Board {
    /// Delivered today, one by one.
    pub today: Vec<Nudge>,
    /// Delivered today in the grouped line: due today or tomorrow.
    pub grouped: Vec<Nudge>,
    /// Over the limit, by due time.
    pub later: Vec<Nudge>,
    /// Past their date and never delivered.
    pub missed: Vec<Nudge>,
    pub next_batch: Option<Time>,
    pub daily_limit: u32,
    /// Check-ins that have fired and are still open.
    pub check_ins: Vec<CheckIn>,
    /// The next weekly review, unless it is switched off.
    pub review_at: Option<Time>,
}

/// The rules as first worded, one switch per flaw of `[Nudge]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// An item over the limit waits even when due within a day, and a missed item is
    /// not listed.
    OverLimitExpires,
    /// A server that starts after a check-in's date delivers it late.
    LateCheckIn,
    /// Each sync where a check-in trigger's condition holds opens another check-in.
    DuplicateSituation,
}

/// The entities a record's confirmed identifiers name.
type Identifiers<'a> = &'a dyn Fn(&Event) -> Vec<EntityId>;

/// Delivery over a data folder and the world its packs make.
pub struct Delivery<'a> {
    db: &'a Db,
    world: &'a World,
    config: Config,
    identifiers: Option<Identifiers<'a>>,
    prompts: Option<learn::proposal::PromptSet>,
    over_limit_expires: bool,
    late_check_in: bool,
    duplicate_situation: bool,
}

impl<'a> Delivery<'a> {
    pub fn new(db: &'a Db, world: &'a World, config: Config) -> Result<Delivery<'a>> {
        tables::make(db)?;
        Ok(Delivery {
            db,
            world,
            config,
            identifiers: None,
            prompts: None,
            over_limit_expires: false,
            late_check_in: false,
            duplicate_situation: false,
        })
    }

    /// How a record's confirmed identifiers name entities, for the pass `link` runs, as in
    /// [`Advisor::with_identifiers`].
    pub fn with_identifiers(mut self, named: Identifiers<'a>) -> Delivery<'a> {
        self.identifiers = Some(named);
        self
    }

    /// The prompt set a proposal you approve in the weekly review is applied to.
    pub fn with_prompts(mut self, base: learn::proposal::PromptSet) -> Delivery<'a> {
        self.prompts = Some(base);
        self
    }

    /// Delivery with the rules as first worded, one switch per flaw.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(mut self, flaws: &[FirstWording]) -> Delivery<'a> {
        self.over_limit_expires = flaws.contains(&FirstWording::OverLimitExpires);
        self.late_check_in = flaws.contains(&FirstWording::LateCheckIn);
        self.duplicate_situation = flaws.contains(&FirstWording::DuplicateSituation);
        self
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn db(&self) -> &'a Db {
        self.db
    }

    pub(crate) fn world(&self) -> &'a World {
        self.world
    }

    fn advisor(&self) -> Result<Advisor<'a>> {
        Advisor::new(self.db, self.world, Vec::new())
    }

    /// Append your action, or the app's reading, to the observed log. The log never goes
    /// back in time: it is recorded no earlier than the last thing stored.
    pub(crate) fn append(
        &self,
        kind: &str,
        entities: Vec<EntityId>,
        fields: BTreeMap<String, Value>,
        now: Time,
    ) -> Result<Event> {
        let mut event = Event {
            id: EventId::new(""),
            kind: EventType::new(kind),
            at: now,
            recorded_at: now,
            entities,
            fields,
            content_key: None,
            supersedes: None,
            deleted: false,
            erased: false,
        };
        event.id = EventId::new(format!("app-{}", &digest(&event)[..20]));
        let mut tries = 0;
        loop {
            let last: i64 = self.db.read_sql(|c| {
                c.query_row(
                    "SELECT max(coalesce((SELECT max(recorded_at) FROM observed), 0),
                                coalesce((SELECT max(recorded_at) FROM cursors), 0))",
                    [],
                    |r| r.get(0),
                )
            })?;
            event.recorded_at = Time(now.0.max(last));
            match self.db.append(
                LogId::Observed,
                event.recorded_at,
                &[Row::Event(event.clone())],
                None,
            ) {
                Ok(_) => return Ok(event),
                Err(_) if tries < 2 => tries += 1,
                Err(e) => return Err(e.into()),
            }
        }
    }

    // -----------------------------------------------------------------------
    // The queue

    /// Queue a nudge for a situation or a check-in. One already queued is kept as it is.
    pub fn queue(
        &self,
        kind: NudgeKind,
        of: &str,
        ready_at: Time,
        due: Time,
        counts: bool,
        now: Time,
    ) -> Result<bool> {
        tables::queue(
            self.db,
            &Nudge {
                id: nudge_id(kind, of),
                kind,
                of: of.to_owned(),
                ready_at,
                due,
                counts,
                eligible: true,
                state: NudgeState::Waiting,
                delivered_at: None,
                batch: None,
                grouped: false,
                closed_at: None,
                made_at: now,
            },
        )
    }

    /// Every nudge, by due time.
    pub fn nudges(&self) -> Result<Vec<Nudge>> {
        tables::nudges(self.db, None)
    }

    pub fn nudge(&self, kind: NudgeKind, of: &str) -> Result<Option<Nudge>> {
        tables::nudge_of(self.db, &nudge_id(kind, of))
    }

    /// The same nudges by due time, and of those due together the one with the newest
    /// message first. One import gives every decision it raises the same deadline.
    fn newest_first(&self, mut nudges: Vec<Nudge>) -> Result<Vec<Nudge>> {
        let asked: BTreeMap<String, Option<Time>> = self
            .advisor()?
            .situations()?
            .into_iter()
            .map(|s| (s.id, s.raised_by_at))
            .collect();
        nudges.sort_by_key(|n| {
            (
                n.due,
                std::cmp::Reverse(asked.get(&n.of).copied().flatten()),
            )
        });
        Ok(nudges)
    }

    /// Past their date and never delivered.
    pub fn missed(&self) -> Result<Vec<Nudge>> {
        tables::nudges(self.db, Some(NudgeState::Missed))
    }

    /// Waiting for a batch, by due time.
    pub fn later(&self, now: Time) -> Result<Vec<Nudge>> {
        Ok(tables::nudges(self.db, Some(NudgeState::Waiting))?
            .into_iter()
            .filter(|n| n.ready_at <= now)
            .collect())
    }

    // -----------------------------------------------------------------------
    // The tick

    /// The scheduled step: check-ins fire and close, the queue takes in what is new, then
    /// delivery runs. `templates` are the packs' trigger templates; those that raise a
    /// check-in fire here.
    pub fn tick(&self, templates: &[Template], notify: &dyn Notify, now: Time) -> Result<Ticked> {
        let mut ticked = Ticked::default();
        let advisor = self.advisor()?;
        self.move_check_ins(&advisor, templates, now, &mut ticked.check_ins)?;
        self.feed(&advisor, now, &mut ticked)?;
        ticked.delivered = self.deliver(notify, now)?;
        Ok(ticked)
    }

    /// Take in what is new: each open situation and each check-in that fired. A nudge
    /// whose situation or check-in ended before it went out is closed: missed when its
    /// date passed, ended when you acted or it closed by itself.
    fn feed(&self, advisor: &Advisor<'_>, now: Time, ticked: &mut Ticked) -> Result<()> {
        let soon = links::items_due_soon(self, now)?;
        for s in advisor.situations()? {
            let id = nudge_id(NudgeKind::Situation, &s.id);
            let existing = tables::nudge_of(self.db, &id)?;
            if s.state.pending() && s.state != State::Dismissed {
                let eligible = offered(&s);
                let counts = !s
                    .raised_by
                    .as_ref()
                    .is_some_and(|e| soon.contains(e.as_str()));
                match existing {
                    None => {
                        let n = Nudge {
                            id: id.clone(),
                            kind: NudgeKind::Situation,
                            of: s.id.clone(),
                            ready_at: s.raised_at,
                            due: s.deadline,
                            counts,
                            eligible,
                            state: NudgeState::Waiting,
                            delivered_at: None,
                            batch: None,
                            grouped: false,
                            closed_at: None,
                            made_at: now,
                        };
                        if tables::queue(self.db, &n)? {
                            ticked.queued.push(id);
                        }
                    }
                    Some(n) if n.state == NudgeState::Waiting => {
                        if n.eligible != eligible || n.counts != counts {
                            tables::set_eligible(self.db, &id, eligible, counts)?;
                        }
                    }
                    Some(_) => {}
                }
                continue;
            }
            if let Some(n) = existing.filter(|n| n.state == NudgeState::Waiting) {
                let expired = matches!(s.state, State::Expired) || now >= n.due;
                self.close_waiting(&n, expired, now, ticked)?;
            }
        }
        for c in self.check_ins()? {
            let id = nudge_id(NudgeKind::CheckIn, &c.id);
            let existing = tables::nudge_of(self.db, &id)?;
            if c.state == CheckInState::Open {
                if existing.is_none()
                    && self.queue(NudgeKind::CheckIn, &c.id, c.fires_at, c.due, false, now)?
                {
                    ticked.queued.push(id);
                }
                continue;
            }
            if let Some(n) = existing.filter(|n| n.state == NudgeState::Waiting) {
                let expired = matches!(c.state, CheckInState::Lapsed) || now >= n.due;
                self.close_waiting(&n, expired, now, ticked)?;
            }
        }
        Ok(())
    }

    fn close_waiting(
        &self,
        n: &Nudge,
        expired: bool,
        now: Time,
        ticked: &mut Ticked,
    ) -> Result<()> {
        if expired {
            let state = self.missed_state(n);
            if state == NudgeState::Waiting {
                return Ok(());
            }
            tables::close(self.db, &n.id, state, now)?;
            if state == NudgeState::Missed {
                ticked.delivered.missed.push(n.id.clone());
            }
        } else {
            tables::close(self.db, &n.id, NudgeState::Ended, now)?;
            ticked.ended.push(n.id.clone());
        }
        Ok(())
    }

    /// What a nudge whose date passed becomes: listed as missed. As first worded, a
    /// situation lapsed with nothing to list it, and a check-in kept waiting.
    fn missed_state(&self, n: &Nudge) -> NudgeState {
        match n.kind {
            NudgeKind::CheckIn if self.late_check_in => NudgeState::Waiting,
            _ if self.over_limit_expires => NudgeState::Lapsed,
            _ => NudgeState::Missed,
        }
    }

    // -----------------------------------------------------------------------
    // Delivery

    /// List what passed its date, then run a batch if a batch time has come since the
    /// last. A server that was down runs one batch for every time it missed.
    pub fn deliver(&self, notify: &dyn Notify, now: Time) -> Result<Delivered> {
        let mut out = Delivered::default();
        for n in tables::nudges(self.db, Some(NudgeState::Waiting))? {
            if n.due > now {
                continue;
            }
            let state = self.missed_state(&n);
            if state != NudgeState::Waiting {
                tables::close(self.db, &n.id, state, now)?;
                if state == NudgeState::Missed {
                    out.missed.push(n.id);
                }
            }
        }
        let Some(slot) = clock::last_slot(&self.config.zone, &self.config.batch_times, now) else {
            return Ok(out);
        };
        if tables::last_batch(self.db)?.is_some_and(|last| last >= slot) {
            return Ok(out);
        }
        out.batch = Some(self.batch(slot, notify, now)?);
        Ok(out)
    }

    fn batch(&self, slot: Time, notify: &dyn Notify, now: Time) -> Result<Batch> {
        let zone = &self.config.zone;
        let today = clock::date(zone, now);
        let tomorrow = today.tomorrow().unwrap_or(today);
        let since = clock::start_of(zone, today);
        let mut counted = tables::nudges(self.db, Some(NudgeState::Delivered))?
            .iter()
            .filter(|n| n.counts && !n.grouped && n.delivered_at.is_some_and(|t| t >= since))
            .count() as u32;
        let mut batch = Batch {
            slot,
            delivered: Vec::new(),
            grouped: Vec::new(),
            later: Vec::new(),
            notified: false,
        };
        let mut due_soon = 0;
        for n in self.newest_first(tables::nudges(self.db, Some(NudgeState::Waiting))?)? {
            if n.ready_at > now || !n.eligible {
                continue;
            }
            // Nothing goes out at or after its date. As first worded, a check-in did.
            let late_allowed = n.kind == NudgeKind::CheckIn && self.late_check_in;
            if n.due <= now && !late_allowed {
                continue;
            }
            let urgent = n.kind == NudgeKind::Situation
                && clock::date(zone, Time(n.due.0 - 1)) <= tomorrow
                && !self.over_limit_expires;
            let (go, grouped) = match n.kind {
                NudgeKind::CheckIn => (true, false),
                NudgeKind::Situation if urgent => (true, true),
                NudgeKind::Situation if !n.counts => (true, false),
                NudgeKind::Situation if counted < self.config.daily_limit => {
                    counted += 1;
                    (true, false)
                }
                NudgeKind::Situation => (false, false),
            };
            if !go {
                batch.later.push(n.id);
                continue;
            }
            tables::delivered(self.db, &n.id, now, slot, grouped)?;
            if n.due.0 - now.0 <= self.config.due_within.0 {
                due_soon += 1;
            }
            if grouped {
                batch.grouped.push(n.id);
            } else {
                batch.delivered.push(n.id);
            }
        }
        if self.config.notifications && due_soon > 0 {
            let note = Note {
                title: "Rehearsal".into(),
                body: format!(
                    "{due_soon} due within {} hours",
                    self.config.due_within.0 / 3_600
                ),
            };
            batch.notified = notify.send(&note).is_ok();
        }
        tables::batch(
            self.db,
            &tables::BatchRow {
                slot,
                ran_at: now,
                delivered: batch.delivered.len(),
                grouped: batch.grouped.len(),
                later: batch.later.len(),
                notified: batch.notified,
            },
        )?;
        Ok(batch)
    }

    // -----------------------------------------------------------------------
    // Reading

    /// What reaches you today, what waits, what was missed, and what is coming.
    pub fn board(&self, now: Time) -> Result<Board> {
        let zone = &self.config.zone;
        let since = clock::start_of(zone, clock::date(zone, now));
        let mut today = Vec::new();
        let mut grouped = Vec::new();
        let mut later = Vec::new();
        let mut missed = Vec::new();
        for n in self.newest_first(self.nudges()?)? {
            match n.state {
                NudgeState::Delivered if n.delivered_at.is_some_and(|t| t >= since) => {
                    if n.grouped {
                        grouped.push(n);
                    } else {
                        today.push(n);
                    }
                }
                NudgeState::Waiting if n.ready_at <= now => later.push(n),
                NudgeState::Missed => missed.push(n),
                _ => {}
            }
        }
        Ok(Board {
            today,
            grouped,
            later,
            missed,
            next_batch: clock::next_slot(zone, &self.config.batch_times, now),
            daily_limit: self.config.daily_limit,
            check_ins: self
                .check_ins()?
                .into_iter()
                .filter(|c| c.state == CheckInState::Open && c.fires_at <= now)
                .collect(),
            review_at: self.config.review.map(|r| clock::next_weekly(zone, r, now)),
        })
    }
}

/// A situation that may reach you: open, not dismissed, and not held back. One whose
/// choices are still being played goes out as "not simulated yet"; one held back is
/// listed apart (§09 Today), not delivered.
pub fn offered(s: &Situation) -> bool {
    matches!(s.state, State::Raised | State::Shown)
        && !matches!(s.verdict, Some(Verdict::HeldBack { .. }))
}

/// A nudge's id: what it delivers.
pub fn nudge_id(kind: NudgeKind, of: &str) -> String {
    format!("{}:{of}", kind.name())
}

/// Whether the data folder holds delivery's tables. One that never delivered anything
/// has none, and reading it makes none.
pub fn present(db: &Db) -> Result<bool> {
    tables::present(db)
}
