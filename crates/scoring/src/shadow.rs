//! The shadow forecaster (§07 "Shadow forecasts", §08 "Forecast"): a forecast opens on
//! a message you send to a modelled entity, or on a dated event a pack declares. Never
//! on the reply, and never on a record a machine sent (issue #128).
//!
//! [`Scoring::open`] is the first of the two hooks of a sync (package 2.1, "per record:
//! commit the forecasts it opens, make it visible, settle what it answers"): it runs
//! before the record is stored. For each question the record opens, and the ledger does
//! not already hold for the same record (issue #53), it
//!
//! 1. fills the question: its due time in working time; its carriers, the sources that
//!    carried a record from the subject in the 90 days before the stimulus; the record
//!    that opened it, and its conversation, which a reply must come in;
//! 2. reads only records dated before the stimulus and stored by now, and the beliefs as
//!    they stood at the stimulus, and asks the [`Predictor`] for a distribution;
//! 3. calibrates it with the map in force for its set-up, so the probability committed
//!    is the one displayed;
//! 4. commits it to the live ledger, or to the backtest ledger when the record is late or
//!    backfilled: its window has closed, a record about the subject dated after it is
//!    already stored, or the answer is already held.

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::{self, Cut, KernelError, LogId, ObserverFor, Row, Store};
use kernel::engine::{self, Forms, Frame, View, World};
use kernel::ledger::{Forecast, ObserverKey, Origin, SetupKey, digest};
use kernel::nouns::{
    Belief, Change, Choice, ChoiceTemplateId, EntityId, Event, EventId, EventType, Inject,
    QuestionTemplateId, SourceId, Span, Time, Value,
};
use kernel::questions::{Distribution, Question};

use crate::calendar::{Calendars, Window};
use crate::calibrate;
use crate::ledger::Ledger;
use crate::observe::{
    Automated, Handles, Lines, MESSAGE, carriers, conversation, is_about, is_from, recipients,
    reply_key, sent_by, sources_of, thread_of,
};
use crate::own::Own;
use crate::wording::Wording;

/// Which records open a question, and the window it is given.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenRule {
    /// The record's type: a message you send, or a dated event a pack declares.
    pub on: EventType,
    /// Only a record whose fields hold these values, such as `is_from_self: true`.
    pub when: BTreeMap<String, Value>,
    /// Only a record seen via one of these sources; empty for any.
    pub via: Vec<String>,
    /// The question template it opens, for each entity of the template's kind the record
    /// is sent to or names.
    pub opens: QuestionTemplateId,
    pub window: Window,
}

/// What a forecast may see: records dated before its stimulus and stored by its commit,
/// and the subject's view as of the stimulus. The stimulus itself is not yet stored.
pub struct Seen<'a> {
    pub stimulus: &'a Event,
    pub history: &'a [Event],
    pub view: &'a View,
}

/// The model a set-up names: a distribution over a question's answer from what the
/// forecast may see.
pub trait Predictor {
    fn predict(
        &self,
        question: &Question,
        frame: &Frame,
        seen: &Seen,
    ) -> Result<Distribution, String>;
}

/// The kernel's engine as the predictor: the world's active behaviours played forward
/// from the frame with the stimulus put on the clock, and the question asked of each
/// run. Everything a run plays follows from the stimulus, so a message it plays that
/// names no thread is put in the stimulus's, and the reply observer reads a run by the
/// same rule as the observed log. A stimulus that names a party besides the subject, such
/// as the reviewer a change waits on, plays that party's own record ([`crate::own`]).
pub struct Engine<'a, 'o> {
    pub world: &'a World,
    pub forms: &'a Forms,
    pub observers: &'a ObserverFor<'o>,
    pub runs: u64,
    pub threads: usize,
}

impl Predictor for Engine<'_, '_> {
    fn predict(
        &self,
        question: &Question,
        frame: &Frame,
        seen: &Seen,
    ) -> Result<Distribution, String> {
        let choice = Choice {
            template: ChoiceTemplateId::new("scoring/stimulus"),
            subject: question.subject.clone(),
            change: Change::Inject(vec![Inject {
                event: seen.stimulus.kind.clone(),
                after: Span(0),
                fields: seen.stimulus.fields.clone(),
            }]),
        };
        // A request that names someone besides the subject plays that party's own
        // record (#131).
        let own = Own::fit(
            self.world,
            &question.subject,
            seen.history,
            Some(seen.stimulus),
            frame.as_of,
        )
        .world(self.world);
        let mut runs = engine::run_set(
            own.as_ref().unwrap_or(self.world),
            self.forms,
            seen.history,
            frame,
            &choice,
            self.runs,
            self.threads,
        )
        .map_err(|e| e.to_string())?;
        if let Some(thread) = thread_of(seen.stimulus) {
            for e in runs.iter_mut().flat_map(|r| &mut r.events) {
                if e.kind.as_str() == MESSAGE && thread_of(e).is_none() {
                    e.fields
                        .insert("thread_id".into(), Value::Text(thread.to_owned()));
                }
            }
        }
        let logs: Vec<_> = runs.iter().map(|r| r.log(seen.history, frame)).collect();
        question
            .ask(self.observers, &logs)
            .map_err(|e| e.to_string())?
            .distribution
            .ok_or_else(|| format!("no run answered {}", question.template))
    }
}

/// One forecast a record opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub forecast: Forecast,
    /// In the live ledger; false for the backtest ledger.
    pub live: bool,
    /// Over the display threshold when committed.
    pub shown: bool,
    /// A calibration map was applied.
    pub calibrated: bool,
}

/// The loop over one world: which records open which questions, whose working hours
/// count, who you are, and what identifies its set-up beyond the schema.
///
/// A forecast is filed under the set-up key [`SetupKey::for_template`] makes from the
/// schema and these three. Change any of them and the forecasts after it start a new
/// track record.
pub struct Scoring<'w> {
    world: &'w World,
    pub(crate) handles: Handles,
    pub rules: Vec<OpenRule>,
    pub calendars: Calendars,
    /// Your own entity, if the world models you. You never open a question about
    /// yourself.
    pub you: Option<EntityId>,
    /// The model the predictor calls, as the gateway's endpoint names it. None while
    /// the predictor calls no model, as the engine playing shipped forms does.
    pub model: Option<String>,
    /// The prompt set the predictor's calls use: the gateway registry's `set_id`, the
    /// digest of every pinned prompt. None while it calls no model.
    pub prompts: Option<String>,
    /// The named observers this loop settles with, each as its supplier declares it:
    /// its version and the event types it reads. A question settled by an observer not
    /// declared here is not forecast, since its key could not follow what the observer
    /// reads.
    pub observer_keys: Vec<ObserverKey>,
    /// Which records a machine sent: they open nothing.
    pub(crate) automated: Automated,
    pub(crate) wording: Wording,
}

impl<'w> Scoring<'w> {
    pub fn new(world: &'w World, rules: Vec<OpenRule>, calendars: Calendars) -> Scoring<'w> {
        Scoring {
            world,
            handles: Handles::of_world(world),
            rules,
            calendars,
            you: None,
            model: None,
            prompts: None,
            observer_keys: vec![reply_key()],
            automated: Automated::default(),
            wording: Wording::default(),
        }
    }

    pub fn world(&self) -> &'w World {
        self.world
    }

    pub fn handles(&self) -> &Handles {
        &self.handles
    }

    /// Read who each handle is from `handles` instead of the world's keys alone, such as
    /// the keys with the identity links laid over them.
    pub fn with_handles(mut self, handles: Handles) -> Scoring<'w> {
        self.handles = handles;
        self
    }

    /// Read which records a machine sent with your overrules per sender (issue #128).
    pub fn with_automated(mut self, automated: Automated) -> Scoring<'w> {
        self.automated = automated;
        self
    }

    /// As first worded. For the property tests only.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(mut self, flaws: &[crate::FirstWording]) -> Scoring<'w> {
        self.wording = Wording::of(flaws);
        self
    }

    /// Commit the forecasts `record` opens, before it is stored. `now` is the time of
    /// the sync; nothing is committed for a question the ledger already holds.
    pub fn open(
        &self,
        store: &dyn Store,
        record: &Event,
        now: Time,
        predictor: &dyn Predictor,
    ) -> Result<Vec<Opened>, KernelError> {
        let cut = Cut { recorded_at: now };
        let events: Vec<Event> = store
            .read(LogId::Observed, &cut)?
            .rows
            .into_iter()
            .filter_map(|r| match r {
                Row::Event(e) => Some(e),
                _ => None,
            })
            .collect();
        let ledger = Ledger::read(store, now)?;
        let observers = self.observers();
        // Each stored record's line back, read once, and only for a stimulus in a thread.
        let mut lines: Option<Lines> = None;
        let mut held: BTreeSet<(QuestionTemplateId, EntityId, EventId)> = BTreeSet::new();
        let mut opened = Vec::new();
        for (rule, subject, stimulus) in self.stimuli(record, &events, &ledger) {
            let template = &self.world.schema.questions[&rule.opens];
            let versions = versions(&stimulus, &events);
            let first = versions.last().unwrap_or(&stimulus.id).clone();
            let key = (template.question.clone(), subject.clone(), first);
            if ledger.holds(&key.0, &key.1, &versions, stimulus.at) || !held.insert(key) {
                continue;
            }
            let s = stimulus.at;
            let due = rule
                .window
                .due(s, template.horizon, &subject, &self.calendars)
                .map_err(KernelError::Invalid)?;
            let carriers = carriers(&events, &subject, s, &self.handles)
                .into_iter()
                .map(SourceId::new)
                .collect();
            let mut question = template.fill(subject.clone(), s, carriers);
            question.due = due;
            question.stimulus = Some(stimulus.id.clone());
            if thread_of(&stimulus).is_some() {
                let lines = lines.get_or_insert_with(|| Lines::of(&events));
                question.conversation = conversation(&stimulus, lines);
            }
            let setup = SetupKey::for_template(
                &self.world.schema,
                &template.question,
                &self.observer_keys,
                self.model.clone(),
                self.prompts.clone(),
            )
            .map_err(KernelError::Invalid)?;
            let digest = setup.digest();
            let frame = Frame {
                as_of: s,
                recorded_at: now,
                horizon: due,
                seed: seed_of(&stimulus, &template.question),
                setup,
            };

            // What it may see: records dated before the stimulus and stored by now, and
            // the beliefs recorded before the stimulus, as they held then.
            let (as_of, beliefs_cut) = if self.wording.latest_view {
                (Time::LATEST, now)
            } else {
                (s, s.plus(Span(-1)))
            };
            let history = engine::history(&events, as_of, now);
            let beliefs: Vec<Belief> = store
                .read(
                    LogId::Beliefs,
                    &Cut {
                        recorded_at: beliefs_cut,
                    },
                )?
                .rows
                .into_iter()
                .filter_map(|r| match r {
                    Row::Belief(b) => Some(b),
                    _ => None,
                })
                .collect();
            let view = engine::view_of(self.world, &subject, as_of, &history, &beliefs)?;
            let seen = Seen {
                stimulus: &stimulus,
                history: &history,
                view: &view,
            };
            let said = predictor
                .predict(&question, &frame, &seen)
                .map_err(KernelError::Engine)?;
            let calibration = calibrate::calibration(&ledger, &digest, now);
            let distribution = match &calibration {
                Some(c) => calibrate::apply(c, &said, &question.answer),
                None => said,
            };
            let shown = calibrate::shows(&calibrate::display(&ledger, &digest, now), &distribution);

            // Late or backfilled: its window has closed, or something about the subject
            // dated after the stimulus is already stored.
            let later = events
                .iter()
                .any(|e| e.at > s && e.id != stimulus.id && is_about(e, &subject, &self.handles));
            let live = now < due && !later;
            let origin = if live {
                Origin::Shadow
            } else {
                Origin::Backtest
            };
            let forecast = Forecast::new(question, frame, distribution, origin, now);
            let (forecast, live) = match api::commit(store, &forecast, &*observers) {
                Ok(()) => (forecast, live),
                // The answer is already stored: the backtest ledger only.
                Err(KernelError::Refused(_)) if live => {
                    let f = Forecast::new(
                        forecast.question,
                        forecast.frame,
                        forecast.distribution,
                        Origin::Backtest,
                        now,
                    );
                    api::commit(store, &f, &*observers)?;
                    (f, false)
                }
                Err(e) => return Err(e),
            };
            opened.push(Opened {
                forecast,
                live,
                shown,
                calibrated: calibration.is_some(),
            });
        }
        Ok(opened)
    }

    /// The questions `record` opens: each rule it matches, for each entity it is sent to
    /// or names, other than you and whoever sent it. A record a machine sent opens none.
    fn stimuli<'r>(
        &'r self,
        record: &Event,
        stored: &[Event],
        ledger: &Ledger,
    ) -> Vec<(&'r OpenRule, EntityId, Event)> {
        let mut out = Vec::new();
        if self.automated.is(record) {
            return out;
        }
        if self.wording.open_on_reply {
            // As first worded: a reply opens the forecast for the message it answers.
            for rule in &self.rules {
                let about = &self.world.schema.questions[&rule.opens].about;
                for subject in self.world.entities.values().filter(|e| e.kind == *about) {
                    if !is_from(record, &subject.id, &self.handles) {
                        continue;
                    }
                    let answered = stored
                        .iter()
                        .filter(|e| {
                            self.matches(rule, e) && self.targets(rule, e).contains(&subject.id)
                        })
                        .filter(|e| {
                            !ledger.holds(&rule.opens, &subject.id, &versions(e, stored), e.at)
                        })
                        .max_by_key(|e| e.at);
                    if let Some(e) = answered {
                        out.push((rule, subject.id.clone(), e.clone()));
                    }
                }
            }
            return out;
        }
        for rule in self.rules.iter().filter(|r| self.matches(r, record)) {
            for subject in self.targets(rule, record) {
                out.push((rule, subject, record.clone()));
            }
        }
        out
    }

    fn matches(&self, rule: &OpenRule, e: &Event) -> bool {
        e.kind == rule.on
            && rule.when.iter().all(|(k, v)| e.fields.get(k) == Some(v))
            && (rule.via.is_empty() || sources_of(e).iter().any(|s| rule.via.contains(s)))
            && self.world.schema.questions.contains_key(&rule.opens)
    }

    /// The entities of the template's kind a record is sent to or names. Never you, and
    /// never whoever sent it: a reply opens nothing.
    fn targets(&self, rule: &OpenRule, e: &Event) -> Vec<EntityId> {
        let Some(template) = self.world.schema.questions.get(&rule.opens) else {
            return Vec::new();
        };
        let mut ids: BTreeSet<EntityId> = e.entities.iter().cloned().collect();
        ids.extend(
            recipients(e)
                .iter()
                .filter_map(|h| self.handles.owner(h))
                .cloned(),
        );
        let sender = sent_by(e, &self.handles);
        ids.into_iter()
            .filter(|id| Some(id) != self.you.as_ref() && Some(id) != sender)
            .filter(|id| {
                self.world
                    .entities
                    .get(id)
                    .is_some_and(|ent| ent.kind == template.about)
            })
            .collect()
    }
}

/// A stimulus's id and the ids of the versions it replaces, newest first, back to its
/// first version: one request whatever route or format it came by, since its id is the
/// hash of its content key (§10), and whatever edits it had at its source. The versions
/// it replaces are followed through `stored`.
fn versions(stimulus: &Event, stored: &[Event]) -> Vec<EventId> {
    let mut out = vec![stimulus.id.clone()];
    let mut replaces = stimulus.supersedes.as_ref();
    while let Some(id) = replaces
        && !out.contains(id)
    {
        out.push(id.clone());
        replaces = stored
            .iter()
            .find(|e| e.id == *id)
            .and_then(|e| e.supersedes.as_ref());
    }
    out
}

/// A frame's seed, from the stimulus and the template, so the same question gives the
/// same runs.
fn seed_of(stimulus: &Event, template: &QuestionTemplateId) -> u64 {
    let hex = digest(&(stimulus.id.as_str(), template.as_str()));
    u64::from_str_radix(&hex[..16], 16).unwrap_or_default()
}
