//! The observed log and the ledger, read from the store once and then kept up row by row
//! (issue #151). A mailbox opens thousands of forecasts. Reading both logs again for each
//! record, and the whole observed log for each forecast, would make an import take hours.
//!
//! [`Logs`] finds a forecast's evidence by whom a record is about and when, and knows
//! which forecasts a new record, a source read further or a joined thread can change. What
//! settles is still the kernel's `settle`, over the records that question reads, so the
//! rows are the ones it writes over the whole log.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Included};
use std::ops::RangeBounds;

use kernel::api::{Appended, Cursor, Cut, LogId, Row, Rows, Store, StoreError};
use kernel::ledger::Forecast;
use kernel::nouns::{EntityId, Event, EventId, SourceId, Span, Time};
use kernel::questions::{Predicate, Question};

use crate::ledger::Ledger;
use crate::observe::{Handles, Lines, about, thread_of};

/// Both logs, as stored by `now`. Whoever holds one tells it every row the store takes,
/// or reads a new one.
pub struct Logs {
    pub(crate) now: Time,
    pub(crate) ledger: Ledger,
    /// Every observed event, in the order stored, whatever replaced it since.
    pub(crate) events: Vec<Event>,
    marks: BTreeMap<SourceId, Time>,
    at: BTreeMap<EventId, usize>,
    /// The later versions of each record, and its tombstone.
    replaced_by: BTreeMap<EventId, Vec<usize>>,
    /// The events about each entity, by time.
    about: BTreeMap<EntityId, BTreeSet<(Time, usize)>>,
    /// Every stored record's line back.
    pub(crate) known: Lines,
    /// The lines back of the records that stand: neither replaced nor deleted, and dated
    /// by now. These are the ones a question settles by.
    pub(crate) standing: Lines,
    /// Every thread a stored record names.
    threads: BTreeSet<String>,
    /// The ledger's forecasts about each entity, and all of them by due time.
    subjects: BTreeMap<EntityId, Vec<usize>>,
    dues: BTreeSet<(Time, usize)>,
    unsettled: Unsettled,
}

/// What has changed since the forecasts were last settled.
struct Unsettled {
    /// Every forecast has to be read again: none has been yet, or two lines joined.
    all: bool,
    /// Forecasts opened since.
    opened: BTreeSet<usize>,
    /// Events no settle has read: stored since, or dated after what the last could read.
    events: BTreeSet<(Time, usize)>,
    /// How far the last settle read, and each source's mark as it read it.
    to: Time,
    marks: BTreeMap<SourceId, Time>,
}

impl Logs {
    /// Both logs as the store holds them at `now`, with nothing settled yet.
    pub fn read(store: &dyn Store, now: Time, handles: &Handles) -> Result<Logs, StoreError> {
        let cut = Cut { recorded_at: now };
        let observed = store.read(LogId::Observed, &cut)?;
        let mut logs = Logs {
            now,
            ledger: Ledger::default(),
            events: Vec::with_capacity(observed.rows.len()),
            marks: observed.watermarks,
            at: BTreeMap::new(),
            replaced_by: BTreeMap::new(),
            about: BTreeMap::new(),
            known: Lines::default(),
            standing: Lines::default(),
            threads: BTreeSet::new(),
            subjects: BTreeMap::new(),
            dues: BTreeSet::new(),
            unsettled: Unsettled {
                all: true,
                opened: BTreeSet::new(),
                events: BTreeSet::new(),
                to: Time::EARLIEST,
                marks: BTreeMap::new(),
            },
        };
        logs.stored(observed.rows, None, handles);
        for row in store.read(LogId::Ledger, &cut)?.rows {
            logs.wrote(row);
        }
        Ok(logs)
    }

    /// When the logs were read.
    pub fn now(&self) -> Time {
        self.now
    }

    /// The ledger as it stands.
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// The store took these observed events, and this cursor with them.
    pub fn stored(
        &mut self,
        rows: impl IntoIterator<Item = Row>,
        cursor: Option<&Cursor>,
        handles: &Handles,
    ) {
        for row in rows {
            if let Row::Event(e) = row {
                self.store(e, handles);
            }
        }
        if let Some(c) = cursor {
            self.marks.insert(c.source.clone(), c.watermark);
        }
    }

    fn store(&mut self, e: Event, handles: &Handles) {
        let i = self.events.len();
        if e.at <= self.now {
            self.join(&e);
        }
        self.known.extend(Lines::steps(&e));
        self.threads.extend(thread_of(&e).map(str::to_owned));
        for who in about(&e, handles) {
            self.about.entry(who).or_default().insert((e.at, i));
        }
        if let Some(old) = &e.supersedes {
            self.replaced_by.entry(old.clone()).or_default().push(i);
        }
        self.at.entry(e.id.clone()).or_insert(i);
        self.unsettled.events.insert((e.at, i));
        self.events.push(e);
    }

    /// Put a record's line back among those that stand, in place of the one it replaces.
    /// A line that changes under a thread some record already names can bring a stored
    /// reply into a conversation or take it out, whoever it is about.
    fn join(&mut self, e: &Event) {
        let was = e
            .supersedes
            .as_ref()
            .and_then(|old| self.event(old))
            .filter(|old| !old.deleted && old.at <= self.now && !self.replaced(&old.id));
        let before = was.map(Lines::steps).unwrap_or_default();
        let after = if e.deleted || self.replaced(&e.id) {
            BTreeSet::new()
        } else {
            Lines::steps(e)
        };
        if before == after {
            return;
        }
        let named = before
            .iter()
            .chain(&after)
            .any(|(id, _)| self.threads.contains(id));
        self.unsettled.all |= named;
        self.standing.remove(before);
        self.standing.extend(after);
    }

    /// A later version or a tombstone dated by now is stored.
    fn replaced(&self, id: &EventId) -> bool {
        self.replaced_by
            .get(id)
            .is_some_and(|by| by.iter().any(|&i| self.events[i].at <= self.now))
    }

    /// The store took this ledger row.
    pub(crate) fn wrote(&mut self, row: Row) {
        if let Row::Forecast(f) = &row {
            let i = self.ledger.forecasts().len();
            let q = &f.question;
            self.subjects.entry(q.subject.clone()).or_default().push(i);
            self.dues.insert((q.due, i));
            self.unsettled.opened.insert(i);
        }
        self.ledger.push(row);
    }

    /// A stored event by its id.
    pub(crate) fn event(&self, id: &EventId) -> Option<&Event> {
        self.at.get(id).map(|&i| &self.events[i])
    }

    fn indexes(&self, who: &EntityId, when: impl RangeBounds<Time>) -> impl Iterator<Item = usize> {
        let from = when.start_bound().map(|&t| (t, 0));
        let from = match from {
            Excluded((t, _)) => Excluded((t, usize::MAX)),
            other => other,
        };
        let to = when.end_bound().map(|&t| (t, usize::MAX));
        let to = match to {
            Excluded((t, _)) => Excluded((t, 0)),
            other => other,
        };
        self.about
            .get(who)
            .into_iter()
            .flat_map(move |events| events.range((from, to)).map(|&(_, i)| i))
    }

    /// The stored events about `who` dated in `when`, every version of each, by time.
    pub(crate) fn about(
        &self,
        who: &EntityId,
        when: impl RangeBounds<Time>,
    ) -> impl Iterator<Item = &Event> {
        self.indexes(who, when).map(|i| &self.events[i])
    }

    /// These events with the later versions of each, in the order stored.
    fn versions(&self, found: impl IntoIterator<Item = usize>) -> Vec<&Event> {
        let mut all = BTreeSet::new();
        for i in found {
            all.insert(i);
            all.extend(
                self.replaced_by
                    .get(&self.events[i].id)
                    .into_iter()
                    .flatten(),
            );
        }
        all.into_iter().map(|i| &self.events[i]).collect()
    }

    /// The stored events about any of `near` dated before `before` that `keep` holds for,
    /// with the later versions of each.
    pub(crate) fn history(
        &self,
        near: &BTreeSet<EntityId>,
        before: Time,
        keep: impl Fn(&Event) -> bool,
    ) -> Vec<&Event> {
        let found: BTreeSet<usize> = near
            .iter()
            .flat_map(|who| self.indexes(who, ..before))
            .filter(|&i| keep(&self.events[i]))
            .collect();
        self.versions(found)
    }

    /// What can settle `q`, among the records dated by `to`: the events about its subject
    /// in its window, with the later versions of each, and the record that opened it.
    fn evidence(&self, q: &Question, to: Time) -> Vec<&Event> {
        let to = to.min(q.due);
        let mut found: Vec<usize> = match q.settle {
            // The latest value there is, however old.
            Some(Predicate::Latest { .. }) => self.indexes(&q.subject, ..=to).collect(),
            _ if to <= q.opened => Vec::new(),
            _ => self
                .indexes(&q.subject, (Excluded(q.opened), Included(to)))
                .collect(),
        };
        found.extend(q.stimulus.as_ref().and_then(|id| self.at.get(id)));
        self.versions(found)
    }

    /// The forecasts a settle that reads to `to` has to read again, in the order the
    /// kernel settles them. They count as settled from here: after an error, read the
    /// logs again.
    pub(crate) fn changed(&mut self, to: Time, handles: &Handles) -> Vec<usize> {
        let dated = to.min(self.now);
        let later = self.unsettled.events.split_off(&(dated, usize::MAX));
        let events = std::mem::replace(&mut self.unsettled.events, later);
        let mut found = std::mem::take(&mut self.unsettled.opened);
        // A forecast settles for want of an answer as its sources are read past its due
        // time, and is void once its grace ends.
        let mut due = |from: Time, to: Time| {
            if from < to {
                let passed = (Excluded((from, usize::MAX)), Included((to, usize::MAX)));
                found.extend(self.dues.range(passed).map(|&(_, i)| i));
            }
        };
        due(self.unsettled.to, dated);
        self.unsettled.to = dated;
        let marks = self.clamped(to);
        for (source, &mark) in &marks {
            let was = self.unsettled.marks.get(source).copied();
            due(was.unwrap_or(Time::EARLIEST), mark);
        }
        self.unsettled.marks = marks;
        if std::mem::take(&mut self.unsettled.all) {
            found = (0..self.ledger.forecasts().len()).collect();
        } else {
            for (_, i) in events {
                self.touched(i, handles, &mut found);
            }
        }
        let mut found: Vec<usize> = found.into_iter().collect();
        found.sort_by(|&a, &b| self.forecast(a).id.cmp(&self.forecast(b).id));
        found
    }

    /// The forecasts an event is evidence for, or was before this version of it.
    fn touched(&self, i: usize, handles: &Handles, found: &mut BTreeSet<usize>) {
        let e = &self.events[i];
        let old = e.supersedes.as_ref().and_then(|id| self.event(id));
        for e in [Some(e), old].into_iter().flatten() {
            for who in about(e, handles) {
                for &f in self.subjects.get(&who).into_iter().flatten() {
                    let q = &self.forecast(f).question;
                    let since =
                        matches!(q.settle, Some(Predicate::Latest { .. })) || q.opened < e.at;
                    if (since && e.at <= q.due) || q.stimulus.as_ref() == Some(&e.id) {
                        found.insert(f);
                    }
                }
            }
        }
    }

    pub(crate) fn forecast(&self, i: usize) -> &Forecast {
        &self.ledger.forecasts()[i]
    }

    /// How far each source has been read, no further than `to`.
    fn clamped(&self, to: Time) -> BTreeMap<SourceId, Time> {
        self.marks
            .iter()
            .map(|(s, &mark)| (s.clone(), mark.min(to)))
            .collect()
    }

    /// The store as the kernel needs it to settle or commit one question: the records that
    /// can answer it, read to `to`, and `ledger`'s rows. Appends go to the store.
    pub(crate) fn one<'s>(
        &self,
        store: &'s dyn Store,
        q: &Question,
        to: Time,
        ledger: Vec<Row>,
    ) -> One<'s> {
        let events = self.evidence(q, to).into_iter().cloned();
        One {
            store,
            observed: Rows {
                rows: events.map(Row::Event).collect(),
                watermarks: self.clamped(to),
            },
            ledger: Rows {
                rows: ledger,
                watermarks: BTreeMap::new(),
            },
            wrote: RefCell::default(),
        }
    }
}

/// The last moment of which everything is stored, when the earliest record still to store
/// is dated `coming`.
pub(crate) fn read_to(coming: Option<Time>) -> Time {
    coming.map_or(Time::LATEST, |t| t.plus(Span(-1)))
}

/// One question's part of the store.
pub(crate) struct One<'s> {
    store: &'s dyn Store,
    observed: Rows,
    ledger: Rows,
    wrote: RefCell<Vec<Row>>,
}

impl Store for One<'_> {
    fn read(&self, log: LogId, cut: &Cut) -> Result<Rows, StoreError> {
        match log {
            LogId::Observed => Ok(self.observed.clone()),
            LogId::Ledger => Ok(self.ledger.clone()),
            _ => self.store.read(log, cut),
        }
    }

    fn append(
        &self,
        log: LogId,
        at: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<Appended, StoreError> {
        let done = self.store.append(log, at, rows, cursor)?;
        self.wrote.borrow_mut().extend_from_slice(rows);
        Ok(done)
    }
}

impl One<'_> {
    /// Tell `logs` what was written.
    pub(crate) fn tell(self, logs: &mut Logs) {
        for row in self.wrote.into_inner() {
            logs.wrote(row);
        }
    }
}
