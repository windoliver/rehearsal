//! Situations and their choices (package 4.2; design §02 "Proactive by default", §08
//! "Situation and its choices", "Recommendations and delivery" and "From a situation to
//! a scored choice"; specification `[Situation]`).
//!
//! ```text
//! raised ──simulated──▶ shown ──you act──▶ acted
//! shown ──you dismiss──▶ dismissed ──you act anyway──▶ acted
//! shown ──it resolves without you──▶ closed by itself
//! shown ──deadline passes──▶ expired: "do nothing" taken
//! shown, held back ──14 days──▶ dropped, with a note
//! ```
//!
//! - [`Advisor::pass`], on every sync: triggers fire ([`crate::triggers`]), one open
//!   situation per trigger and subject; each new situation gets 2 to 4 drafted choices
//!   ([`choices`]), its nudge forecast ([`nudge`]) and a run set of package 4.1, which
//!   plays the choices in the background ([`Advisor::simulate`]). Then each open
//!   situation moves on: shown once simulated, with what the gate allows ([`gate`]);
//!   a message you sent that shows the choice you took ([`detect`]); closed by itself
//!   when its trigger's loop closes without you; at its deadline "do nothing" is the
//!   choice taken; held back for 14 days and then dropped with a note.
//! - [`Advisor::describe`]: a situation from your own words, through the same templates.
//!   [`Advisor::describe_candidates`]: one ask, put to two to four candidates, compared
//!   on whether each replies inside the window, from their own record ([`candidates`]).
//!   Either is due by the day your words name ([`due`]), else after the `decide_within`
//!   the pack states for that kind's decisions.
//! - [`Advisor::take`] and [`Advisor::dismiss`]: your actions, stored as events in the
//!   observed log from the source "you, in the app". Taking a choice commits its
//!   forecasts to the ledger and writes the decision record; the other choices'
//!   forecasts go void (they were never committed). [`Advisor::plan`]: the if-then kept
//!   with a choice you took.
//! - [`guess`]: with the Ledger's switch on, your own guess, saved before Compare shows
//!   the shares and never a row of the ledger (#257).
//! - [`Advisor::run_futures`]: the choices played again under each future named for the
//!   subject's kind, only when you ask, and [`Advisor::future_rows`]: whether the lead
//!   holds under each (issue 258, [`crate::futures`]).
//!
//! Nothing here sends anything. A choice is a description of what you could do; the app
//! never does it for you.

pub mod asks;
pub mod away;
mod candidates;
pub mod choices;
mod confirmed;
mod decide;
pub mod detect;
pub mod doing;
mod due;
pub mod gate;
pub mod guess;
pub mod missing;
pub mod nudge;
mod tables;
mod under;
pub mod yours;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use jiff::tz::TimeZone;
use kernel::api::{KernelError, LogId, Row, Store, StoreError, predicate_observers};
use kernel::engine::World;
use kernel::ledger::{Resolved, digest};
use kernel::nouns::{
    BeliefId, ChoiceTemplateId, EntityId, Event, EventId, EventType, ForecastId, Span, Time, Value,
};
use kernel::questions::{AnswerShape, Reading};
use scoring::ledger::Ledger;
use scoring::observe::thread_of;
use serde::{Deserialize, Serialize};
use store::Db;

use crate::runs::{self, Ask, Runner, Runs, Shown};
use crate::triggers::{self, DESCRIBED, Mode, Past, Stored, Template};

pub use choices::{Candidate, Drafted, Opened, Role};
pub use confirmed::{CONFIRMED, Confirmed, Goes, WITHDREW};
pub use decide::{Card, ChoiceCard, Cue, PlanRecord, Stop, undo_until};
pub use detect::{Classified, Classify, Label, NoModel};
pub use gate::{Gap, Record, Verdict};
pub use yours::{Predict, Unplayed};

/// What [`Advisor::closed`] found, as it is stored and as the terminal and your agent read
/// it: with the identifier. A screen shows the name on the card instead (issue 329).
fn by_identifier((person, why): (EntityId, String)) -> String {
    format!("{person}: {why}")
}

/// A card's reviewed name takes precedence over a pack name or local ID.
/// Look up just this subject on comparison refreshes and practice turns.
pub fn display_name(db: &Db, world: &World, id: &EntityId) -> Result<String> {
    use store::rusqlite::OptionalExtension;
    let Some(entity) = world.entities.get(id) else {
        return Ok("Unavailable".to_owned());
    };
    let name: Option<String> = db.read_sql(|c| {
        if !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='intake_versions')",
            [],
            |row| row.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
        c.query_row(
            "SELECT json_extract(body,'$.name') FROM intake_versions
             WHERE object='entity:'||? ORDER BY seq DESC LIMIT 1",
            [id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map(Option::flatten)
    })?;
    Ok(name
        .as_deref()
        .or_else(|| entity.stated.get("name").and_then(Value::as_text))
        .or_else(|| entity.keys.get("name").map(String::as_str))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(id.as_str())
        .to_owned())
}

/// Your actions are stored from this source.
pub const APP_SOURCE: &str = "you, in the app";
/// A choice read from a message you sent is stored from this source, citing it.
pub const BY_MESSAGE: &str = "your sent message";
/// What the app read off the clock and the records: a situation closed by itself, its
/// date passed, or it was dropped.
pub const APP_READING: &str = "rehearsal, from the clock and the records";

/// A choice was taken: by you in the app, or read from a message you sent.
pub const TOOK: &str = "advisor/took";
/// A situation ended with no choice taken by you: you dismissed it, it closed by itself,
/// its date passed, or it was dropped.
pub const ENDED: &str = "advisor/ended";
/// You described a situation in your own words.
pub const DESCRIBED_EVENT: &str = "advisor/described";
/// You switched a trigger on.
pub const SWITCHED_ON: &str = "advisor/switched_on";

/// A message is assigned to a choice at this or more.
pub const SURE: f64 = 0.8;
/// How long a held-back situation is kept before it is dropped.
pub const HELD_FOR: Span = Span(14 * 86_400);
/// How long a choice you took in the app can be undone (#268). After it, the choice
/// stands.
pub const UNDO_FOR: Span = Span(10 * 60);
/// What you take when you did something not listed.
pub const OTHER: &str = "other";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Something asked for does not fit: nothing was written.
    Invalid(String),
    NotFound(String),
    /// A rule refuses it: nothing was written.
    Refused(String),
    Store(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(why) | Error::Refused(why) => f.write_str(why),
            // A trigger or a check-in, named with what it is.
            Error::NotFound(what) if what.contains(' ') => write!(f, "no {what}"),
            Error::NotFound(id) => write!(
                f,
                "No decision {id} in this data folder. It may belong to another folder, or \
                 have been erased."
            ),
            Error::Store(why) => write!(f, "the data folder: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<StoreError> for Error {
    fn from(e: StoreError) -> Error {
        Error::Store(e.0)
    }
}

impl From<runs::Error> for Error {
    fn from(e: runs::Error) -> Error {
        match e {
            runs::Error::Invalid(why) => Error::Invalid(why),
            runs::Error::Store(why) => Error::Store(why),
        }
    }
}

impl From<KernelError> for Error {
    fn from(e: KernelError) -> Error {
        Error::Store(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Where a situation stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Its choices are being simulated.
    Raised,
    Shown,
    /// You dismissed it. You may still act, until its deadline.
    Dismissed,
    Acted,
    ClosedByItself,
    /// Its deadline passed: "do nothing" was the choice taken.
    Expired,
    /// Held back 14 days, then dropped with a note.
    Dropped,
}

impl State {
    pub const ALL: [State; 7] = [
        State::Raised,
        State::Shown,
        State::Dismissed,
        State::Acted,
        State::ClosedByItself,
        State::Expired,
        State::Dropped,
    ];

    pub fn name(self) -> &'static str {
        match self {
            State::Raised => "raised",
            State::Shown => "shown",
            State::Dismissed => "dismissed",
            State::Acted => "acted",
            State::ClosedByItself => "closed_by_itself",
            State::Expired => "expired",
            State::Dropped => "dropped",
        }
    }

    /// Still waiting for a decision.
    pub fn pending(self) -> bool {
        matches!(self, State::Raised | State::Shown | State::Dismissed)
    }
}

/// Where the forecasts of one choice stand: open while the decision is, committed to the
/// ledger for the choice taken, void for the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fc {
    Open,
    Committed,
    Void,
}

/// How a choice came to be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// You said so in the app.
    You,
    /// A message you sent, read by the classifier.
    Message,
    /// The deadline passed: "do nothing".
    Deadline,
}

impl By {
    pub fn name(self) -> &'static str {
        match self {
            By::You => "you",
            By::Message => "message",
            By::Deadline => "deadline",
        }
    }
}

/// The choice taken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Taken {
    /// None: something not listed.
    pub choice: Option<ChoiceTemplateId>,
    pub by: By,
    pub at: Time,
    /// The event that showed it.
    pub record: Option<EventId>,
}

/// One situation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Situation {
    pub id: String,
    pub trigger: String,
    pub subject: EntityId,
    /// What it is about: the trigger's words, or yours.
    pub text: String,
    /// The event that raised it: the record that started the trigger's clock, or your
    /// description.
    pub raised_by: Option<EventId>,
    pub raised_by_at: Option<Time>,
    /// The thread of the record that raised it, when it names one.
    pub thread: Option<String>,
    pub raised_at: Time,
    pub deadline: Time,
    pub state: State,
    pub choices: Vec<Drafted>,
    /// The weight of each outcome in the ranking, keyed `template/outcome`.
    pub weights: BTreeMap<String, f64>,
    /// The run set its choices are played in.
    pub job: Option<String>,
    /// Earlier run sets, before a change of weights.
    #[serde(default)]
    pub jobs_before: Vec<String>,
    pub nudge: Option<ForecastId>,
    pub verdict: Option<Verdict>,
    pub held_since: Option<Time>,
    pub dismissed_at: Option<Time>,
    pub taken: Option<Taken>,
    /// The decision forecasts of each choice, by its name: its template, or
    /// `template@person` when the choices ask different people.
    pub forecasts: BTreeMap<String, Fc>,
    /// The forecasts committed for the choice taken.
    pub committed: Vec<ForecastId>,
    /// The message the app asked you about, once: which choice did it carry out?
    pub asked: Option<EventId>,
    /// Messages already read for the choice they show.
    pub considered: Vec<EventId>,
    pub closed_at: Option<Time>,
    pub note: Option<String>,
    /// Events written about it, and the time of the last: their ids and times follow on.
    pub events: u32,
    pub last_event_at: Option<Time>,
    /// Options your words named that are not among the choices, each with why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unplayed: Vec<Unplayed>,
    /// What you wrote you want to predict, and the question that answers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predict: Option<Predict>,
    /// Its choices played under futures you asked for (issue 258), oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub futures: Vec<FutureRun>,
}

/// The choices of a situation played under one future, beside one of its run sets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FutureRun {
    /// The future as it was when asked for: one removed or changed later keeps its row.
    pub future: crate::futures::Future,
    /// The run set it is played in.
    pub job: String,
    /// The situation's run set it was asked beside.
    pub of: String,
    pub at: Time,
}

impl Situation {
    fn index_of(&self, choice: &str) -> Option<usize> {
        self.choices
            .iter()
            .position(|c| c.choice.as_str() == choice)
    }

    fn do_nothing(&self) -> Option<usize> {
        self.choices.iter().position(|c| c.role == Role::DoNothing)
    }

    /// Why its simulation cannot choose between the options your words name, when it plays
    /// fewer than two of them as choices of their own. A share would then read as the
    /// answer to a question that no run asked, so nothing shows one.
    pub fn cannot_choose(&self) -> Option<String> {
        let played: Vec<&Drafted> = self.choices.iter().filter(|c| c.said.is_some()).collect();
        if self.unplayed.is_empty() || played.len() > 1 {
            return None;
        }
        let said = |alike: bool| {
            let options = self
                .unplayed
                .iter()
                .filter(move |u| u.same_as.is_some() == alike);
            options.map(|u| u.said.as_str()).collect::<Vec<_>>()
        };
        let (alike, other) = (said(true), said(false));
        let list = |said: &[&str]| {
            let quoted: Vec<String> = said.iter().map(|s| format!("“{s}”")).collect();
            match quoted.split_last() {
                Some((last, [])) => last.clone(),
                Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
                None => String::new(),
            }
        };
        let mut why = Vec::new();
        if let [one] = played.as_slice()
            && !alike.is_empty()
        {
            let same = list(&[&[one.words()], alike.as_slice()].concat());
            let about = one.about.trim().trim_end_matches('.');
            why.push(format!(
                "The simulation plays {same} as one choice: {about}."
            ));
        }
        if !other.is_empty() {
            why.push(format!("The simulation cannot play {}.", list(&other)));
        }
        why.push(
            "It cannot say which of your options is better, so no percentage is shown.".into(),
        );
        Some(why.join(" "))
    }
}

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Passed {
    pub raised: Vec<String>,
    pub shown: Vec<String>,
    pub acted: Vec<String>,
    /// Situations the app now asks you about: which choice did a message carry out?
    pub asked: Vec<String>,
    pub closed: Vec<String>,
    pub expired: Vec<String>,
    pub dropped: Vec<String>,
    pub released: Vec<String>,
    /// Trigger templates that did not load, and triggers that could not raise.
    pub problems: Vec<String>,
}

/// A rule as first worded, for the property tests of `[Situation]`. Never on in the app.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// Nothing happens at the deadline, and a self-close leaves the forecasts open.
    NothingAtDeadline,
    /// Dismissing scores the nudge, and so does every close after it.
    ScoredOnEveryClose,
}

/// The entities a record's confirmed identifiers name.
type Identifiers<'a> = Box<dyn Fn(&Event) -> Vec<EntityId> + 'a>;

/// The advisor over a data folder and the world its packs make.
pub struct Advisor<'a> {
    db: &'a Db,
    world: &'a World,
    templates: Vec<Template>,
    classifier: Box<dyn Classify + 'a>,
    runs: Runs,
    identifiers: Option<Identifiers<'a>>,
    example_seed: Option<u64>,
    /// Where you are: the day your words name ends here.
    zone: TimeZone,
    nothing_at_deadline: bool,
    scored_on_every_close: bool,
}

impl<'a> Advisor<'a> {
    /// The advisor with these trigger templates. No model is set up: a message you sent
    /// is never assigned to a choice, so the app asks.
    pub fn new(db: &'a Db, world: &'a World, templates: Vec<Template>) -> Result<Advisor<'a>> {
        tables::make(db)?;
        confirmed::make(db)?;
        Ok(Advisor {
            db,
            world,
            templates,
            classifier: Box::new(NoModel),
            runs: Runs::default(),
            identifiers: None,
            example_seed: None,
            zone: TimeZone::system(),
            nothing_at_deadline: false,
            scored_on_every_close: false,
        })
    }

    pub fn with_classifier(mut self, c: impl Classify + 'a) -> Advisor<'a> {
        self.classifier = Box::new(c);
        self
    }

    /// Reproduce the random draws of an isolated example. Ordinary decisions
    /// derive their seeds independently from the situation identifier.
    pub fn with_example_seed(mut self, seed: u64) -> Self {
        self.example_seed = Some(seed);
        self
    }

    /// How a record's confirmed identifiers name entities (issue #183), such as the team
    /// whose channel it is in. With it the pass reads asks to teams and their replies;
    /// without it, it adds none and takes none back.
    pub fn with_identifiers(mut self, named: impl Fn(&Event) -> Vec<EntityId> + 'a) -> Advisor<'a> {
        self.identifiers = Some(Box::new(named));
        self
    }

    /// Runs per choice in the run sets it starts.
    pub fn with_runs(mut self, runs: Runs) -> Advisor<'a> {
        self.runs = runs;
        self
    }

    /// The time zone a day your words name is read in. Unset, the machine's.
    pub fn with_zone(mut self, zone: TimeZone) -> Advisor<'a> {
        self.zone = zone;
        self
    }

    /// The advisor with the rules as first worded, one switch per flaw.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(mut self, flaws: &[FirstWording]) -> Advisor<'a> {
        self.nothing_at_deadline = flaws.contains(&FirstWording::NothingAtDeadline);
        self.scored_on_every_close = flaws.contains(&FirstWording::ScoredOnEveryClose);
        self
    }

    pub fn templates(&self) -> &[Template] {
        &self.templates
    }

    fn template(&self, trigger: &str) -> Option<&Template> {
        self.templates.iter().find(|t| t.trigger == trigger)
    }

    // -----------------------------------------------------------------------
    // Reading

    pub fn situation(&self, id: &str) -> Result<Situation> {
        tables::one(self.db, id)?.ok_or_else(|| Error::NotFound(id.to_owned()))
    }

    /// Every situation, oldest first.
    pub fn situations(&self) -> Result<Vec<Situation>> {
        tables::list(self.db, None)
    }

    /// The situations still waiting for a decision, oldest first.
    pub fn pending(&self) -> Result<Vec<Situation>> {
        tables::list(
            self.db,
            Some(&[State::Raised, State::Shown, State::Dismissed]),
        )
    }

    fn save(&self, s: &Situation) -> Result<()> {
        tables::save(self.db, s)
    }

    // -----------------------------------------------------------------------
    // The pass

    /// The pass on every sync: triggers fire, then each open situation moves on.
    pub fn pass(&self, now: Time) -> Result<Passed> {
        let mut passed = Passed::default();
        if let Err(e) = self.read_people(now) {
            passed.problems.push(format!("asks and replies: {e}"));
        }
        let (events, read_to) = triggers::observed(self.db, now)?;
        let ledger = Ledger::read(self.db, now)?;
        let states = self.trigger_states(&events, &ledger, now)?;
        for t in &self.templates {
            let Some(state) = states.iter().find(|s| s.trigger == t.trigger) else {
                continue;
            };
            let all = self.situations()?;
            let since_trial = all
                .iter()
                .any(|s| s.trigger == t.trigger && s.raised_at >= state.since);
            if !state.fires(since_trial) {
                continue;
            }
            // The newest first: of several asks from one person, the decision is about the
            // last one.
            for f in triggers::fire(t, self.world, &events, read_to, now)
                .into_iter()
                .rev()
            {
                let all = self.situations()?;
                // Answered after the window, and the app read both at once: nothing is
                // left to decide.
                if covered(&all, &f)
                    || closed_since(t, &f.subject, f.raised_by.at, &events, read_to, now)
                {
                    continue;
                }
                match self.raise_fired(t, &f, now) {
                    Ok(s) => passed.raised.push(s.id),
                    Err(e) => passed.problems.push(format!("{}: {e}", t.trigger)),
                }
                if state.mode == Mode::Trial {
                    break;
                }
            }
        }
        self.advance(&events, read_to, &ledger, now, &mut passed)?;
        Ok(passed)
    }

    /// Move each open situation on: shown once simulated; a message that shows the
    /// choice you took; closed by itself; held back too long; past its deadline.
    fn advance(
        &self,
        events: &[Event],
        read_to: Time,
        ledger: &Ledger,
        now: Time,
        passed: &mut Passed,
    ) -> Result<()> {
        for mut s in self.pending()? {
            self.retitle(&mut s)?;
            self.show(&mut s, ledger, now, passed)?;
            self.read_messages(&mut s, events, now, passed)?;
            self.check_closed(&mut s, events, read_to, now, passed)?;
            self.check_held(&mut s, now, passed)?;
            self.check_deadline(&mut s, now, passed)?;
        }
        Ok(())
    }

    /// An open situation takes its trigger's current title, so a title a pack has
    /// corrected does not stay wrong until the decision closes.
    fn retitle(&self, s: &mut Situation) -> Result<()> {
        let title = self
            .template(&s.trigger)
            .map_or_else(|| capital(&s.text), |t| t.text.clone());
        if s.text != title {
            s.text = title;
            self.save(s)?;
        }
        Ok(())
    }

    /// Detection only: read the messages you sent for the choice they show.
    pub fn detect(&self, now: Time) -> Result<Passed> {
        let mut passed = Passed::default();
        let (events, _) = triggers::observed(self.db, now)?;
        for mut s in self.pending()? {
            self.read_messages(&mut s, &events, now, &mut passed)?;
        }
        Ok(passed)
    }

    /// Self-close only: situations whose trigger's loop closed without you.
    pub fn close_by_itself(&self, now: Time) -> Result<Passed> {
        let mut passed = Passed::default();
        let (events, read_to) = triggers::observed(self.db, now)?;
        for mut s in self.pending()? {
            self.check_closed(&mut s, &events, read_to, now, &mut passed)?;
        }
        Ok(passed)
    }

    /// The deadline check only: past its deadline "do nothing" is taken, and a
    /// situation held back 14 days is dropped.
    pub fn review(&self, now: Time) -> Result<Passed> {
        let mut passed = Passed::default();
        for mut s in self.pending()? {
            self.check_held(&mut s, now, &mut passed)?;
            self.check_deadline(&mut s, now, &mut passed)?;
        }
        Ok(passed)
    }

    /// Play the run sets of situations still being simulated, to the end.
    pub fn simulate(&self, now: Time) -> Result<usize> {
        let runner = Runner::new(self.db, self.world)?;
        let mut n = 0;
        for s in self.pending()? {
            if s.state != State::Raised {
                continue;
            }
            if let Some(job) = &s.job {
                runner.work(job, || now)?;
                n += 1;
            }
        }
        Ok(n)
    }

    // -----------------------------------------------------------------------
    // Raising

    fn raise_fired(&self, t: &Template, f: &triggers::Fired, now: Time) -> Result<Situation> {
        self.raise(Raise {
            trigger: &t.trigger,
            text: t.text.clone(),
            choices: &t.opens.choices,
            weights: &t.weights,
            decide_within: t.decide_within,
            subject: &f.subject,
            raised_by: Some(&f.raised_by),
            now,
            own: Own::default(),
        })
    }

    /// A situation from your own words. It is about the one entity your words name, or
    /// `about`; its choices come from the trigger templates for that entity's kind, or
    /// every choice for the kind when none raises a situation.
    pub fn describe(&self, words: &str, about: Option<&EntityId>, now: Time) -> Result<Situation> {
        self.describe_in_project(words, about, None, None, now)
    }

    /// A confirmed project groups the description in a status note. It does
    /// not replace the person or thing whose behaviour is being compared.
    ///
    /// Options your words name ("ask him today or wait?") are the choices, each matched
    /// to the pack choice that does it, beside the two always listed. `predict`, what you
    /// wrote you want to predict, ranks the choices when a rule can answer it; when none
    /// can, the nearest question one can is named (issue #266).
    pub fn describe_in_project(
        &self,
        words: &str,
        about: Option<&EntityId>,
        project: Option<&EntityId>,
        predict: Option<&str>,
        now: Time,
    ) -> Result<Situation> {
        if let Some(id) = project
            && !self
                .world
                .entities
                .get(id)
                .is_some_and(|e| e.kind.as_str() == "work/project")
        {
            return Err(Error::Invalid("Choose an existing project".into()));
        }
        let words = words.trim();
        if words.is_empty() {
            return Err(Error::Invalid(
                "describe the situation in a few words".into(),
            ));
        }
        let subject = match about {
            Some(a) if self.world.entities.contains_key(a) => a.clone(),
            Some(a) => return Err(Error::Invalid(format!("{a} is not in your world"))),
            None => named(self.world, words)?,
        };
        let kind = &self.world.entities[&subject].kind;
        let templates: Vec<&Template> = self
            .templates
            .iter()
            .filter(|t| t.about == *kind && t.raises == triggers::Raises::Situation)
            .collect();
        let mut ids: Vec<ChoiceTemplateId> = Vec::new();
        let mut weights = BTreeMap::new();
        for t in &templates {
            for c in &t.opens.choices {
                if !ids.contains(c) {
                    ids.push(c.clone());
                }
            }
            for (k, w) in &t.weights {
                weights.entry(k.clone()).or_insert(*w);
            }
        }
        if ids.is_empty() {
            ids = self
                .world
                .schema
                .choices
                .values()
                .filter(|c| c.for_kind == *kind)
                .map(|c| c.choice.clone())
                .collect();
        }
        let decide_within = self.due_in(words, templates.iter().find_map(|t| t.decide_within), now);
        let options = yours::read(self.world, &subject, &ids, words);
        let ids = options.ids(self.world, &ids);
        // Check the choices before your action is stored.
        let drafted = choices::draft(self.world, DESCRIBED, &ids, &subject, &weights, now, &[])
            .map_err(Error::Invalid)?;
        let predict = predict.map(str::trim).filter(|p| !p.is_empty()).map(|p| {
            let (read, ranked) = yours::predict(self.world, &subject, &drafted, p);
            if let Some(ranked) = ranked {
                weights = ranked;
            }
            read
        });
        let mut fields = BTreeMap::new();
        fields.insert("words".to_owned(), Value::Text(words.to_owned()));
        fields.insert(
            "subject".to_owned(),
            Value::Text(subject.as_str().to_owned()),
        );
        let event = self.append_action(
            DESCRIBED_EVENT,
            project.cloned().into_iter().collect(),
            fields,
            now,
            now,
        )?;
        self.raise(Raise {
            trigger: DESCRIBED,
            text: capital(words),
            choices: &ids,
            weights: &weights,
            decide_within,
            subject: &subject,
            raised_by: Some(&event),
            now,
            own: Own {
                said: options.said(),
                unplayed: options.unplayed,
                predict,
            },
        })
    }

    /// How soon a decision you described is due: by the end of the day your words name,
    /// else after what its pack states. Unset, `open` takes the longest horizon of the
    /// questions it opens.
    fn due_in(&self, words: &str, stated: Option<Span>, now: Time) -> Option<Span> {
        due::named_day(words, &self.zone, now)
            .map(|by| Span(by.0 - now.0))
            .or(stated)
    }

    fn raise(&self, r: Raise<'_>) -> Result<Situation> {
        let beliefs = choices::beliefs(self.db, r.now)?;
        let drafted = choices::draft(
            self.world, r.trigger, r.choices, r.subject, r.weights, r.now, &beliefs,
        )
        .map_err(Error::Invalid)?;
        self.open(r, drafted)
    }

    /// Open a situation with its drafted choices: its nudge, and the run set its choices
    /// are played in.
    fn open(&self, r: Raise<'_>, mut drafted: Vec<Drafted>) -> Result<Situation> {
        let now = r.now;
        for c in &mut drafted {
            c.said = r.own.said.get(&c.choice).cloned();
        }
        let horizon = drafted
            .iter()
            .flat_map(|c| &c.opens)
            .filter_map(|o| self.world.schema.questions.get(&o.template))
            .map(|q| q.horizon)
            .max_by_key(|h| h.0);
        let within = r
            .decide_within
            .or(horizon)
            .filter(|s| s.0 > 1)
            .unwrap_or(Span(86_400));
        let key = (
            r.trigger,
            r.subject.as_str(),
            r.raised_by.map(|e| e.id.as_str()),
        );
        let id = format!("sit-{}", &digest(&key)[..16]);
        if tables::one(self.db, &id)?.is_some() {
            return Err(Error::Refused(format!("situation {id} is already raised")));
        }
        let mut s = Situation {
            id: id.clone(),
            trigger: r.trigger.to_owned(),
            subject: r.subject.clone(),
            text: r.text,
            raised_by: r.raised_by.map(|e| e.id.clone()),
            raised_by_at: r.raised_by.map(|e| e.at),
            thread: r.raised_by.and_then(thread_of).map(str::to_owned),
            raised_at: now,
            deadline: now.plus(within),
            state: State::Raised,
            forecasts: drafted
                .iter()
                .map(|c| (c.choice.as_str().to_owned(), Fc::Open))
                .collect(),
            choices: drafted,
            weights: r.weights.clone(),
            job: None,
            jobs_before: Vec::new(),
            nudge: None,
            verdict: None,
            held_since: None,
            dismissed_at: None,
            taken: None,
            committed: Vec::new(),
            asked: None,
            considered: Vec::new(),
            closed_at: None,
            note: None,
            events: 0,
            last_event_at: None,
            unplayed: r.own.unplayed,
            predict: r.own.predict,
            futures: Vec::new(),
        };
        // The nudge: "you will act on this inside its window", at the trigger's past act
        // rate.
        let (acted, ended) = self.act_record(r.trigger)?;
        let f = nudge::forecast(nudge::question(&s), nudge::act_rate(acted, ended), now);
        kernel::api::commit(self.db, &f, &*predicate_observers())?;
        s.nudge = Some(f.id.clone());
        self.start_runs(&mut s, now);
        self.save(&s)?;
        Ok(s)
    }

    /// Start a run set of the situation's choices, under its weights.
    fn start_runs(&self, s: &mut Situation, now: Time) {
        let n = s.jobs_before.len() + usize::from(s.job.is_some());
        let job = if n == 0 {
            format!("{}-runs", s.id)
        } else {
            format!("{}-runs-{}", s.id, n + 1)
        };
        let weights = ranked(self.world, s);
        // Keep held-back candidates and unfinished moves on the card.
        // Neither participates in forecasts or rankings.
        let played: Vec<&Drafted> = s
            .choices
            .iter()
            .filter(|c| !c.opens.is_empty())
            .filter(|c| c.candidate.as_ref().is_none_or(|c| c.held_back.is_none()))
            .collect();
        if played.is_empty() {
            s.note = Some(if s.choices.iter().any(|c| c.candidate.is_some()) {
                "no candidate has a record of their own, so none is played and nothing is ranked"
                    .into()
            } else {
                "no choice opens a question, so nothing is forecast".into()
            });
            return;
        }
        // The question each candidate is ranked on: the one weighed that its choice opens.
        // A person's and a team's differ, and the first one's is the lead.
        let ranked_on = |c: &Drafted| {
            c.candidate.as_ref()?;
            weights.keys().find_map(|key| {
                let (question, outcome) = key.rsplit_once('/')?;
                let question = c.forecast().find(|q| q.as_str() == question)?;
                Some(runs::Lead {
                    question: question.clone(),
                    outcome: outcome.to_owned(),
                })
            })
        };
        let asked = ranked_on(played[0]);
        // When a single common outcome defines success, its share and interval
        // must describe the same outcome that the advisor is ranking.
        let single = weights.iter().next().and_then(|(key, weight)| {
            let (question, outcome) = key.rsplit_once('/')?;
            (weights.len() == 1
                && *weight > 0.0
                && played
                    .iter()
                    .all(|c| c.forecast().any(|q| q.as_str() == question)))
            .then(|| runs::Lead {
                question: kernel::nouns::QuestionTemplateId::new(question),
                outcome: outcome.to_owned(),
            })
        });
        let lead = asked.or(single);
        let candidates = played
            .iter()
            .filter_map(|choice| {
                let c = choice.candidate.as_ref()?;
                let opens = self.world.schema.choices.get(&c.template);
                let own = ranked_on(choice).map(|own| own.question).filter(|q| {
                    lead.as_ref().is_none_or(|lead| lead.question != *q)
                        || opens.is_none_or(|t| !t.opens.contains(q))
                });
                Some(runs::Candidate {
                    subject: c.subject.clone(),
                    rate: f64::from(c.replied) / f64::from(c.asks.max(1)),
                    asks: Some(c.asks),
                    question: own,
                })
            })
            .collect::<Vec<_>>();
        let weights = match &lead {
            Some(lead) if !candidates.is_empty() => {
                BTreeMap::from([(format!("{}/{}", lead.question, lead.outcome), 1.0)])
            }
            _ => weights,
        };
        let ask = Ask {
            subject: s.subject.clone(),
            choices: played.iter().map(|c| c.template().clone()).collect(),
            situation: s.text.clone(),
            lead,
            weights,
            as_of: now,
            horizon: None,
            wider: false,
            seed: self
                .example_seed
                .unwrap_or_else(|| u64::from_str_radix(&digest(&s.id)[..8], 16).unwrap_or(0)),
            runs: self.runs,
            candidates,
        };
        let made = Runner::new(self.db, self.world).and_then(|r| r.create(&job, &ask, now));
        match made {
            Ok(_) => {
                if let Some(old) = s.job.replace(job) {
                    s.jobs_before.push(old);
                }
                s.note = None;
            }
            Err(why) => {
                s.note = Some(format!("its choices could not be simulated: {why}"));
            }
        }
    }

    /// The trigger's situations that ended, and how many of them you acted on.
    fn act_record(&self, trigger: &str) -> Result<(usize, usize)> {
        let all = self.situations()?;
        let ended: Vec<&Situation> = all
            .iter()
            .filter(|s| s.trigger == trigger && !s.state.pending())
            .collect();
        let acted = ended.iter().filter(|s| s.state == State::Acted).count();
        Ok((acted, ended.len()))
    }

    /// Change the weights of a situation still open for a decision: its choices are
    /// played again under them.
    pub fn weigh(&self, id: &str, weights: BTreeMap<String, f64>, now: Time) -> Result<Situation> {
        let mut s = self.situation(id)?;
        if !matches!(s.state, State::Raised | State::Shown) {
            return Err(Error::Refused(format!(
                "{id} is {}: its weights can no longer change",
                s.state.name()
            )));
        }
        if weights.values().any(|w| !w.is_finite() || *w < 0.0) {
            return Err(Error::Invalid("weights are numbers of 0 or more".into()));
        }
        if s.choices.iter().any(|c| c.candidate.is_some()) {
            return Err(Error::Refused(format!(
                "{id} compares candidates on one outcome, a reply inside the window: its \
                 weights do not change"
            )));
        }
        let ids: Vec<ChoiceTemplateId> = s.choices.iter().map(|c| c.choice.clone()).collect();
        let beliefs = choices::beliefs(self.db, s.raised_at)?;
        let drafted = choices::draft(
            self.world,
            &s.trigger,
            &ids,
            &s.subject,
            &weights,
            s.raised_at,
            &beliefs,
        )
        .map_err(Error::Invalid)?;
        s.choices = drafted;
        s.weights = weights;
        let before = s.job.clone();
        self.start_runs(&mut s, now);
        if s.job == before {
            return Err(Error::Invalid(
                s.note
                    .clone()
                    .unwrap_or_else(|| "the weights do not fit".into()),
            ));
        }
        s.state = State::Raised;
        s.verdict = None;
        self.save(&s)?;
        Ok(s)
    }

    /// Play a situation still open for a decision again, under the same weights and on
    /// the same seed, against the cards as they are now: what you reviewed after a
    /// hand-in for what it was missing (issue #300).
    pub fn again(&self, id: &str, now: Time) -> Result<Situation> {
        let mut s = self.situation(id)?;
        if !matches!(s.state, State::Raised | State::Shown) {
            return Err(Error::Refused(format!(
                "{id} is {}: it is no longer compared",
                s.state.name()
            )));
        }
        let before = s.job.clone();
        self.start_runs(&mut s, now);
        if s.job == before {
            return Err(Error::Invalid(
                s.note
                    .clone()
                    .unwrap_or_else(|| "its choices could not be played again".into()),
            ));
        }
        s.state = State::Raised;
        s.verdict = None;
        self.save(&s)?;
        Ok(s)
    }

    // -----------------------------------------------------------------------
    // Moving on

    fn show(
        &self,
        s: &mut Situation,
        ledger: &Ledger,
        now: Time,
        passed: &mut Passed,
    ) -> Result<()> {
        if !matches!(s.state, State::Raised | State::Shown) {
            return Ok(());
        }
        let Some(job) = s.job.clone() else {
            if s.state == State::Raised {
                s.state = State::Shown;
                s.verdict = Some(Verdict::NoPick {
                    why: s
                        .note
                        .clone()
                        .unwrap_or_else(|| "its choices were not simulated".into()),
                });
                passed.shown.push(s.id.clone());
                self.save(s)?;
            }
            return Ok(());
        };
        let runner = Runner::new(self.db, self.world)?;
        if !played(&runner, &job)? {
            return Ok(());
        }
        let shown = runner.shown(&job, now)?;
        if shown.state != "done" {
            return Ok(());
        }
        let verdict = match s.cannot_choose() {
            Some(why) => Verdict::NoPick { why },
            None => self.verdict(&runner, &job, &shown, ledger, now)?,
        };
        let was_held = matches!(s.verdict, Some(Verdict::HeldBack { .. }));
        let held = matches!(verdict, Verdict::HeldBack { .. });
        if s.state == State::Raised {
            s.state = State::Shown;
            passed.shown.push(s.id.clone());
        } else if was_held && !held {
            passed.released.push(s.id.clone());
        }
        if held && s.held_since.is_none() {
            s.held_since = Some(now);
        }
        if !held {
            s.held_since = None;
        }
        if s.verdict.as_ref() != Some(&verdict) || s.state == State::Shown {
            s.verdict = Some(verdict);
            self.save(s)?;
        }
        Ok(())
    }

    fn verdict(
        &self,
        runner: &Runner<'_>,
        job: &str,
        shown: &Shown,
        ledger: &Ledger,
        now: Time,
    ) -> Result<Verdict> {
        let plan = runner.plan(job)?;
        let record = Record::under(&plan, ledger);
        let withheld = self.closed(&plan, now)?.map(by_identifier);
        Ok(gate::verdict(shown, &record, withheld.as_deref()))
    }

    /// The person in the situation whose behavioural predictions may not be shown, and
    /// why, if there is one: the run set's set-up has a person speak through a model, and
    /// the fidelity gate of package 3.5 is closed for them.
    pub fn closed(&self, plan: &runs::Plan, now: Time) -> Result<Option<(EntityId, String)>> {
        let voiced = plan
            .behaviours()
            .any(|b| b.form == forms::voice::VOICE.form);
        if !voiced {
            return Ok(None);
        }
        let fidelity =
            learn::fidelity::Fidelity::open(self.db).map_err(|e| Error::Store(e.to_string()))?;
        // Each person the run set plays: its candidates, or the subject.
        let mut people: Vec<&EntityId> = plan.choices.iter().map(|c| &c.subject).collect();
        people.dedup();
        for person in people {
            let gate = fidelity
                .decide(person, None, now)
                .map_err(|e| Error::Store(e.to_string()))?;
            if !gate.open {
                return Ok(Some((person.clone(), gate.why())));
            }
        }
        Ok(None)
    }

    fn read_messages(
        &self,
        s: &mut Situation,
        events: &[Event],
        now: Time,
        passed: &mut Passed,
    ) -> Result<()> {
        if !s.state.pending() || s.taken.is_some() {
            return Ok(());
        }
        // A message that begins with the words of a draft you confirmed carries out that
        // draft's choice. The classifier reads any other.
        let carried = self.carried_out(s, events)?;
        let mut found: Vec<Event> = detect::candidates(s, self.world, events)
            .into_iter()
            .filter(|m| !carried.contains_key(&m.id))
            .cloned()
            .chain(carried.values().map(|(m, _)| m.clone()))
            .collect();
        found.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        for m in found {
            s.considered.push(m.id.clone());
            let label = match carried.get(&m.id) {
                Some((_, i)) => Some(Label::Choice(*i)),
                None => self
                    .classifier
                    .classify(&m, &s.choices)
                    .ok()
                    .and_then(|c| detect::assign(&c)),
            };
            match label {
                Some(Label::Choice(i)) if i < s.choices.len() => {
                    self.take_now(s, Some(i), By::Message, Some(&m), now)?;
                    passed.acted.push(s.id.clone());
                    return Ok(());
                }
                Some(Label::Other) => {
                    self.take_now(s, None, By::Message, Some(&m), now)?;
                    passed.acted.push(s.id.clone());
                    return Ok(());
                }
                _ => {
                    if s.asked.is_none() {
                        s.asked = Some(m.id.clone());
                        passed.asked.push(s.id.clone());
                    }
                }
            }
        }
        self.save(s)
    }

    fn check_closed(
        &self,
        s: &mut Situation,
        events: &[Event],
        read_to: Time,
        now: Time,
        passed: &mut Passed,
    ) -> Result<()> {
        if !s.state.pending() || now > s.deadline {
            return Ok(());
        }
        let (Some(t), Some(from)) = (self.template(&s.trigger), s.raised_by_at) else {
            return Ok(());
        };
        // One you dismissed stays so: that takes the ask back too.
        let taken_back = match &s.raised_by {
            Some(id) if s.state != State::Dismissed => {
                asks::taken_back(id, &s.subject, from, events)
                    && !triggers::came_after(self.db, id, now)?
            }
            _ => false,
        };
        if taken_back || closed_since(t, &s.subject, from, events, read_to, now) {
            self.end(s, How::ClosedByItself, None, now)?;
            passed.closed.push(s.id.clone());
        }
        Ok(())
    }

    fn check_held(&self, s: &mut Situation, now: Time, passed: &mut Passed) -> Result<()> {
        if s.state != State::Shown {
            return Ok(());
        }
        let (Some(Verdict::HeldBack { why }), Some(since)) = (&s.verdict, s.held_since) else {
            return Ok(());
        };
        if now < since.plus(HELD_FOR) {
            return Ok(());
        }
        let note = format!("dropped after 14 days held back: {why}");
        self.end(s, How::Dropped, Some(note), now)?;
        passed.dropped.push(s.id.clone());
        Ok(())
    }

    fn check_deadline(&self, s: &mut Situation, now: Time, passed: &mut Passed) -> Result<()> {
        if !s.state.pending() || now <= s.deadline || self.nothing_at_deadline {
            return Ok(());
        }
        let Some(nothing) = s.do_nothing() else {
            // An ask put to no candidate by its deadline: none is taken, and every
            // candidate's forecasts go void.
            self.end(s, How::DatePassed, None, now)?;
            passed.expired.push(s.id.clone());
            return Ok(());
        };
        self.take_now(s, Some(nothing), By::Deadline, None, now)?;
        passed.expired.push(s.id.clone());
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Triggers

    /// Every trigger's state, decided afresh and stored when it changed: those with a
    /// template, and those kept without one.
    pub fn triggers(&self, now: Time) -> Result<Vec<triggers::State>> {
        let (events, _) = triggers::observed(self.db, now)?;
        let ledger = Ledger::read(self.db, now)?;
        self.trigger_states(&events, &ledger, now)
    }

    fn trigger_states(
        &self,
        events: &[Event],
        ledger: &Ledger,
        now: Time,
    ) -> Result<Vec<triggers::State>> {
        let all = self.situations()?;
        let mut names: BTreeSet<String> =
            self.templates.iter().map(|t| t.trigger.clone()).collect();
        names.extend(tables::triggers(self.db)?);
        names.extend(all.iter().map(|s| s.trigger.clone()));
        let mut out = Vec::new();
        for name in names {
            let mine: Vec<&Situation> = all.iter().filter(|s| s.trigger == name).collect();
            let mut past: Vec<Past> = mine
                .iter()
                .map(|s| Past {
                    raised_at: s.raised_at,
                    dismissed: s.dismissed_at.is_some(),
                    ended: !s.state.pending() || s.dismissed_at.is_some(),
                    nudge: s.nudge.as_ref().and_then(|f| brier(ledger, f)),
                })
                .collect();
            if let Some(t) = self.template(&name) {
                past.extend(triggers::dismissed_starts(t, events));
                past.sort_by_key(|p| p.raised_at);
            }
            let switched_on = events
                .iter()
                .filter(|e| {
                    e.kind.as_str() == SWITCHED_ON
                        && e.fields.get("trigger").and_then(Value::as_text) == Some(&name)
                })
                .map(|e| e.at)
                .max();
            let stored = tables::trigger(self.db, &name)?;
            let next: Stored = triggers::next(&name, stored.as_ref(), &past, switched_on, now);
            if stored.as_ref() != Some(&next) {
                tables::set_trigger(self.db, &name, &next)?;
            }
            let (dismissed, of) = triggers::dismissals(&past, next.counts_from);
            let (nudge_score, nudges) = triggers::nudge_score(&past, next.counts_from);
            out.push(triggers::State {
                no_template: name != DESCRIBED && self.template(&name).is_none(),
                trigger: name,
                mode: next.mode,
                since: next.since,
                note: next.note,
                firings: mine.len(),
                dismissed,
                of,
                nudge_score,
                nudges,
            });
        }
        Ok(out)
    }

    /// Switch a trigger on: stored as your action. It counts afresh from now.
    pub fn switch_on(&self, trigger: &str, now: Time) -> Result<triggers::State> {
        let known =
            self.template(trigger).is_some() || tables::trigger(self.db, trigger)?.is_some();
        if !known {
            return Err(Error::NotFound(format!("trigger {trigger}")));
        }
        let mut fields = BTreeMap::new();
        fields.insert("trigger".to_owned(), Value::Text(trigger.to_owned()));
        self.append_action(SWITCHED_ON, Vec::new(), fields, now, now)?;
        self.triggers(now)?
            .into_iter()
            .find(|s| s.trigger == trigger)
            .ok_or_else(|| Error::NotFound(format!("trigger {trigger}")))
    }

    // -----------------------------------------------------------------------
    // Events

    /// Append one of your actions, or the app's reading, to the observed log. The log
    /// never goes back in time: it is recorded no earlier than the last thing stored.
    fn append_action(
        &self,
        kind: &str,
        entities: Vec<EntityId>,
        fields: BTreeMap<String, Value>,
        at: Time,
        now: Time,
    ) -> Result<Event> {
        let mut fields = fields;
        fields
            .entry("source".to_owned())
            .or_insert_with(|| Value::Text(APP_SOURCE.into()));
        let mut event = Event {
            id: EventId::new(""),
            kind: EventType::new(kind),
            at,
            recorded_at: now,
            entities,
            fields,
            content_key: None,
            supersedes: None,
            deleted: false,
            erased: false,
        };
        if event.id.as_str().is_empty() {
            event.id = EventId::new(format!("app-{}", &digest(&event)[..20]));
        }
        self.append_event(event, now)
    }

    fn append_event(&self, mut event: Event, now: Time) -> Result<Event> {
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
            let at = Time(now.0.max(last));
            event.recorded_at = at;
            match self
                .db
                .append(LogId::Observed, at, &[Row::Event(event.clone())], None)
            {
                Ok(_) => return Ok(event),
                Err(_) if tries < 2 => tries += 1,
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// An event about one situation: it names the situation, is stamped inside its
    /// nudge's window no earlier than the one before, and its id sorts after the one
    /// before.
    fn situation_event(
        &self,
        s: &mut Situation,
        kind: &str,
        fields: BTreeMap<String, Value>,
        source: &str,
        at: Time,
        now: Time,
    ) -> Result<Event> {
        self.situation_version(s, kind, fields, source, None, at, now)
    }

    /// The same, as a later version of `replaces`: a tombstone when `replaces` is given.
    #[allow(clippy::too_many_arguments)]
    fn situation_version(
        &self,
        s: &mut Situation,
        kind: &str,
        mut fields: BTreeMap<String, Value>,
        source: &str,
        replaces: Option<&EventId>,
        at: Time,
        now: Time,
    ) -> Result<Event> {
        let at = nudge::stamp(s, at, s.last_event_at);
        fields.insert("source".to_owned(), Value::Text(source.to_owned()));
        fields.insert("situation".to_owned(), Value::Text(s.id.clone()));
        s.events += 1;
        let event = Event {
            id: EventId::new(format!("{}-{:04}", s.id, s.events)),
            kind: EventType::new(kind),
            at,
            recorded_at: now,
            entities: vec![EntityId::new(&s.id)],
            fields,
            content_key: None,
            supersedes: replaces.cloned(),
            deleted: replaces.is_some(),
            erased: false,
        };
        s.last_event_at = Some(at);
        self.append_event(event, now)
    }
}

/// How a situation ended without a choice of yours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    Dismissed,
    ClosedByItself,
    DatePassed,
    Dropped,
}

impl How {
    fn name(self) -> &'static str {
        match self {
            How::Dismissed => "dismissed",
            How::ClosedByItself => "closed_by_itself",
            How::DatePassed => "date_passed",
            How::Dropped => "dropped",
        }
    }
}

struct Raise<'r> {
    trigger: &'r str,
    text: String,
    choices: &'r [ChoiceTemplateId],
    weights: &'r BTreeMap<String, f64>,
    decide_within: Option<Span>,
    subject: &'r EntityId,
    raised_by: Option<&'r Event>,
    now: Time,
    /// Your labels for the choices, the options that could not be played, and what you
    /// want to predict, when the situation is from your words.
    own: Own,
}

/// What a situation from your own words keeps of them beyond its text (issue #266).
#[derive(Default)]
struct Own {
    said: BTreeMap<ChoiceTemplateId, String>,
    unplayed: Vec<Unplayed>,
    predict: Option<Predict>,
}

/// The weights the runs rank on: those on an outcome that some choice forecasts and a
/// run reads. The others are shown as "not forecast", and never ranked.
fn ranked(world: &World, s: &Situation) -> BTreeMap<String, f64> {
    s.weights
        .iter()
        .filter(|(key, _)| {
            let read = key.rsplit_once('/').is_some_and(|(t, _)| {
                world
                    .schema
                    .questions
                    .get(&kernel::nouns::QuestionTemplateId::new(t))
                    .is_some_and(|q| q.settle.is_some())
            });
            read && s.choices.iter().any(|c| !c.not_forecast.contains(key))
        })
        .map(|(k, w)| (k.clone(), *w))
        .collect()
}

/// Whether a run set is done. Until then, what 4.1 shows is partial shares worked out
/// over every run kept so far, which grows with the runs; nothing here uses partial
/// shares, so they are not asked for.
pub(super) fn played(runner: &Runner<'_>, job: &str) -> Result<bool> {
    Ok(!runner.open()?.iter().any(|(open, _)| open == job))
}

/// A firing already has its situation: one was raised from the same record; one for the
/// same trigger and subject is still open; or one was raised from a later record.
fn covered(all: &[Situation], f: &triggers::Fired) -> bool {
    all.iter()
        .filter(|s| s.trigger == f.trigger && s.subject == f.subject)
        .any(|s| {
            s.raised_by.as_ref() == Some(&f.raised_by.id)
                || s.state.pending()
                || s.raised_by_at.is_some_and(|at| at >= f.raised_by.at)
        })
}

/// Whether a trigger's loop has closed for this subject since `from`, whoever closed it.
fn closed_since(
    t: &Template,
    subject: &EntityId,
    from: Time,
    events: &[Event],
    read_to: Time,
    now: Time,
) -> bool {
    let reading = triggers::read(&t.fires_unless, subject, from, now, events, read_to, now);
    matches!(reading, Reading::Value { .. }) && triggers::open(&reading) == Some(false)
}

/// The one entity your words name, by its id or one of its keys.
fn named(world: &World, words: &str) -> Result<EntityId> {
    let text = format!(" {} ", words.to_lowercase());
    let named: Vec<&EntityId> = world
        .entities
        .values()
        .filter(|e| {
            std::iter::once(e.id.as_str())
                .chain(e.keys.values().map(String::as_str))
                .any(|k| {
                    let k = k.to_lowercase();
                    !k.is_empty()
                        && text
                            .match_indices(&k)
                            .any(|(i, _)| boundary(&text, i) && boundary(&text, i + k.len()))
                })
        })
        .map(|e| &e.id)
        .collect();
    match named.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(Error::Invalid(
            "no one in your world is named in it: say who it is about".into(),
        )),
        many => Err(Error::Invalid(format!(
            "it names {}: say which one it is about",
            many.iter()
                .map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join(" and ")
        ))),
    }
}

/// A title from your own words: the first letter made capital.
fn capital(words: &str) -> String {
    let mut chars = words.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn boundary(text: &str, i: usize) -> bool {
    let before = text[..i].chars().next_back();
    let after = text[i..].chars().next();
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    // At the start of the match look back; at the end look forward.
    edge(before) || edge(after)
}

/// A nudge forecast's Brier score, once scored.
fn brier(ledger: &Ledger, f: &ForecastId) -> Option<f64> {
    let s = ledger.current(f)?;
    if !matches!(s.found, Resolved::Value(_)) {
        return None;
    }
    ledger.score_of(&s.id)?.value.as_number()
}

/// The outcomes of a question template, if it has named ones.
pub(crate) fn outcomes(world: &World, template: &kernel::nouns::QuestionTemplateId) -> Vec<String> {
    match world.schema.questions.get(template).map(|q| &q.answer) {
        Some(AnswerShape::Outcomes(names)) => names.clone(),
        _ => Vec::new(),
    }
}

/// Whether the data folder holds the advisor's tables. One that never held a situation
/// has none, and reading it makes none.
pub fn present(db: &Db) -> Result<bool> {
    tables::present(db)
}

/// A decision by its id, for a screen that only names it. None when it is not here.
pub fn find(db: &Db, id: &str) -> Result<Option<Situation>> {
    if !tables::present(db)? {
        return Ok(None);
    }
    tables::one(db, id)
}

/// The beliefs a choice you passed over cited, with nothing settled against them since.
pub fn untested_beliefs(db: &Db, now: Time) -> Result<Vec<BeliefId>> {
    decide::untested_beliefs(db, now)
}
