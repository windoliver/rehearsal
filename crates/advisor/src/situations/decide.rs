//! Deciding: the choice taken, a situation ended without one, the decision record and
//! the plan record (Builds 12 to 15; design §04 "Twelve working records", §08
//! "Situation and its choices").
//!
//! - Taking a choice, in the app or read from a message you sent, commits its forecasts
//!   and writes the decision record: the situation, the choice, what was shown, and when.
//!   The other choices' forecasts go void: they were never committed.
//! - At the deadline "do nothing" is the choice taken, the same way.
//! - Dismissing ends the nudge's window early ("no"), and counts in the trigger's state.
//!   The situation stays open until its deadline: you may still act on it.
//! - Closed by itself, or dropped after 14 days held back: every choice's forecasts go
//!   void.
//! - A plan record is an if-then kept with a choice you took: the choice, the cue (a
//!   clock predicate), the question to ask, and an expiry.
//! - For ten minutes a choice you took in the app can be undone, as if it had not been
//!   taken (#268). After that it stands.
//! - A stop line is one optional line you may keep with the choice you take: what would
//!   make you stop or change course, and the day to ask (#255). It is a plan record kept
//!   with the decision, so the plan check-in asks it that day and undoing the choice
//!   removes it.
//! - The nudge settles as the decision closes (#272): the ledger's own settle of its
//!   predicate, run at once over the situation's events, so the Ledger shows it closed
//!   when you take or dismiss, not at the next scheduled settle. A choice undone that
//!   settled it leaves it open again.

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::{
    Appended, Cursor, Cut, LogId, Row, Rows, Store, StoreError, predicate_observers,
};
use kernel::engine::Frame;
use kernel::ledger::{
    Correction, Forecast, Origin, Resolution, Resolved, SettledBy, SetupKey, digest,
};
use kernel::nouns::{
    BeliefId, ChoiceTemplateId, EntityId, Event, EventId, ForecastId, Span, Time, Value,
};
use kernel::questions::{Distribution, VoidReason};
use scoring::ledger::Ledger;
use serde::{Deserialize, Serialize};
use store::Db;

use super::choices::{self, Drafted, Role};
use super::gate::{self, Gap, Record};
use super::{
    APP_READING, APP_SOURCE, Advisor, BY_MESSAGE, By, ENDED, Error, Fc, How, OTHER, Result,
    Situation, State, TOOK, Taken, UNDO_FOR, nudge, tables,
};
use crate::runs::{LeadShown, Runner, Shown};

/// The note a choice taken leaves when some of its forecasts could not be committed.
const NOT_COMMITTED: &str = "not committed: ";

/// The id of a plan record that holds a stop line starts with this.
const STOP: &str = "stop-";

/// What would make you stop or change course, and when to ask (#255).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// In your words, on one line.
    pub line: String,
    /// When to ask: the start of the day you named.
    pub on: Time,
}

/// Until when a choice you took in the app can be undone: [`UNDO_FOR`] after you took
/// it. None for a situation with no such choice.
pub fn undo_until(s: &Situation) -> Option<Time> {
    s.taken
        .as_ref()
        .filter(|t| t.by == By::You && s.state == State::Acted)?;
    Some(s.closed_at?.plus(UNDO_FOR))
}

/// The cue of a plan record: a clock predicate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cue {
    /// At this time.
    At(Time),
    /// This long after the choice was taken.
    After(Span),
}

impl Cue {
    /// When it holds, for a choice taken at `taken`.
    pub fn when(&self, taken: Time) -> Time {
        match self {
            Cue::At(t) => *t,
            Cue::After(span) => taken.plus(*span),
        }
    }
}

/// An if-then kept with a choice you took.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanRecord {
    pub id: String,
    pub situation: String,
    pub choice: String,
    pub cue: Cue,
    /// When the cue holds.
    pub when: Time,
    /// The question to ask when it does.
    pub ask: String,
    pub expires: Time,
    pub made_at: Time,
}

impl PlanRecord {
    /// Whether it holds the stop line kept with the choice (#255), not an if-then from a
    /// rehearsal.
    pub fn is_stop(&self) -> bool {
        self.id.starts_with(STOP)
    }
}

/// A decision record: the situation, the choice, what was shown, and when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub situation: String,
    /// None: something not listed.
    pub choice: Option<String>,
    pub by: String,
    /// The event that showed it.
    pub record: Option<String>,
    pub shown: serde_json::Value,
    /// The forecasts committed for it.
    pub forecasts: Vec<ForecastId>,
    /// The beliefs the choices passed over cited.
    pub passed_over: Vec<BeliefId>,
    pub at: Time,
    /// The stop line kept with it, if you wrote one.
    pub stop: Option<Stop>,
}

/// One choice as a screen shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChoiceCard {
    pub choice: ChoiceTemplateId,
    pub about: String,
    pub role: Role,
    pub why: String,
    /// Its share of runs on the lead outcome, with the 80% interval. None while it is
    /// being simulated, or when predictions about a person in it may not be shown.
    pub lead: Option<LeadShown>,
    /// The share of runs on each outcome of each question it opens that a run reads.
    pub questions: BTreeMap<String, BTreeMap<String, f64>>,
    /// Questions it opens with no forecast, and why.
    pub no_forecast: BTreeMap<String, String>,
    /// Outcomes the situation weighs that none of its forecasts covers: not forecast.
    pub not_forecast: Vec<String>,
    pub cites: Vec<BeliefId>,
    pub forecasts: Fc,
}

/// A situation as a screen shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Card {
    pub situation: Situation,
    pub choices: Vec<ChoiceCard>,
    /// The one line that says what change would flip the lead.
    pub sensitivity: Option<String>,
    pub gaps: Vec<Gap>,
    pub record: Option<Record>,
    /// Why its shares are not shown, when they are not: its simulation cannot choose
    /// between your options, or predictions about a person in it may not be shown.
    pub withheld: Option<String>,
    /// Of the second, the person apart, for a screen to name.
    #[serde(skip)]
    pub closed: Option<(EntityId, String)>,
    /// Beliefs a choice you passed over cited, with nothing settled against them since.
    pub untested_beliefs: Vec<BeliefId>,
    /// The message the app asks about: which choice did it carry out?
    pub ask_which: Option<EventId>,
}

impl Advisor<'_> {
    /// Take a choice of a situation: one of its choices by template, or `other` for
    /// something not listed. Stored as your action; the choice's forecasts are committed
    /// and the decision record is written.
    pub fn take(&self, id: &str, choice: &str, now: Time) -> Result<Situation> {
        self.take_with(id, choice, None, now)
    }

    /// Take a choice, and keep a stop line with it if you wrote one (#255). A stop line
    /// refused leaves the choice untaken.
    pub fn take_with(
        &self,
        id: &str,
        choice: &str,
        stop: Option<&Stop>,
        now: Time,
    ) -> Result<Situation> {
        let stop = stop.map(|s| checked(s, now)).transpose()?;
        let mut s = self.situation(id)?;
        if !s.state.pending() {
            return Err(Error::Refused(format!(
                "{id} is {}: there is nothing left to take",
                s.state.name()
            )));
        }
        if now > s.deadline {
            return Err(Error::Refused(format!(
                "{id} is past its deadline: \"do nothing\" is the choice taken"
            )));
        }
        let index = if choice == OTHER {
            None
        } else {
            Some(s.index_of(choice).ok_or_else(|| {
                Error::Invalid(format!(
                    "{id} has no choice {choice}: its choices are {}, or {OTHER}",
                    s.choices
                        .iter()
                        .map(|c| c.choice.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })?)
        };
        self.take_now(&mut s, index, By::You, None, now)?;
        if let Some(stop) = stop {
            self.keep_stop(&s, choice, &stop, now)?;
        }
        Ok(s)
    }

    /// The stop line as a plan record kept with the choice: asked on its day, and not
    /// while the choice can still be undone, with as long to answer as any question.
    fn keep_stop(&self, s: &Situation, choice: &str, stop: &Stop, now: Time) -> Result<()> {
        let cue = Cue::At(stop.on);
        let expires = stop
            .on
            .max(now.plus(UNDO_FOR))
            .plus(crate::delivery::UNANSWERED_AFTER);
        tables::plan(
            self.db,
            &tables::PlanRow {
                id: &format!(
                    "{STOP}{}",
                    &digest(&(&s.id, &stop.line, stop.on, now))[..16]
                ),
                situation: &s.id,
                choice,
                cue: serde_json::to_string(&cue).expect("a cue serializes"),
                ask: &stop.line,
                expires,
                made_at: now,
            },
        )
    }

    /// Dismiss a situation: closed without a choice. Stored as your action, it ends the
    /// nudge's window and counts in its trigger's state. Until its deadline you may
    /// still act on it.
    pub fn dismiss(&self, id: &str, now: Time) -> Result<Situation> {
        let mut s = self.situation(id)?;
        if !matches!(s.state, State::Raised | State::Shown) {
            return Err(Error::Refused(format!(
                "{id} is {}: it cannot be dismissed",
                s.state.name()
            )));
        }
        self.end(&mut s, How::Dismissed, None, now)?;
        Ok(s)
    }

    /// Undo a choice you took in the app, within [`UNDO_FOR`] of taking it, as if it had
    /// not been taken. Its forecasts go void as not taken: the Ledger leaves them out and
    /// nothing settles them again. The record of taking it gets a tombstone from you, so
    /// no reader of the log counts it. The decision record and the plans kept with it go,
    /// and the situation stands as it did before. After the window the choice stands.
    pub fn undo(&self, id: &str, now: Time) -> Result<Situation> {
        let mut s = self.situation(id)?;
        let Some(until) = undo_until(&s) else {
            return Err(Error::Refused(format!(
                "{id} has no choice you took in the app to undo"
            )));
        };
        if now > until {
            return Err(Error::Refused(
                "the ten minutes to undo this choice have passed, so it stands".into(),
            ));
        }
        let ledger = Ledger::read(self.db, now)?;
        let found = Resolved::Void(VoidReason::NotTaken);
        let mut rows = Vec::new();
        for forecast in &s.committed {
            let current = ledger.current(forecast);
            if current.is_some_and(|r| r.found == found) {
                continue;
            }
            rows.push(match current {
                None => {
                    let mut r = Resolution {
                        id: String::new(),
                        forecast: forecast.clone(),
                        found: found.clone(),
                        by: SettledBy::You,
                        cites: Vec::new(),
                        as_of: now,
                        recorded_at: now,
                    };
                    r.id = digest(&r);
                    Row::Resolution(r)
                }
                // Settled inside the ten minutes: the row that stood is replaced.
                Some(stood) => {
                    let mut c = Correction {
                        id: String::new(),
                        forecast: forecast.clone(),
                        replaces: stood.id.clone(),
                        found: found.clone(),
                        by: SettledBy::You,
                        cites: Vec::new(),
                        as_of: now,
                        recorded_at: now,
                    };
                    c.id = digest(&c);
                    Row::Correction(c)
                }
            });
        }
        if !rows.is_empty() {
            self.db.append(LogId::Ledger, now, &rows, None)?;
        }
        if let Some(record) = s.taken.as_ref().and_then(|t| t.record.clone()) {
            self.situation_version(
                &mut s,
                TOOK,
                BTreeMap::new(),
                APP_SOURCE,
                Some(&record),
                now,
                now,
            )?;
            self.reopen_nudge(&mut s, &record, now)?;
        }
        tables::undecide(self.db, &s.id)?;
        s.taken = None;
        s.committed.clear();
        for fc in s.forecasts.values_mut() {
            *fc = Fc::Open;
        }
        if s.note
            .as_deref()
            .is_some_and(|n| n.starts_with(NOT_COMMITTED))
        {
            s.note = None;
        }
        s.closed_at = None;
        s.state = if s.dismissed_at.is_some() {
            State::Dismissed
        } else if s.verdict.is_some() {
            State::Shown
        } else {
            State::Raised
        };
        self.save(&s)?;
        Ok(s)
    }

    /// The choice taken: by you, by a message you sent, or "do nothing" at the deadline.
    pub(super) fn take_now(
        &self,
        s: &mut Situation,
        index: Option<usize>,
        by: By,
        message: Option<&Event>,
        now: Time,
    ) -> Result<()> {
        let choice = index.map(|i| s.choices[i].choice.clone());
        let mut fields = BTreeMap::new();
        fields.insert(
            "choice".to_owned(),
            Value::Text(choice.as_ref().map_or(OTHER, |c| c.as_str()).to_owned()),
        );
        fields.insert("by".to_owned(), Value::Text(by.name().to_owned()));
        let (kind, source, at) = match by {
            By::You => (TOOK, APP_SOURCE, now),
            By::Message => {
                let m = message.expect("a choice read from a message has the message");
                fields.insert("message".to_owned(), Value::Text(m.id.as_str().to_owned()));
                (TOOK, BY_MESSAGE, m.at)
            }
            By::Deadline => {
                fields.insert(
                    "how".to_owned(),
                    Value::Text(How::DatePassed.name().to_owned()),
                );
                (ENDED, APP_READING, now)
            }
        };
        let event = self.situation_event(s, kind, fields, source, at, now)?;
        // The record that showed the choice: the message you sent, or the event above.
        let record = message.map_or_else(|| event.id.clone(), |m| m.id.clone());

        let mut committed = Vec::new();
        let mut problems = Vec::new();
        if let Some(i) = index
            && !s.choices[i].opens.is_empty()
        {
            (committed, problems) = self.commit_choice(s, i, &event.id, event.at, now);
        }
        for (key, fc) in s.forecasts.iter_mut() {
            *fc = if choice.as_ref().is_some_and(|c| c.as_str() == key) {
                Fc::Committed
            } else {
                Fc::Void
            };
        }
        let passed_over: BTreeSet<BeliefId> = s
            .choices
            .iter()
            .enumerate()
            .filter(|(j, _)| Some(*j) != index)
            .flat_map(|(_, c)| c.cites.iter().cloned())
            .collect();
        let shown = self.shown_record(s, now);
        tables::decide(
            self.db,
            &tables::DecisionRow {
                situation: &s.id,
                choice: choice.as_ref().map(|c| c.as_str()),
                by: by.name(),
                record: Some(record.as_str()),
                shown: shown.to_string(),
                forecasts: serde_json::to_string(&committed).expect("ids serialize"),
                passed_over: serde_json::to_string(&passed_over).expect("ids serialize"),
                at: now,
            },
        )?;
        s.taken = Some(Taken {
            choice,
            by,
            at: event.at,
            record: Some(record),
        });
        s.committed = committed;
        if !problems.is_empty() {
            s.note = Some(format!("{NOT_COMMITTED}{}", problems.join("; ")));
        }
        s.state = if by == By::Deadline {
            State::Expired
        } else {
            State::Acted
        };
        s.closed_at = Some(now);
        self.scored_on_close(s, by != By::Deadline, now)?;
        self.save(s)?;
        self.settle_nudge(s, now)
    }

    /// A situation ended without a choice of yours.
    pub(super) fn end(
        &self,
        s: &mut Situation,
        how: How,
        note: Option<String>,
        now: Time,
    ) -> Result<()> {
        let mut fields = BTreeMap::new();
        fields.insert("how".to_owned(), Value::Text(how.name().to_owned()));
        let source = if how == How::Dismissed {
            APP_SOURCE
        } else {
            APP_READING
        };
        self.situation_event(s, ENDED, fields, source, now, now)?;
        match how {
            How::Dismissed => {
                s.state = State::Dismissed;
                s.dismissed_at = Some(now);
            }
            How::ClosedByItself | How::Dropped | How::DatePassed => {
                s.state = match how {
                    How::ClosedByItself => State::ClosedByItself,
                    How::Dropped => State::Dropped,
                    _ => State::Expired,
                };
                s.closed_at = Some(now);
                let keep_open = how == How::ClosedByItself && self.nothing_at_deadline;
                if !keep_open {
                    for fc in s.forecasts.values_mut() {
                        *fc = Fc::Void;
                    }
                }
            }
        }
        if note.is_some() {
            s.note = note;
        }
        self.scored_on_close(s, false, now)?;
        self.save(s)?;
        self.settle_nudge(s, now)
    }

    /// Settle the nudge now, unless a row already does (#272): the kernel's settle of its
    /// predicate over the situation's events, scored against the three baselines, as the
    /// scheduled settle writes it. Only the first close answers it, so a later close adds
    /// nothing. An event dated after `now`, as one taken in the second the situation was
    /// raised is, waits for the scheduled settle.
    fn settle_nudge(&self, s: &Situation, now: Time) -> Result<()> {
        let Some(id) = &s.nudge else {
            return Ok(());
        };
        let ledger = Ledger::read(self.db, now)?;
        if ledger.current(id).is_some() {
            return Ok(());
        }
        let Some(f) = ledger.forecasts().iter().find(|f| f.id == *id) else {
            return Ok(());
        };
        let part = self.part_of(s, vec![Row::Forecast(f.clone())])?;
        let baselines = |f: &Forecast| scoring::baselines::three(&ledger, f);
        kernel::api::settle(&part, now, &*predicate_observers(), &baselines)?;
        Ok(())
    }

    /// The nudge as it stood before a choice you undo: when taking it settled the nudge,
    /// that row is taken back and the same forecast is committed again from now, open. A
    /// nudge an earlier close settled, such as a dismissal, stays as it is.
    fn reopen_nudge(&self, s: &mut Situation, took: &EventId, now: Time) -> Result<()> {
        let Some(id) = s.nudge.clone() else {
            return Ok(());
        };
        let ledger = Ledger::read(self.db, now)?;
        let Some(stood) = ledger.current(&id).filter(|r| r.cites.contains(took)) else {
            return Ok(());
        };
        let Some(was) = ledger.forecasts().iter().find(|f| f.id == id) else {
            return Ok(());
        };
        let Distribution::Outcomes(p) = &was.distribution else {
            return Ok(());
        };
        let Some(&yes) = p.get("yes") else {
            return Ok(());
        };
        let again = nudge::forecast(was.question.clone(), yes, now);
        // The tombstone is among the situation's events, so nothing answers it yet.
        kernel::api::commit(
            &self.part_of(s, Vec::new())?,
            &again,
            &*predicate_observers(),
        )?;
        let mut back = Correction {
            id: String::new(),
            forecast: id,
            replaces: stood.id.clone(),
            found: Resolved::Void(VoidReason::NotTaken),
            by: SettledBy::You,
            cites: Vec::new(),
            as_of: now,
            recorded_at: now,
        };
        back.id = digest(&back);
        self.db
            .append(LogId::Ledger, now, &[Row::Correction(back)], None)?;
        s.nudge = Some(again.id);
        Ok(())
    }

    /// A situation's part of the store, as the kernel reads it for the nudge: every
    /// version of the events about the situation, which the advisor writes numbered, and
    /// `ledger`'s rows.
    fn part_of(&self, s: &Situation, ledger: Vec<Row>) -> Result<Part<'_>> {
        let ids: Vec<EventId> = (1..=s.events)
            .map(|n| EventId::new(format!("{}-{n:04}", s.id)))
            .collect();
        let events = self.db.observed_by_id(&ids)?;
        Ok(Part {
            db: self.db,
            observed: Rows {
                rows: events.into_iter().map(Row::Event).collect(),
                watermarks: BTreeMap::new(),
            },
            ledger: Rows {
                rows: ledger,
                watermarks: BTreeMap::new(),
            },
        })
    }

    /// As first worded: each close scores the nudge on its own, whether it was scored
    /// before or not. The app leaves the nudge to the ledger's settle, which reads the
    /// first close only.
    fn scored_on_close(&self, s: &Situation, acted: bool, now: Time) -> Result<()> {
        if !self.scored_on_every_close {
            return Ok(());
        }
        let Some(id) = &s.nudge else {
            return Ok(());
        };
        let ledger = Ledger::read(self.db, now)?;
        let Some(f) = ledger.forecasts().iter().find(|f| f.id == *id).cloned() else {
            return Ok(());
        };
        let value = Value::Text(if acted { "yes" } else { "no" }.to_owned());
        let mut r = kernel::ledger::Resolution {
            id: String::new(),
            forecast: f.id.clone(),
            found: Resolved::Value(value.clone()),
            by: kernel::ledger::SettledBy::Rule,
            cites: Vec::new(),
            as_of: now,
            recorded_at: now,
        };
        r.id = digest(&(&r, s.events));
        let mut rows = vec![kernel::api::Row::Resolution(r.clone())];
        if let Some((rule, loss)) = kernel::ledger::score(&f.distribution, &value) {
            let mut sc = kernel::ledger::Score {
                id: String::new(),
                forecast: f.id.clone(),
                of: r.id.clone(),
                rule,
                value: loss,
                baselines: BTreeMap::new(),
                setup: f.frame.setup.digest(),
                recorded_at: now,
            };
            sc.id = digest(&sc);
            rows.push(kernel::api::Row::Score(sc));
        }
        self.db.append(LogId::Ledger, now, &rows, None)?;
        Ok(())
    }

    /// Commit the forecasts of choice `i`: each question it opens that passed its
    /// template's schema and that a run read, opened when the choice was taken, at the
    /// shares of runs shown. Returns the ids committed and what could not be.
    fn commit_choice(
        &self,
        s: &Situation,
        i: usize,
        stimulus: &EventId,
        opened: Time,
        now: Time,
    ) -> (Vec<ForecastId>, Vec<String>) {
        let mut ids = Vec::new();
        let mut problems = Vec::new();
        if let Some(why) = s.choices[i]
            .candidate
            .as_ref()
            .and_then(|c| c.held_back.as_ref())
        {
            problems.push(format!("held back, so never played: {why}"));
            return (ids, problems);
        }
        let Some(job) = &s.job else {
            problems.push("its choices were not simulated".to_owned());
            return (ids, problems);
        };
        let runner = match Runner::new(self.db, self.world) {
            Ok(r) => r,
            Err(e) => {
                problems.push(e.to_string());
                return (ids, problems);
            }
        };
        match super::played(&runner, job) {
            Ok(true) => {}
            Ok(false) => {
                problems.push("its runs had not finished".to_owned());
                return (ids, problems);
            }
            Err(e) => {
                problems.push(e.to_string());
                return (ids, problems);
            }
        }
        let shown = runner.plan(job).and_then(|plan| {
            let shown = runner.shown(job, now)?;
            Ok((plan, shown))
        });
        let (plan, shown) = match shown {
            Ok(x) => x,
            Err(e) => {
                problems.push(e.to_string());
                return (ids, problems);
            }
        };
        if shown.state != "done" {
            problems.push("its runs had not finished".to_owned());
            return (ids, problems);
        }
        let c: &Drafted = &s.choices[i];
        let Some(cs) = shown.choices.iter().find(|x| x.choice == c.choice) else {
            problems.push(format!("{} was not played", c.choice));
            return (ids, problems);
        };
        for template in c.forecast() {
            let Some(qs) = cs.questions.iter().find(|q| q.template == *template) else {
                problems.push(format!("{template}: no run reads it"));
                continue;
            };
            let names = super::outcomes(self.world, template);
            let total: f64 = names.iter().filter_map(|n| qs.shares.get(n)).sum();
            if names.is_empty() || total.is_nan() || total <= 0.0 {
                problems.push(format!("{template}: no run answered it"));
                continue;
            }
            let mut p: BTreeMap<String, f64> = names
                .iter()
                .map(|n| (n.clone(), qs.shares.get(n).copied().unwrap_or(0.0) / total))
                .collect();
            // Exactly 1 in all: the last outcome takes the rounding.
            let rest: f64 = p.values().take(p.len() - 1).sum();
            if let Some(last) = p.values_mut().last() {
                *last = (1.0 - rest).clamp(0.0, 1.0);
            }
            let mut q = match choices::fill(self.world, template, c.subject(&s.subject), opened) {
                Ok(q) => q,
                Err(why) => {
                    problems.push(format!("{template}: {why}"));
                    continue;
                }
            };
            q.stimulus = Some(stimulus.clone());
            let setup = if let Some(ranked) = plan.setups().find(|k| k.template == *template) {
                ranked.clone()
            } else {
                match SetupKey::for_template(&self.world.schema, template, &[], None, None) {
                    Ok(mut k) => {
                        if k.behaviours
                            .iter()
                            .any(|b| b.form == forms::voice::VOICE.form)
                        {
                            k.model = plan.frame.setup.model.clone();
                            k.prompts = plan.frame.setup.prompts.clone();
                        }
                        k
                    }
                    Err(why) => {
                        problems.push(format!("{template}: {why}"));
                        continue;
                    }
                }
            };
            let frame = Frame {
                as_of: plan.frame.as_of,
                recorded_at: plan.frame.recorded_at,
                horizon: q.due,
                seed: plan.frame.seed,
                setup,
            };
            let f = Forecast::new(q, frame, Distribution::Outcomes(p), Origin::Simulation, now);
            match kernel::api::commit(self.db, &f, &*predicate_observers()) {
                Ok(()) => ids.push(f.id),
                Err(e) => problems.push(format!("{template}: {e}")),
            }
        }
        (ids, problems)
    }

    /// What was shown when the choice was taken: the verdict, each choice's lead share
    /// and interval (unless withheld), and the sensitivity line.
    fn shown_record(&self, s: &Situation, now: Time) -> serde_json::Value {
        let card = self.card_of(s, now).ok();
        serde_json::json!({
            "verdict": s.verdict,
            "choices": card.as_ref().map(|c| c.choices.iter().map(|x| serde_json::json!({
                "choice": x.choice,
                "lead": x.lead,
            })).collect::<Vec<_>>()),
            "sensitivity": card.as_ref().and_then(|c| c.sensitivity.clone()),
            "withheld": card.as_ref().and_then(|c| c.withheld.clone()),
        })
    }

    // -----------------------------------------------------------------------
    // Plan records

    /// Keep an if-then with a choice you took.
    pub fn plan(
        &self,
        id: &str,
        cue: Cue,
        ask: &str,
        expires: Time,
        now: Time,
    ) -> Result<PlanRecord> {
        let s = self.situation(id)?;
        let Some(Taken {
            choice: Some(choice),
            at: taken,
            ..
        }) = s.taken.as_ref().filter(|_| s.state == State::Acted)
        else {
            return Err(Error::Refused(format!(
                "{id} has no choice you took: a plan is kept with one"
            )));
        };
        let ask = ask.trim();
        if ask.is_empty() {
            return Err(Error::Invalid(
                "a plan asks a question when its cue holds".into(),
            ));
        }
        let when = cue.when(*taken);
        if expires <= now || expires <= when {
            return Err(Error::Invalid(
                "a plan expires after now and after its cue holds".into(),
            ));
        }
        let plan = PlanRecord {
            id: format!("plan-{}", &digest(&(id, &cue, ask, expires, now))[..16]),
            situation: s.id.clone(),
            choice: choice.as_str().to_owned(),
            cue,
            when,
            ask: ask.to_owned(),
            expires,
            made_at: now,
        };
        tables::plan(
            self.db,
            &tables::PlanRow {
                id: &plan.id,
                situation: &plan.situation,
                choice: &plan.choice,
                cue: serde_json::to_string(&plan.cue).expect("a cue serializes"),
                ask: &plan.ask,
                expires: plan.expires,
                made_at: plan.made_at,
            },
        )?;
        Ok(plan)
    }

    /// Every plan record, oldest first. A stop line is not asked while its choice can
    /// still be undone.
    pub fn plans(&self) -> Result<Vec<PlanRecord>> {
        let mut out = Vec::new();
        for (id, situation, choice, cue, ask, expires, made_at) in tables::plans(self.db)? {
            let cue: Cue = serde_json::from_str(&cue)
                .map_err(|e| Error::Store(format!("a plan's cue does not read back: {e}")))?;
            let taken = self.situation(&situation)?.taken.map_or(made_at, |t| t.at);
            let when = if id.starts_with(STOP) {
                cue.when(taken).max(taken.plus(UNDO_FOR))
            } else {
                cue.when(taken)
            };
            out.push(PlanRecord {
                when,
                id,
                situation,
                choice,
                cue,
                ask,
                expires,
                made_at,
            });
        }
        Ok(out)
    }

    /// Every decision record, oldest first.
    pub fn decisions(&self) -> Result<Vec<Decision>> {
        decisions(self.db)
    }

    // -----------------------------------------------------------------------
    // Cards

    /// A situation as a screen shows it.
    pub fn card(&self, id: &str, now: Time) -> Result<Card> {
        let s = self.situation(id)?;
        self.card_of(&s, now)
    }

    /// The pending situations as a screen shows them: ranked-down triggers after the
    /// others, then oldest first.
    pub fn cards(&self, now: Time) -> Result<Vec<Card>> {
        let states = self.triggers(now)?;
        let down = |t: &str| {
            states
                .iter()
                .any(|s| s.trigger == t && s.mode == crate::triggers::Mode::RankedDown)
        };
        let mut pending = self.pending()?;
        pending.sort_by_key(|s| (down(&s.trigger), s.raised_at, s.id.clone()));
        pending.iter().map(|s| self.card_of(s, now)).collect()
    }

    pub(super) fn card_of(&self, s: &Situation, now: Time) -> Result<Card> {
        let untested = untested_beliefs(self.db, now)?;
        let mut card = Card {
            situation: s.clone(),
            choices: s
                .choices
                .iter()
                .map(|c| ChoiceCard {
                    choice: c.choice.clone(),
                    about: c.about.clone(),
                    role: c.role,
                    why: c.why.clone(),
                    lead: None,
                    questions: BTreeMap::new(),
                    no_forecast: c
                        .opens
                        .iter()
                        .filter_map(|o| {
                            o.why_not
                                .as_ref()
                                .map(|w| (o.template.as_str().to_owned(), w.clone()))
                        })
                        .collect(),
                    not_forecast: c.not_forecast.clone(),
                    cites: c.cites.clone(),
                    forecasts: s
                        .forecasts
                        .get(c.choice.as_str())
                        .copied()
                        .unwrap_or(Fc::Open),
                })
                .collect(),
            sensitivity: None,
            gaps: Vec::new(),
            record: None,
            withheld: None,
            closed: None,
            untested_beliefs: s
                .choices
                .iter()
                .flat_map(|c| &c.cites)
                .filter(|b| untested.contains(b))
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            ask_which: s.asked.clone().filter(|_| s.taken.is_none()),
        };
        let Some(job) = &s.job else {
            return Ok(card);
        };
        let runner = Runner::new(self.db, self.world)?;
        if !super::played(&runner, job)? {
            return Ok(card);
        }
        let shown: Shown = runner.shown(job, now)?;
        if shown.state != "done" {
            return Ok(card);
        }
        let plan = runner.plan(job)?;
        let ledger = Ledger::read(self.db, now)?;
        card.record = Some(Record::under(&plan, &ledger));
        card.closed = self.closed(&plan, now)?;
        card.withheld = s
            .cannot_choose()
            .or_else(|| card.closed.clone().map(super::by_identifier));
        if card.withheld.is_none() {
            for c in &mut card.choices {
                let Some(cs) = shown.choices.iter().find(|x| x.choice == c.choice) else {
                    continue;
                };
                c.lead = Some(cs.lead.clone());
                c.questions = cs
                    .questions
                    .iter()
                    .filter(|q| q.spread.is_none())
                    .map(|q| (q.template.as_str().to_owned(), q.shares.clone()))
                    .collect();
            }
            card.sensitivity = Some(gate::sensitivity(&shown));
            card.gaps = gate::gaps(&shown, &settled_choices(self.db, &ledger)?);
        }
        Ok(card)
    }
}

/// A stop line as kept: your words trimmed, on one line, its day not long past.
fn checked(stop: &Stop, now: Time) -> Result<Stop> {
    let line = stop.line.trim();
    if line.is_empty() {
        return Err(Error::Invalid(
            "a stop line says what would make you stop or change course".into(),
        ));
    }
    if line.contains(['\n', '\r']) {
        return Err(Error::Invalid("a stop line is one line".into()));
    }
    if stop.on.plus(crate::delivery::UNANSWERED_AFTER) <= now {
        return Err(Error::Invalid(
            "the day to ask about your stop line has passed: pick today or a later day".into(),
        ));
    }
    Ok(Stop {
        line: line.to_owned(),
        on: stop.on,
    })
}

/// Every decision record, oldest first, each with the stop line kept with it.
pub fn decisions(db: &Db) -> Result<Vec<Decision>> {
    let mut stops = BTreeMap::new();
    for (id, situation, _, cue, line, _, _) in tables::plans(db)? {
        if !id.starts_with(STOP) {
            continue;
        }
        let on = match serde_json::from_str(&cue) {
            Ok(Cue::At(on)) => on,
            _ => return Err(Error::Store(format!("stop line {id} has no day to ask"))),
        };
        stops.insert(situation, Stop { line, on });
    }
    let mut out = Vec::new();
    for (situation, choice, by, record, shown, forecasts, passed_over, at) in tables::decisions(db)?
    {
        let bad =
            |e: serde_json::Error| Error::Store(format!("a decision does not read back: {e}"));
        let stop = stops.remove(&situation);
        out.push(Decision {
            situation,
            choice,
            by,
            record,
            shown: serde_json::from_str(&shown).map_err(bad)?,
            forecasts: serde_json::from_str(&forecasts).map_err(bad)?,
            passed_over: serde_json::from_str(&passed_over).map_err(bad)?,
            at,
            stop,
        });
    }
    Ok(out)
}

/// The choice types with a settled record of their own: a choice of that type was taken
/// and one of its committed forecasts has settled on a value.
pub fn settled_choices(db: &Db, ledger: &Ledger) -> Result<BTreeSet<ChoiceTemplateId>> {
    Ok(decisions(db)?
        .into_iter()
        .filter(|d| {
            d.forecasts.iter().any(|f| {
                ledger
                    .current(f)
                    .is_some_and(|s| matches!(s.found, Resolved::Value(_)))
            })
        })
        .filter_map(|d| d.choice.map(ChoiceTemplateId::new))
        .collect())
}

/// The beliefs a choice you passed over cited, with nothing settled against them since:
/// no later version of the belief takes a step on new evidence.
pub fn untested_beliefs(db: &Db, now: Time) -> Result<Vec<BeliefId>> {
    let beliefs = choices::beliefs(db, now)?;
    let mut out = BTreeSet::new();
    for d in decisions(db)? {
        for b in &d.passed_over {
            let tested = beliefs
                .iter()
                .any(|v| v.id == *b && v.recorded_at > d.at && !v.evidence.is_empty());
            if !tested {
                out.insert(b.clone());
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// One situation's part of the store: reads of the observed log and the ledger give the
/// rows given, appends go to the data folder.
struct Part<'s> {
    db: &'s Db,
    observed: Rows,
    ledger: Rows,
}

impl Store for Part<'_> {
    fn read(&self, log: LogId, cut: &Cut) -> std::result::Result<Rows, StoreError> {
        match log {
            LogId::Observed => Ok(self.observed.clone()),
            LogId::Ledger => Ok(self.ledger.clone()),
            _ => self.db.read(log, cut),
        }
    }

    fn append(
        &self,
        log: LogId,
        at: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> std::result::Result<Appended, StoreError> {
        self.db.append(log, at, rows, cursor)
    }
}
