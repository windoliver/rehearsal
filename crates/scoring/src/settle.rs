//! Settling (§07 step 4; §08 "Forecast", "Settling silence", "Grace", "Late evidence"):
//! the kernel's `settle` with this crate's observers and the three baselines.
//!
//! A question settles by the kernel's predicate or by the reply observer. Silence counts
//! only once every carrier is read past the due time; after the grace it is void, "not
//! observable". Late evidence adds a correction row, and the first row stays. A forecast
//! void as not taken, its choice taken back, is never settled again. Only the observed
//! log and the ledger are read.

use std::cell::RefCell;
use std::collections::BTreeMap;

use kernel::api::{self, KernelError, LogId, Observer, ObserverFor, Row, Settled, Store};
use kernel::ledger::{Correction, Forecast, Resolution, Resolved, SettledBy, digest};
use kernel::nouns::{ForecastId, Time};
use kernel::questions::{Log, Question, Reading, VoidReason};

use crate::baselines;
use crate::ledger::Settlement;
use crate::logs::{Logs, read_to};
use crate::observe::{Lines, REPLY, REPLY_VERSION, ReplyObserver};
use crate::shadow::Scoring;

/// As first worded, `[Settle]`: silence settles when the window closes, whatever has
/// been read.
struct NoWatermark<'a>(Box<dyn Observer + 'a>);

impl Observer for NoWatermark<'_> {
    fn read(&self, log: &Log) -> Reading {
        self.0.read(&Log {
            read_to: log.read_to.max(log.now),
            ..log.clone()
        })
    }
}

/// As first worded, `[Settle]`: once a question has a row, nothing changes it.
struct Unchanged;

impl Observer for Unchanged {
    fn read(&self, _: &Log) -> Reading {
        Reading::NotYet
    }
}

/// A question a read in progress can still answer is not past observing, however long ago
/// its grace ended.
struct StillReading<'a>(Box<dyn Observer + 'a>);

impl Observer for StillReading<'_> {
    fn read(&self, log: &Log) -> Reading {
        match self.0.read(log) {
            Reading::Void(VoidReason::NotObservable) => Reading::NotYet,
            found => found,
        }
    }
}

/// The kernel corrects changed values. For an unchanged answer, compare the citation
/// from that very same reading, ordered by (source time, event id) by ReplyObserver.
/// A different first reply replaces the evidence only, with no new score.
struct CheckReply<'a> {
    observer: Box<dyn Observer + 'a>,
    previous: &'a Settlement,
    revisions: &'a RefCell<BTreeMap<ForecastId, Row>>,
}

impl Observer for CheckReply<'_> {
    fn read(&self, log: &Log) -> Reading {
        let reading = self.observer.read(log);
        let row = self.previous;
        if let Reading::Value { value, cites } = &reading
            && !cites.is_empty()
            && row.cites != *cites
            && matches!(&row.found, Resolved::Value(v) if v == value)
        {
            let mut c = Correction {
                id: String::new(),
                forecast: row.forecast.clone(),
                replaces: row.id.clone(),
                found: row.found.clone(),
                by: row.by.clone(),
                cites: cites.clone(),
                as_of: log.now,
                recorded_at: log.now,
            };
            c.id = digest(&c);
            self.revisions
                .borrow_mut()
                .insert(c.forecast.clone(), Row::Correction(c));
        }
        reading
    }
}

impl<'w> Scoring<'w> {
    /// What can settle a question: the reply observer for a template that names it, the
    /// kernel's predicate observer for one with a predicate.
    pub fn observers(&self) -> Box<ObserverFor<'_>> {
        self.observers_by(None, REPLY_VERSION)
    }

    /// The same, for a log that is a part of the whole: `lines` are the whole log's.
    /// `version` is the reply observer's, as the forecast's set-up key names it.
    pub(crate) fn observers_by<'a>(
        &'a self,
        lines: Option<&'a Lines>,
        version: &str,
    ) -> Box<ObserverFor<'a>> {
        let no_watermark = self.wording.no_watermark;
        let handles = &self.handles;
        let automated = (version != "1").then_some(&self.automated);
        Box::new(move |q: &Question| {
            let found: Box<dyn Observer + '_> = match (&q.settle, q.observer.as_deref()) {
                (None, Some(REPLY)) => Box::new(ReplyObserver {
                    lines,
                    ..ReplyObserver::for_question(q, handles, automated)
                }),
                _ => Box::new(q.predicate_observer()?),
            };
            Some(if no_watermark {
                Box::new(NoWatermark(found))
            } else {
                found
            })
        })
    }

    /// Score new answers and changes of value against the three baselines. A change
    /// of first reply alone counts as a correction but does not score again.
    pub fn settle(&self, store: &dyn Store, now: Time) -> Result<Settled, KernelError> {
        let mut logs = Logs::read(store, now, &self.handles)?;
        self.settle_from(store, &mut logs, None)
    }

    /// [`Scoring::settle`] over logs already read, for the forecasts that can have changed
    /// since the last time. `coming` is the source time of the earliest record the read
    /// in progress has yet to store, if it has one. After an error, read the logs again.
    pub fn settle_from(
        &self,
        store: &dyn Store,
        logs: &mut Logs,
        coming: Option<Time>,
    ) -> Result<Settled, KernelError> {
        let to = read_to(coming);
        let now = logs.now();
        let mut done = Settled::default();
        let revisions = RefCell::new(BTreeMap::new());
        for i in logs.changed(to, &self.handles) {
            let one = {
                let f = logs.forecast(i);
                if logs.ledger().taken_back(&f.id) {
                    continue;
                }
                let current = logs.ledger().current(&f.id);
                let by_reply =
                    |s: &Settlement| matches!(&s.by, SettledBy::Observer(n) if n == REPLY);
                let mut ledger = vec![Row::Forecast(f.clone())];
                ledger.extend(current.map(standing));
                let one = logs.one(store, &f.question, to, ledger);
                let version = f.frame.setup.observer.as_ref();
                let version = version.map_or(REPLY_VERSION, |o| o.version.as_str());
                let found = self.observers_by(Some(&logs.standing), version);
                let observers = |q: &Question| -> Option<Box<dyn Observer + '_>> {
                    let observer = found(q)?;
                    let observer = if q.due > to {
                        Box::new(StillReading(observer))
                    } else {
                        observer
                    };
                    Some(match current {
                        Some(_) if self.wording.no_correction => Box::new(Unchanged),
                        Some(row) if by_reply(row) => Box::new(CheckReply {
                            observer,
                            previous: row,
                            revisions: &revisions,
                        }),
                        _ => observer,
                    })
                };
                let baselines = |f: &Forecast| baselines::three(logs.ledger(), f);
                let one_done = api::settle(&one, now, &observers, &baselines)?;
                done.resolved += one_done.resolved;
                done.voided += one_done.voided;
                done.corrected += one_done.corrected;
                done.scored += one_done.scored;
                done.open += one_done.open;
                one
            };
            one.tell(logs);
        }
        let rows: Vec<_> = revisions.into_inner().into_values().collect();
        if !rows.is_empty() {
            store.append(LogId::Ledger, now, &rows, None)?;
            done.corrected += rows.len();
            for row in rows {
                logs.wrote(row);
            }
        }
        Ok(done)
    }
}

/// The row that stands, as the kernel reads it to settle again: its id and what it found.
fn standing(row: &Settlement) -> Row {
    Row::Resolution(Resolution {
        id: row.id.clone(),
        forecast: row.forecast.clone(),
        found: row.found.clone(),
        by: row.by.clone(),
        cites: row.cites.clone(),
        as_of: row.recorded_at,
        recorded_at: row.recorded_at,
    })
}
