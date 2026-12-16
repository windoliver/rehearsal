//! The kept-by-date forecast for each person, scored like any other (Builds 6, 7 and
//! 9). Each open item with a date carries a forecast that it will be kept by its date,
//! from its owner's record on dated promises, yours included, shrunk toward everyone's.
//! An item with no date has no forecast and never counts in a kept rate.
//!
//! The forecast's question names this package's rubric, so the judge may settle it. Its
//! observer reads what the item's records showed: done by its date or not, let go,
//! moved, dismissed, or nothing read by the date and the grace.

use std::collections::{BTreeMap, BTreeSet};

use judge::Rubric;
use kernel::api::{
    self, BaselinesFor, KernelError, Observer, ObserverFor, Settled, predicate_observers,
};
use kernel::engine::Frame;
use kernel::ledger::{Forecast, ObserverKey, Origin, SetupKey, digest};
use kernel::nouns::{EntityId, EventId, EventType, QuestionTemplateId, SourceId, Time, Value};
use kernel::questions::{
    AnswerShape, Controller, Distribution, Log, Question, Reading, VoidReason,
};
use scoring::observe::thread_of;
use serde::Serialize;
use store::Db;
use store::rusqlite::{self, Connection, OptionalExtension, params};

use crate::item::{self, Item, Party, ShowsAs, State};
use crate::records::{Record, sent_to, wrote};
use crate::{Commitments, CommitmentsError, GRACE, Result};

/// The question every kept-by-date forecast asks.
pub const TEMPLATE: &str = "commitments/kept-v1";
/// The rubric the judge reads a later record against.
pub const RUBRIC: &str = "commitments/kept";

/// The kept observer's version. Raise it whenever what [`KeptObserver`] reads, or how,
/// changes, or the rubric's version does: the set-up key names it, so the change starts
/// a new track record.
pub const OBSERVER_VERSION: &str = "1";

/// The kept observer as a set-up key names it: its version, and what it reads, the
/// messages that show an item and your actions on it.
pub fn observer_key() -> ObserverKey {
    ObserverKey {
        observer: RUBRIC.into(),
        version: OBSERVER_VERSION.into(),
        reads: [
            crate::records::MESSAGE,
            crate::actions::CONFIRMED,
            crate::actions::DISMISSED,
            crate::actions::CORRECTED,
        ]
        .into_iter()
        .map(EventType::new)
        .collect(),
    }
}

/// The rubric this package writes, version 1.
pub fn rubric() -> Rubric {
    serde_saphyr::from_str(include_str!("../rubrics/kept.yaml"))
        .expect("the kept rubric is well formed")
}

/// A person's record on dated promises: how many were kept by their date, of how many
/// that ended kept, late or broken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct KeptRate {
    pub kept: u32,
    pub of: u32,
}

/// Every person's record as of `at`, by key. Only items with a date count, and not a date
/// read from an ask's text; released, unobserved, dismissed and expired items do not.
pub(crate) fn rates(c: &Connection, at: Time) -> rusqlite::Result<BTreeMap<String, KeptRate>> {
    let ended = item::query(
        c,
        "i.due IS NOT NULL AND i.state IN ('done', 'broken') AND i.ended_at <= ?1",
        &[&at.0],
    )?;
    let mut out: BTreeMap<String, KeptRate> = BTreeMap::new();
    for i in ended.into_iter().filter(|i| !i.due_from_text) {
        let rate = out.entry(i.owner.key()).or_default();
        rate.of += 1;
        rate.kept += u32::from(i.state == State::Done && i.kept == Some(true));
    }
    Ok(out)
}

/// The kept-by-date forecast for a promise of `key`: their kept rate, shrunk toward
/// everyone's by 20 ÷ (20 + their dated promises), so a short record says little.
pub(crate) fn probability(c: &Connection, key: &str, at: Time) -> rusqlite::Result<f64> {
    let all = rates(c, at)?;
    let (k, n) = all
        .values()
        .fold((0u32, 0u32), |(k, n), r| (k + r.kept, n + r.of));
    let anchor = (f64::from(k) + 1.0) / (f64::from(n) + 2.0);
    let own = all.get(key).copied().unwrap_or_default();
    let rate = if own.of == 0 {
        anchor
    } else {
        f64::from(own.kept) / f64::from(own.of)
    };
    Ok(stats::shrink::shrink(rate, anchor, own.of as usize))
}

/// The kept-by-date question of an open item with a date, opened at `opened`. An ask
/// whose date was read from its text has none: you promised nothing.
pub fn question(item: &Item, opened: Time) -> Option<Question> {
    if item.due_from_text {
        return None;
    }
    Some(Question {
        template: QuestionTemplateId::new(TEMPLATE),
        subject: EntityId::new(item.owner.key()),
        opened,
        due: item.due?,
        answer: AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        settle: None,
        observer: Some(RUBRIC.into()),
        void_if: Vec::new(),
        controlled_by: if item.owner.is_you() {
            Controller::You
        } else {
            Controller::Others
        },
        grace: GRACE,
        carriers: vec![SourceId::new(item.source.clone())],
        stimulus: Some(item.record.clone()),
        conversation: Vec::new(),
    })
}

/// The forecast of an item's question: `p` on "yes".
pub fn forecast(question: Question, p: f64, origin: Origin, now: Time) -> Forecast {
    let frame = Frame {
        as_of: question.opened,
        recorded_at: now,
        horizon: question.due,
        seed: 0,
        setup: SetupKey {
            template: question.template.clone(),
            observer: Some(observer_key()),
            behaviours: Vec::new(),
            model: None,
            prompts: None,
        },
    };
    let distribution =
        Distribution::Outcomes([("yes".to_owned(), p), ("no".to_owned(), 1.0 - p)].into());
    Forecast::new(question, frame, distribution, origin, now)
}

/// Reads a kept-by-date question from what the item's records showed.
pub struct KeptObserver<'a> {
    db: &'a Db,
    question: Question,
}

impl<'a> KeptObserver<'a> {
    pub fn for_question(db: &'a Db, q: &Question) -> Option<KeptObserver<'a>> {
        (q.template.as_str() == TEMPLATE && q.settle.is_none()).then(|| KeptObserver {
            db,
            question: q.clone(),
        })
    }

    fn pending(&self, log: &Log) -> Reading {
        if log.now > self.question.due.plus(self.question.grace) {
            Reading::Void(VoidReason::NotObservable)
        } else {
            Reading::NotYet
        }
    }
}

fn item_of(c: &Connection, q: &Question) -> rusqlite::Result<Option<Item>> {
    let id: Option<String> = c
        .query_row(
            "SELECT item FROM commitments_forecasts WHERE question = ?1",
            [digest(q)],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => item::one(c, &id),
        None => Ok(None),
    }
}

impl Observer for KeptObserver<'_> {
    fn read(&self, log: &Log) -> Reading {
        let q = &self.question;
        let found = self.db.read_sql(|c| {
            let Some(item) = item_of(c, q)? else {
                return Ok(None);
            };
            let marks = item::marks(c, &item.id)?;
            let readings: Vec<String> = {
                let mut s = c.prepare("SELECT record FROM commitments_readings WHERE item = ?1")?;
                let rows = s.query_map([&item.id], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mentions: Vec<String> = {
                let mut s = c.prepare("SELECT record FROM commitments_mentions WHERE item = ?1")?;
                let rows = s.query_map([&item.id], |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            Ok(Some((item, marks, readings, mentions)))
        });
        let Ok(Some((item, marks, readings, mentions))) = found else {
            return self.pending(log);
        };
        let held: BTreeSet<&EventId> = log.events.iter().map(|e| &e.id).collect();
        let shown = marks
            .iter()
            .filter(|m| m.at <= log.now && m.record.as_ref().is_some_and(|r| held.contains(r)));
        for m in shown {
            match m.kind.as_str() {
                "dismissed" => {
                    return Reading::Void(VoidReason::Condition(crate::actions::DISMISSED.into()));
                }
                "moved" | "corrected" if m.at >= q.opened => {
                    let owner_changed = item.owner.key() != q.subject.as_str();
                    if m.due.is_some_and(|d| d != q.due) || owner_changed {
                        return Reading::Void(VoidReason::Condition(format!(
                            "commitments/{}",
                            m.kind
                        )));
                    }
                }
                "done" => {
                    let kept = m.at <= q.due;
                    return Reading::Value {
                        value: Value::Text(if kept { "yes" } else { "no" }.into()),
                        cites: m.record.iter().cloned().collect(),
                    };
                }
                "released" => {
                    return Reading::Void(VoidReason::Condition("commitments/released".into()));
                }
                _ => {}
            }
        }
        if log.now > q.due && log.read_to >= q.due {
            // Nothing showed it done by its date. "No" only once every later record up
            // to the date was read; a record no one could read leaves it open.
            let all_read = log
                .events
                .iter()
                .filter(|e| e.at > item.found_at && e.at <= q.due && e.kind.as_str() == "message")
                .filter(|e| !mentions.iter().any(|m| m == e.id.as_str()))
                .filter(|e| match &item.thread {
                    Some(t) => thread_of(e) == Some(t.as_str()),
                    None => {
                        let r = Record::of(0, (*e).clone());
                        (wrote(&r, &item.owner) && sent_to(&r, &item.to))
                            || (wrote(&r, &item.to) && sent_to(&r, &item.owner))
                    }
                })
                .all(|e| {
                    readings.iter().any(|r| r == e.id.as_str())
                        || (item.shows_as == ShowsAs::Reply
                            && !wrote(&Record::of(0, e.clone()), &item.owner))
                });
            if all_read {
                return Reading::Value {
                    value: Value::Text("no".into()),
                    cites: Vec::new(),
                };
            }
        }
        self.pending(log)
    }
}

/// What can settle a question in a data folder that holds kept-by-date forecasts: the
/// kernel's predicate observer, else the kept observer.
pub fn observers(db: &Db) -> Box<ObserverFor<'_>> {
    let kernel = predicate_observers();
    Box::new(move |q: &Question| {
        kernel(q)
            .or_else(|| KeptObserver::for_question(db, q).map(|o| Box::new(o) as Box<dyn Observer>))
    })
}

/// What committing did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Committed {
    pub live: usize,
    /// Committed as backtests: their answer was already in the log.
    pub backtest: usize,
}

impl Commitments<'_> {
    /// A person's record on dated promises as of `at`.
    pub fn kept_rate(&self, key: &str, at: Time) -> Result<KeptRate> {
        Ok(self
            .db
            .read_sql(|c| rates(c, at))?
            .get(key)
            .copied()
            .unwrap_or_default())
    }

    /// Commit the kept-by-date forecast of every open item with a date that has none
    /// for its current owner and date. A forecast whose answer is already in the log is
    /// committed as a backtest.
    pub fn commit(&self, observers: &ObserverFor, now: Time) -> Result<Committed> {
        let open = self
            .db
            .read_sql(|c| item::query(c, "i.state = 'open' AND i.due IS NOT NULL", &[]))?;
        let mut done = Committed::default();
        for item in open {
            // Current: a forecast of the question as the item stands now.
            let held: bool = self.db.read_sql(|c| {
                let mut s = c.prepare(
                    "SELECT question, committed_at FROM commitments_forecasts WHERE item = ?1",
                )?;
                let rows = s
                    .query_map([&item.id], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows.iter().any(|(d, t)| {
                    question(&item, Time(*t).max(item.found_at)).is_some_and(|q| digest(&q) == *d)
                }))
            })?;
            if held {
                continue;
            }
            let Some(q) = question(&item, now.max(item.found_at)) else {
                continue;
            };
            let p = match item.p_kept {
                Some(p) => p,
                None => self
                    .db
                    .read_sql(|c| probability(c, &item.owner.key(), now))?,
            };
            let key = digest(&q);
            let inserted = self.db.write_sql(|tx| {
                tx.execute(
                    "INSERT OR IGNORE INTO commitments_forecasts (forecast, question, item, committed_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![format!("pending-{key}"), key, item.id, now.0],
                )
            })?;
            if inserted == 0 {
                continue;
            }
            let mut f = forecast(q.clone(), p, Origin::Commitment, now);
            let mut outcome = api::commit(self.db, &f, observers);
            if let Err(KernelError::Refused(_)) = outcome {
                f = forecast(q, p, Origin::Backtest, now);
                outcome = api::commit(self.db, &f, observers);
                done.backtest += usize::from(outcome.is_ok());
            } else {
                done.live += usize::from(outcome.is_ok());
            }
            self.db.write_sql(|tx| match &outcome {
                Ok(()) => tx.execute(
                    "UPDATE commitments_forecasts SET forecast = ?2 WHERE question = ?1",
                    params![key, f.id.as_str()],
                ),
                Err(_) => tx.execute(
                    "DELETE FROM commitments_forecasts WHERE question = ?1",
                    [&key],
                ),
            })?;
            outcome.map_err(|e| CommitmentsError::Kernel(e.to_string()))?;
        }
        Ok(done)
    }

    /// Settle every forecast in the ledger as of `now` with the kernel's verbs and
    /// `observers`, and score each against the three baselines of package 2.2.
    pub fn settle(&self, observers: &ObserverFor, now: Time) -> Result<Settled> {
        let ledger = scoring::ledger::Ledger::read(self.db, now)?;
        let baselines: &BaselinesFor = &|f: &Forecast| scoring::baselines::three(&ledger, f);
        api::settle(self.db, now, observers, baselines)
            .map_err(|e| CommitmentsError::Kernel(e.to_string()))
    }
}

impl Party {
    /// The entity id a forecast about this party is asked of.
    pub fn subject(&self) -> EntityId {
        EntityId::new(self.key())
    }
}
