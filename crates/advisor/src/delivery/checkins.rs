//! Check-ins (Builds 1, 2, 3, 7 and 9; design §02 "Check-ins", §08 "Nudge and check-in").
//!
//! Check-ins are triggers that read the clock:
//!
//! - after a choice you took, when the forecast window closes: what was forecast, beside
//!   what happened;
//! - before a date: one working day ahead of a situation's deadline, the comparison of
//!   its choices, or a rehearsal of it;
//! - the weekly review, at the time set: what was forecast, what happened, what changes,
//!   with the week's one proposal (package 3.2), which you approve or decline;
//! - a plan record (package 4.2): at its cue, its question; at its expiry, it lapses;
//! - a pack's trigger that raises a check-in, one open check-in per trigger and subject;
//! - before a meeting on your calendar, in the batch before it starts: what is open with
//!   each person in it ([`super::meetings`], #136).
//! - a coding-agent session whose last turn asks you to decide or approve, in its closing
//!   message or through its question tool (#236), and has waited past [`SESSION_WAITS`]
//!   (issue 135): one check-in per question, which quotes it and
//!   names the session. You answer in the session; that closes it.
//!
//! When no record can show a result, a check-in asks one question with fixed answers.
//! Your answer is stored as an observed event from "you, in the app"; an answer about a
//! forecast settles it, by you. Left unanswered for 3 days, the forecast goes void with
//! the reason "unanswered", and nothing else changes.

use std::collections::BTreeMap;

use kernel::api::{LogId, Row, Store};
use kernel::ledger::{Forecast, Resolution, Resolved, Score, SettledBy, digest};
use kernel::nouns::{EntityId, Event, EventId, ForecastId, Time, Value};
use kernel::questions::{AnswerShape, Distribution, Reading, VoidReason};
use scoring::ledger::{Ledger, is_live, void_named};
use serde::{Deserialize, Serialize};

use super::meetings::Meeting;
use super::sittings::Calendar;
use super::{Delivery, SESSION_WAITS, UNANSWERED_AFTER, clock, tables};
use crate::situations::{APP_SOURCE, Advisor, Error, Result};
use crate::triggers::{self, Fired, Raises, Template};

/// The observed event an answer is stored as.
pub const ANSWERED: &str = "delivery/answered";

/// A plan's question takes one of these.
pub const PLAN_ANSWERS: [&str; 2] = ["yes", "no"];

/// The weekly review's question, when there is a proposal waiting for you.
pub const REVIEW_ANSWERS: [&str; 2] = ["approve", "decline"];

/// The kinds of check-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckInKind {
    AfterChoice,
    BeforeDate,
    Review,
    Plan,
    Trigger,
    BeforeMeeting,
    /// A coding-agent session waiting on you.
    Session,
}

impl CheckInKind {
    pub fn name(self) -> &'static str {
        match self {
            CheckInKind::AfterChoice => "after_choice",
            CheckInKind::BeforeDate => "before_date",
            CheckInKind::Review => "review",
            CheckInKind::Plan => "plan",
            CheckInKind::Trigger => "trigger",
            CheckInKind::BeforeMeeting => "before_meeting",
            CheckInKind::Session => "session",
        }
    }
}

/// Where a check-in stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckInState {
    Open,
    /// You answered it.
    Answered,
    /// A record settled its forecast before you answered.
    Settled,
    /// Its question went 3 days unanswered: the forecast is void, "unanswered".
    Void,
    /// Shown, its date came, or the loop it watched closed by itself.
    Closed,
    /// A plan's check-in at its expiry.
    Lapsed,
}

impl CheckInState {
    pub fn name(self) -> &'static str {
        match self {
            CheckInState::Open => "open",
            CheckInState::Answered => "answered",
            CheckInState::Settled => "settled",
            CheckInState::Void => "void",
            CheckInState::Closed => "closed",
            CheckInState::Lapsed => "lapsed",
        }
    }
}

/// One question with fixed answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub text: String,
    pub answers: Vec<String>,
    /// The forecast your answer settles, if it is about one.
    pub forecast: Option<ForecastId>,
    /// Unanswered by then, it goes void.
    pub voids_at: Time,
}

/// A forecast beside what happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Compared {
    pub forecast: ForecastId,
    pub question: String,
    pub text: String,
    /// What was forecast.
    pub said: String,
    /// What happened, once a record or you showed it.
    pub happened: Option<String>,
}

/// A choice a trigger's check-in names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChoiceLine {
    pub choice: String,
    pub about: String,
}

/// One line of the weekly review.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReviewLine {
    pub forecast: ForecastId,
    pub question: String,
    pub subject: String,
    pub said: String,
    pub found: Option<String>,
}

/// The week's proposal, as the review carries it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProposalShown {
    pub id: String,
    pub change: serde_json::Value,
    pub reason: String,
    pub state: String,
}

/// The weekly review, in its fixed order: what was forecast, what happened, what changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub from: Time,
    pub to: Time,
    pub forecast: Vec<ReviewLine>,
    pub happened: Vec<ReviewLine>,
    pub changes: Option<ProposalShown>,
}

impl Review {
    /// The review as lines of text, in its fixed order.
    pub fn text(&self) -> String {
        let mut out = String::from("What was forecast\n");
        for l in &self.forecast {
            out.push_str(&format!("  {} {}: {}\n", l.question, l.subject, l.said));
        }
        out.push_str("What happened\n");
        for l in &self.happened {
            let found = l.found.as_deref().unwrap_or("not known");
            out.push_str(&format!(
                "  {} {}: {found} (forecast {})\n",
                l.question, l.subject, l.said
            ));
        }
        out.push_str("What changes\n");
        match &self.changes {
            Some(p) => out.push_str(&format!("  {} ({}): {}\n", p.id, p.state, p.reason)),
            None => out.push_str("  no proposal this week\n"),
        }
        out
    }
}

/// A check-in (§04 "Nudge": a check-in, with what it shows and how it closed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckIn {
    pub id: String,
    /// What makes it once: its kind and what it is about.
    pub key: String,
    pub kind: CheckInKind,
    /// What it says, in a template's or your own words.
    pub text: String,
    pub subject: Option<EntityId>,
    pub situation: Option<String>,
    pub trigger: Option<String>,
    pub raised_by: Option<EventId>,
    pub raised_by_at: Option<Time>,
    pub plan: Option<String>,
    /// When it fired.
    pub fires_at: Time,
    /// Its date: it is not delivered at or after it.
    pub due: Time,
    pub state: CheckInState,
    /// After a choice: each forecast beside what happened.
    pub compared: Vec<Compared>,
    pub question: Option<Asked>,
    pub review: Option<Review>,
    pub choices: Vec<ChoiceLine>,
    /// Before a meeting: the meeting, and what is open with each person in it.
    #[serde(default)]
    pub meeting: Option<Meeting>,
    pub answer: Option<String>,
    pub answered_at: Option<Time>,
    pub answer_event: Option<EventId>,
    pub closed_at: Option<Time>,
    pub note: Option<String>,
    pub made_at: Time,
}

impl CheckIn {
    pub(super) fn new(
        key: String,
        kind: CheckInKind,
        text: String,
        fires_at: Time,
        due: Time,
        now: Time,
    ) -> CheckIn {
        CheckIn {
            id: format!("chk-{}", &digest(&key)[..16]),
            key,
            kind,
            text,
            subject: None,
            situation: None,
            trigger: None,
            raised_by: None,
            raised_by_at: None,
            plan: None,
            fires_at,
            due,
            state: CheckInState::Open,
            compared: Vec::new(),
            question: None,
            review: None,
            choices: Vec::new(),
            meeting: None,
            answer: None,
            answered_at: None,
            answer_event: None,
            closed_at: None,
            note: None,
            made_at: now,
        }
    }

    fn close(&mut self, state: CheckInState, note: &str, now: Time) {
        self.state = state;
        self.closed_at = Some(now);
        self.note = Some(note.to_owned());
    }
}

/// What a tick did to the check-ins.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Moved {
    pub fired: Vec<String>,
    pub settled: Vec<String>,
    pub voided: Vec<String>,
    pub lapsed: Vec<String>,
    pub closed: Vec<String>,
}

impl Delivery<'_> {
    /// Every check-in, by the time it fired.
    pub fn check_ins(&self) -> Result<Vec<CheckIn>> {
        tables::checkins(self.db())
    }

    pub fn check_in(&self, id: &str) -> Result<CheckIn> {
        tables::checkin(self.db(), id)?.ok_or_else(|| Error::NotFound(format!("check-in {id}")))
    }

    /// The questions waiting for your answer: open check-ins that ask one, fired by now.
    pub fn questions(&self, now: Time) -> Result<Vec<CheckIn>> {
        Ok(self
            .check_ins()?
            .into_iter()
            .filter(|c| c.state == CheckInState::Open && c.question.is_some() && c.fires_at <= now)
            .collect())
    }

    /// Fire the check-ins whose time has come, and close those that are done.
    pub(super) fn move_check_ins(
        &self,
        advisor: &Advisor<'_>,
        templates: &[Template],
        now: Time,
        moved: &mut Moved,
    ) -> Result<()> {
        let ledger = Ledger::read(self.db(), now)?;
        let (events, read_to) = triggers::observed(self.db(), now)?;
        self.after_choice(advisor, &ledger, now, moved)?;
        self.before_date(advisor, now, moved)?;
        self.plans(advisor, now, moved)?;
        self.review(&ledger, now, moved)?;
        let calendar = Calendar::read(self.db(), &events, now, &self.config().zone)?;
        self.before_meeting(advisor, &calendar, &events, now, moved)?;
        self.trigger_check_ins(templates, &events, read_to, now, moved)?;
        self.waiting_sessions(&events, now, moved)?;
        self.close_check_ins(
            advisor, templates, &ledger, &calendar, &events, read_to, now, moved,
        )
    }

    pub(super) fn fire(&self, c: CheckIn, moved: &mut Moved) -> Result<()> {
        tables::save_checkin(self.db(), &c)?;
        moved.fired.push(c.id);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // The kinds

    /// After a choice you took: once every forecast it committed is due, what each said
    /// beside what happened. A forecast no record has settled is asked about.
    fn after_choice(
        &self,
        advisor: &Advisor<'_>,
        ledger: &Ledger,
        now: Time,
        moved: &mut Moved,
    ) -> Result<()> {
        for d in advisor.decisions()? {
            let Some(choice) = d.choice.as_deref() else {
                continue;
            };
            if d.by != "you" && d.by != "message" {
                continue;
            }
            let key = format!("after_choice:{}", d.situation);
            if tables::has_key(self.db(), &key)? {
                continue;
            }
            let committed: Vec<&Forecast> = d
                .forecasts
                .iter()
                .filter_map(|id| ledger.forecasts().iter().find(|f| &f.id == id))
                .collect();
            let Some(closes) = committed.iter().map(|f| f.question.due).max() else {
                continue;
            };
            if now < closes {
                continue;
            }
            let s = advisor.situation(&d.situation)?;
            let about = s
                .choices
                .iter()
                .find(|c| c.choice.as_str() == choice)
                .map_or_else(|| choice.to_owned(), |c| c.about.clone());
            let asked_at = now.max(closes);
            let mut c = CheckIn::new(
                key,
                CheckInKind::AfterChoice,
                format!("you took \"{about}\": what was forecast, beside what happened"),
                closes,
                asked_at.plus(UNANSWERED_AFTER),
                now,
            );
            c.subject = Some(s.subject.clone());
            c.situation = Some(s.id.clone());
            c.compared = committed.iter().map(|f| self.compared(ledger, f)).collect();
            c.question = committed
                .iter()
                .filter(|f| ledger.current(&f.id).is_none())
                .find_map(|f| self.asked(f, asked_at));
            self.fire(c, moved)?;
        }
        Ok(())
    }

    fn question_text(&self, f: &Forecast) -> String {
        self.world()
            .schema
            .questions
            .get(&f.question.template)
            .map(|q| q.text.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| f.question.template.as_str().to_owned())
    }

    fn compared(&self, ledger: &Ledger, f: &Forecast) -> Compared {
        Compared {
            forecast: f.id.clone(),
            question: f.question.template.as_str().to_owned(),
            text: self.question_text(f),
            said: said(&f.distribution),
            happened: ledger.current(&f.id).map(|s| found(&s.found)),
        }
    }

    /// One question with fixed answers about a forecast: its outcomes.
    fn asked(&self, f: &Forecast, asked_at: Time) -> Option<Asked> {
        let AnswerShape::Outcomes(names) = &f.question.answer else {
            return None;
        };
        Some(Asked {
            text: self.question_text(f),
            answers: names.clone(),
            forecast: Some(f.id.clone()),
            voids_at: asked_at.plus(UNANSWERED_AFTER),
        })
    }

    /// Before a date: one working day ahead of an open situation's deadline, the
    /// comparison of its choices, or a rehearsal. Too late once the deadline's day starts.
    fn before_date(&self, advisor: &Advisor<'_>, now: Time, moved: &mut Moved) -> Result<()> {
        let zone = &self.config().zone;
        for s in advisor.pending()? {
            if !super::offered(&s) {
                continue;
            }
            let key = format!("before_date:{}", s.id);
            if tables::has_key(self.db(), &key)? {
                continue;
            }
            let (fires_at, cutoff) =
                clock::before_date(zone, &self.config().working_days, s.deadline);
            if now < fires_at || now >= cutoff {
                continue;
            }
            let mut c = CheckIn::new(
                key,
                CheckInKind::BeforeDate,
                format!(
                    "due {}: compare its choices, or rehearse it, a working day ahead ({})",
                    clock::date(zone, s.deadline),
                    s.text
                ),
                fires_at.max(s.raised_at),
                cutoff,
                now,
            );
            c.subject = Some(s.subject.clone());
            c.situation = Some(s.id.clone());
            self.fire(c, moved)?;
        }
        Ok(())
    }

    /// A plan record fires its check-in at its cue, and lapses at its expiry.
    fn plans(&self, advisor: &Advisor<'_>, now: Time, moved: &mut Moved) -> Result<()> {
        for p in advisor.plans()? {
            let key = format!("plan:{}", p.id);
            if now < p.when || tables::has_key(self.db(), &key)? {
                continue;
            }
            let s = advisor.situation(&p.situation)?;
            let mut c = CheckIn::new(
                key,
                CheckInKind::Plan,
                p.ask.clone(),
                p.when,
                p.expires,
                now,
            );
            c.subject = Some(s.subject);
            c.situation = Some(p.situation.clone());
            c.plan = Some(p.id.clone());
            c.question = Some(Asked {
                text: p.ask.clone(),
                answers: PLAN_ANSWERS.iter().map(|a| (*a).to_owned()).collect(),
                forecast: None,
                voids_at: p.expires,
            });
            self.fire(c, moved)?;
        }
        Ok(())
    }

    /// The weekly review at the time set, unless it is switched off: the week's
    /// forecasts, what happened, and the week's proposal.
    fn review(&self, ledger: &Ledger, now: Time, moved: &mut Moved) -> Result<()> {
        let Some(at) = self.config().review else {
            return Ok(());
        };
        let to = clock::last_weekly(&self.config().zone, at, now);
        let key = format!("review:{to}");
        if tables::has_key(self.db(), &key)? {
            return Ok(());
        }
        let from = Time(to.0 - clock::DAY.0 * 7);
        let line = |f: &Forecast| ReviewLine {
            forecast: f.id.clone(),
            question: f.question.template.as_str().to_owned(),
            subject: f.question.subject.as_str().to_owned(),
            said: said(&f.distribution),
            found: ledger.current(&f.id).map(|s| found(&s.found)),
        };
        let live = || ledger.forecasts().iter().filter(|f| is_live(f));
        let forecast = live()
            .filter(|f| f.committed_at >= from && f.committed_at < to)
            .map(line)
            .collect();
        let happened = live()
            .filter(|f| {
                ledger
                    .current(&f.id)
                    .is_some_and(|s| s.recorded_at >= from && s.recorded_at < to)
            })
            .map(line)
            .collect();
        let learn = learn::Learn::open(self.db()).map_err(|e| Error::Store(e.to_string()))?;
        let mut proposal = None;
        for week in [to, from] {
            if let Some(p) = learn
                .weekly_proposal(week)
                .map_err(|e| Error::Store(e.to_string()))?
            {
                proposal = Some(p);
                break;
            }
        }
        let changes = proposal.map(|p| ProposalShown {
            id: p.id,
            change: serde_json::to_value(&p.change).unwrap_or_default(),
            reason: p.reason,
            state: format!("{:?}", p.state).to_lowercase(),
        });
        // A first tick can be days after the last scheduled review. There was
        // nothing to review if even the oldest live forecast came later.
        if changes.is_none() && !live().any(|f| f.committed_at < to) {
            return Ok(());
        }
        let due = Time(to.0 + clock::DAY.0 * 7);
        let mut c = CheckIn::new(
            key,
            CheckInKind::Review,
            "the weekly review: what was forecast, what happened, what changes".into(),
            to,
            due,
            now,
        );
        c.question = changes
            .as_ref()
            .filter(|p| p.state == "proposed")
            .map(|p| Asked {
                text: format!("apply this week's proposed change? {}", p.reason),
                answers: REVIEW_ANSWERS.iter().map(|a| (*a).to_owned()).collect(),
                forecast: None,
                voids_at: due,
            });
        c.review = Some(Review {
            from,
            to,
            forecast,
            happened,
            changes,
        });
        self.fire(c, moved)
    }

    /// Fire the packs' triggers that raise a check-in, as of `now`. Returns the
    /// check-ins made.
    pub fn fire_triggers(&self, templates: &[Template], now: Time) -> Result<Vec<String>> {
        let (events, read_to) = triggers::observed(self.db(), now)?;
        self.fire_triggers_over(templates, &events, read_to, now)
    }

    /// Fire the packs' triggers that raise a check-in over these events, the sources
    /// read to `read_to`. Returns the check-ins made.
    pub fn fire_triggers_over(
        &self,
        templates: &[Template],
        events: &[Event],
        read_to: Time,
        now: Time,
    ) -> Result<Vec<String>> {
        let mut moved = Moved::default();
        self.trigger_check_ins(templates, events, read_to, now, &mut moved)?;
        Ok(moved.fired)
    }

    /// A trigger that raises a check-in fires the way one that raises a situation does,
    /// and raises one open check-in per trigger and subject.
    fn trigger_check_ins(
        &self,
        templates: &[Template],
        events: &[Event],
        read_to: Time,
        now: Time,
        moved: &mut Moved,
    ) -> Result<()> {
        for t in templates.iter().filter(|t| t.raises == Raises::CheckIn) {
            let mut firing = t.clone();
            firing.raises = Raises::Situation;
            for f in triggers::fire(&firing, self.world(), events, read_to, now) {
                if self.covered(&self.check_ins()?, &f) {
                    continue;
                }
                let key = format!("trigger:{}:{}:{}", t.trigger, f.subject, f.raised_by.id);
                if tables::has_key(self.db(), &key)? {
                    continue;
                }
                let due = now.plus(UNANSWERED_AFTER);
                let mut c = CheckIn::new(key, CheckInKind::Trigger, t.text.clone(), now, due, now);
                c.subject = Some(f.subject.clone());
                c.trigger = Some(t.trigger.clone());
                c.raised_by = Some(f.raised_by.id.clone());
                c.raised_by_at = Some(f.raised_by.at);
                c.question = t.opens.questions.iter().find_map(|q| {
                    let q = self.world().schema.questions.get(q)?;
                    let AnswerShape::Outcomes(names) = &q.answer else {
                        return None;
                    };
                    Some(Asked {
                        text: q.text.clone(),
                        answers: names.clone(),
                        forecast: None,
                        voids_at: due,
                    })
                });
                c.choices = t
                    .opens
                    .choices
                    .iter()
                    .filter_map(|id| self.world().schema.choices.get(id))
                    .map(|ct| ChoiceLine {
                        choice: ct.choice.as_str().to_owned(),
                        about: ct.about.clone(),
                    })
                    .collect();
                self.fire(c, moved)?;
            }
        }
        Ok(())
    }

    /// A coding-agent session waiting on you: its latest record is the agent's closing
    /// message, the importer found a question in it (`asks`), and nothing has come in the
    /// session for [`SESSION_WAITS`]. One check-in per question, however many records of
    /// the session ask it.
    fn waiting_sessions(&self, events: &[Event], now: Time, moved: &mut Moved) -> Result<()> {
        for e in sessions(events).into_values() {
            let Some(question) = text(e, "asks") else {
                continue;
            };
            if from_self(e) || now < e.at.plus(SESSION_WAITS) {
                continue;
            }
            let asked = first_asked(events, e);
            let key = format!("session:{}", asked.id);
            if tables::has_key(self.db(), &key)? {
                continue;
            }
            let said = format!("{} is waiting for you: “{question}”", session_name(e));
            let due = now.plus(UNANSWERED_AFTER);
            let mut c = CheckIn::new(key, CheckInKind::Session, said, now, due, now);
            c.raised_by = Some(asked.id.clone());
            c.raised_by_at = Some(asked.at);
            self.fire(c, moved)?;
        }
        Ok(())
    }

    /// A firing already has its check-in: one was raised from the same record; one for
    /// the same trigger and subject is still open; or one was raised from a later
    /// record. As first worded, only the same record counted.
    fn covered(&self, all: &[CheckIn], f: &Fired) -> bool {
        all.iter()
            .filter(|c| {
                c.kind == CheckInKind::Trigger
                    && c.trigger.as_deref() == Some(f.trigger.as_str())
                    && c.subject.as_ref() == Some(&f.subject)
            })
            .any(|c| {
                c.raised_by.as_ref() == Some(&f.raised_by.id)
                    || (!self.duplicate_situation
                        && (c.state == CheckInState::Open
                            || c.raised_by_at.is_some_and(|at| at >= f.raised_by.at)))
            })
    }

    /// Close what is done: a forecast a record settled, a question 3 days unanswered (its
    /// forecast void, "unanswered"), a plan at its expiry, a loop that closed by itself,
    /// a meeting cancelled or moved, a check-in whose date came.
    #[allow(clippy::too_many_arguments)]
    fn close_check_ins(
        &self,
        advisor: &Advisor<'_>,
        templates: &[Template],
        ledger: &Ledger,
        calendar: &Calendar<'_>,
        events: &[Event],
        read_to: Time,
        now: Time,
        moved: &mut Moved,
    ) -> Result<()> {
        for mut c in self.check_ins()? {
            if c.state != CheckInState::Open {
                continue;
            }
            let forecast = c.question.as_ref().and_then(|q| q.forecast.clone());
            let voids_at = c.question.as_ref().map(|q| q.voids_at);
            match c.kind {
                CheckInKind::AfterChoice if forecast.is_some() => {
                    let f = forecast.expect("checked");
                    if ledger.current(&f).is_some() {
                        c.close(CheckInState::Settled, "settled by a record", now);
                        moved.settled.push(c.id.clone());
                    } else if voids_at.is_some_and(|v| now >= v) {
                        self.void_unanswered(&f, now)?;
                        c.close(CheckInState::Void, "unanswered", now);
                        moved.voided.push(c.id.clone());
                    } else {
                        continue;
                    }
                }
                CheckInKind::Plan => {
                    if now < c.due {
                        continue;
                    }
                    c.close(CheckInState::Lapsed, "lapsed at its expiry", now);
                    moved.lapsed.push(c.id.clone());
                }
                CheckInKind::Trigger => {
                    let closed = self.loop_closed(&c, templates, events, read_to, now);
                    if closed {
                        c.close(CheckInState::Closed, "closed by itself", now);
                    } else if now >= c.due {
                        c.close(CheckInState::Closed, "unanswered", now);
                    } else {
                        continue;
                    }
                    moved.closed.push(c.id.clone());
                }
                CheckInKind::Session => {
                    let latest = c.raised_by.as_ref().and_then(|asked| {
                        let thread = events
                            .iter()
                            .find(|e| &e.id == asked)
                            .and_then(|e| text(e, "thread_id"))?;
                        let latest = sessions(events).remove(thread)?;
                        Some(first_asked(events, latest).id.clone())
                    });
                    if latest.as_ref() != c.raised_by.as_ref() {
                        c.close(CheckInState::Closed, "closed by itself", now);
                    } else if now >= c.due {
                        c.close(CheckInState::Closed, "its date came", now);
                    } else {
                        continue;
                    }
                    moved.closed.push(c.id.clone());
                }
                CheckInKind::BeforeDate => {
                    let open = c
                        .situation
                        .as_deref()
                        .map(|s| advisor.situation(s))
                        .transpose()?
                        .is_some_and(|s| super::offered(&s));
                    if open && now < c.due {
                        continue;
                    }
                    c.close(
                        CheckInState::Closed,
                        if open {
                            "its date came"
                        } else {
                            "the situation ended"
                        },
                        now,
                    );
                    moved.closed.push(c.id.clone());
                }
                CheckInKind::BeforeMeeting => {
                    let on = calendar.holds(&c.key, c.due);
                    if on && now < c.due {
                        continue;
                    }
                    c.close(
                        CheckInState::Closed,
                        if on {
                            "its meeting began"
                        } else {
                            "the meeting was cancelled or moved"
                        },
                        now,
                    );
                    moved.closed.push(c.id.clone());
                }
                CheckInKind::AfterChoice | CheckInKind::Review => {
                    if now < c.due {
                        continue;
                    }
                    c.close(CheckInState::Closed, "its date came", now);
                    moved.closed.push(c.id.clone());
                }
            }
            tables::save_checkin(self.db(), &c)?;
        }
        Ok(())
    }

    /// The loop a trigger's check-in watched closed without you.
    fn loop_closed(
        &self,
        c: &CheckIn,
        templates: &[Template],
        events: &[Event],
        read_to: Time,
        now: Time,
    ) -> bool {
        let (Some(t), Some(subject), Some(from)) = (
            c.trigger
                .as_deref()
                .and_then(|name| templates.iter().find(|t| t.trigger == name)),
            c.subject.as_ref(),
            c.raised_by_at,
        ) else {
            return false;
        };
        let reading = triggers::read(&t.fires_unless, subject, from, now, events, read_to, now);
        matches!(reading, Reading::Value { .. }) && triggers::open(&reading) == Some(false)
    }

    /// Void a forecast whose question went unanswered. Nothing else changes.
    fn void_unanswered(&self, forecast: &ForecastId, now: Time) -> Result<()> {
        let mut r = Resolution {
            id: String::new(),
            forecast: forecast.clone(),
            found: Resolved::Void(VoidReason::Unanswered),
            by: SettledBy::Rule,
            cites: Vec::new(),
            as_of: now,
            recorded_at: now,
        };
        r.id = digest(&r);
        self.db()
            .append(LogId::Ledger, now, &[Row::Resolution(r)], None)?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Answering

    /// Answer a check-in's question with one of its fixed answers. The answer is stored
    /// as an observed event from "you, in the app". An answer about a forecast settles
    /// it, by you, and is scored; in the weekly review it approves or declines the
    /// week's proposal.
    pub fn answer(&self, id: &str, answer: &str, now: Time) -> Result<CheckIn> {
        let mut c = self.check_in(id)?;
        if c.state != CheckInState::Open {
            return Err(Error::Refused(format!(
                "{id} is {}: it takes no answer now",
                c.state.name()
            )));
        }
        if c.fires_at > now {
            return Err(Error::Refused(format!("{id} has not been asked yet")));
        }
        let Some(q) = c.question.clone() else {
            return Err(Error::Refused(format!("{id} asks no question")));
        };
        let answer = answer.trim();
        if !q.answers.iter().any(|a| a == answer) {
            return Err(Error::Invalid(format!(
                "{id} takes one of: {}",
                q.answers.join(", ")
            )));
        }
        let ledger = Ledger::read(self.db(), now)?;
        if let Some(f) = &q.forecast
            && ledger.current(f).is_some()
        {
            return Err(Error::Refused(format!(
                "a record has already settled what {id} asks"
            )));
        }
        if c.kind == CheckInKind::Review {
            self.decide_proposal(&c, answer, now)?;
        }
        let event = self.append_answer(&c, &q, answer, now)?;
        if let Some(f) = &q.forecast {
            self.settle_by_you(&ledger, f, answer, &event, now)?;
        }
        c.state = CheckInState::Answered;
        c.answer = Some(answer.to_owned());
        c.answered_at = Some(now);
        c.answer_event = Some(event.id);
        c.closed_at = Some(now);
        tables::save_checkin(self.db(), &c)?;
        Ok(c)
    }

    fn decide_proposal(&self, c: &CheckIn, answer: &str, now: Time) -> Result<()> {
        let Some(p) = c.review.as_ref().and_then(|r| r.changes.as_ref()) else {
            return Err(Error::Refused(format!("{} carries no proposal", c.id)));
        };
        let learn = learn::Learn::open(self.db()).map_err(|e| Error::Store(e.to_string()))?;
        let done = if answer == REVIEW_ANSWERS[0] {
            let Some(base) = self.prompts.as_ref() else {
                return Err(Error::Refused(
                    "no prompt set is wired here, so a change cannot be applied; decline it, \
                     or approve it once one is"
                        .into(),
                ));
            };
            learn.approve(&p.id, base, now).map(|_| ())
        } else {
            learn.decline(&p.id, now)
        };
        done.map_err(|e| Error::Refused(e.to_string()))
    }

    /// Your answer, in the observed log from "you, in the app". The log never goes back
    /// in time: it is recorded no earlier than the last thing stored.
    fn append_answer(&self, c: &CheckIn, q: &Asked, answer: &str, now: Time) -> Result<Event> {
        let mut fields = BTreeMap::new();
        fields.insert("source".to_owned(), Value::Text(APP_SOURCE.into()));
        fields.insert("check_in".to_owned(), Value::Text(c.id.clone()));
        fields.insert("kind".to_owned(), Value::Text(c.kind.name().into()));
        fields.insert("answer".to_owned(), Value::Text(answer.to_owned()));
        if let Some(f) = &q.forecast {
            fields.insert("forecast".to_owned(), Value::Text(f.as_str().to_owned()));
        }
        self.append(ANSWERED, c.subject.iter().cloned().collect(), fields, now)
    }

    /// Your answer settles the forecast, by you, citing the event; scored against the
    /// three baselines.
    fn settle_by_you(
        &self,
        ledger: &Ledger,
        f: &ForecastId,
        answer: &str,
        event: &Event,
        now: Time,
    ) -> Result<()> {
        let value = Value::Text(answer.to_owned());
        let mut r = Resolution {
            id: String::new(),
            forecast: f.clone(),
            found: Resolved::Value(value.clone()),
            by: SettledBy::You,
            cites: vec![event.id.clone()],
            as_of: now,
            recorded_at: now,
        };
        r.id = digest(&r);
        let mut rows = vec![Row::Resolution(r.clone())];
        if let Some(forecast) = ledger.forecasts().iter().find(|x| &x.id == f)
            && let Some((rule, loss)) = kernel::ledger::score(&forecast.distribution, &value)
        {
            let baselines = scoring::baselines::three(ledger, forecast)
                .into_iter()
                .filter_map(|(name, d)| {
                    kernel::ledger::score(&d, &value)
                        .filter(|(r, _)| *r == rule)
                        .map(|(_, s)| (name, s))
                })
                .collect();
            let mut s = Score {
                id: String::new(),
                forecast: f.clone(),
                of: r.id.clone(),
                rule,
                value: loss,
                baselines,
                setup: forecast.frame.setup.digest(),
                recorded_at: now,
            };
            s.id = digest(&s);
            rows.push(Row::Score(s));
        }
        self.db().append(LogId::Ledger, now, &rows, None)?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Coding-agent sessions. Their records come from the session importer of `sources`,
// which marks each with the `agent` it was with and, on a closing message that asks you
// to decide or approve or a question asked through the agent's question tool (#236), the
// question in `asks`.

fn text<'e>(e: &'e Event, name: &str) -> Option<&'e str> {
    e.fields
        .get(name)
        .and_then(Value::as_text)
        .filter(|t| !t.is_empty())
}

fn from_self(e: &Event) -> bool {
    e.fields.get("is_from_self") == Some(&Value::Bool(true))
}

/// The latest current record of each coding-agent session, by its thread.
fn sessions(events: &[Event]) -> BTreeMap<&str, &Event> {
    let mut latest: BTreeMap<&str, &Event> = BTreeMap::new();
    for e in events {
        if e.deleted || e.kind.as_str() != "message" || text(e, "agent").is_none() {
            continue;
        }
        let Some(thread) = text(e, "thread_id") else {
            continue;
        };
        if latest.get(thread).is_none_or(|l| l.at <= e.at) {
            latest.insert(thread, e);
        }
    }
    latest
}

/// The record that first asked what `latest`, the latest of its session, asks: the
/// earliest with that question since you last wrote. An agent that goes on working after
/// it asks through its question tool closes its turn still asking (#236).
fn first_asked<'e>(events: &'e [Event], latest: &'e Event) -> &'e Event {
    let Some(question) = text(latest, "asks") else {
        return latest;
    };
    let session = || {
        events.iter().filter(|e| {
            !e.deleted
                && e.kind.as_str() == "message"
                && text(e, "agent").is_some()
                && text(e, "thread_id") == text(latest, "thread_id")
        })
    };
    let wrote = session().filter(|e| from_self(e)).map(|e| e.at).max();
    session()
        .filter(|e| !from_self(e) && text(e, "asks") == Some(question))
        .filter(|e| wrote.is_none_or(|at| e.at > at))
        .min_by_key(|e| e.at)
        .unwrap_or(latest)
}

/// A session by its agent, its title or the start of its id, and its project folder:
/// "Claude Code session “Kite launch page” in kite".
fn session_name(e: &Event) -> String {
    let agent = match text(e, "agent") {
        Some("claude-code") => "Claude Code",
        Some("codex") => "Codex",
        Some(other) => other,
        None => "Agent",
    };
    let named = match text(e, "subject") {
        Some(title) => format!("“{title}”"),
        None => text(e, "thread_id")
            .and_then(|t| t.split(':').nth(1))
            .map(|id| id.chars().take(8).collect())
            .unwrap_or_default(),
    };
    let project = text(e, "project")
        .and_then(|p| p.trim_end_matches('/').rsplit('/').next())
        .map(|p| format!(" in {p}"))
        .unwrap_or_default();
    format!("{agent} session {named}{project}")
}

/// What a forecast said, in a few words: each outcome's share.
fn said(d: &Distribution) -> String {
    match d {
        Distribution::Outcomes(p) => {
            let mut shares: Vec<(&String, &f64)> = p.iter().collect();
            shares.sort_by(|a, b| b.1.total_cmp(a.1).then(a.0.cmp(b.0)));
            shares
                .iter()
                .map(|(o, p)| format!("{o} {:.0}%", *p * 100.0))
                .collect::<Vec<_>>()
                .join(", ")
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// What happened, in a few words: the value, or why it is void.
fn found(r: &Resolved) -> String {
    match r {
        Resolved::Value(v) => match (v.as_text(), v.as_number()) {
            (Some(t), _) => t.to_owned(),
            (_, Some(n)) => format!("{n}"),
            _ => serde_json::to_string(v).unwrap_or_default(),
        },
        Resolved::Void(reason) => format!("void: {}", void_named(reason)),
    }
}
