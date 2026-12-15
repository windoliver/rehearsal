//! Hand-offs share a short, fixed window per running server. Start the clock on the
//! first page so even a continuous import gives Today a turn. Only the scheduled
//! read-asks job opens the model gateway.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

use advisor::situations::asks::PERSON;
use ingest::handoff::Page;
use ingest::{HandedIn, Outcome, Senders};
use kernel::nouns::{EntityId, Event};
use scoring::observe::{Handles, MESSAGE, handle, sent_by};
use tokio::time::Instant;

use crate::{Shared, wire};

const WINDOW: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Handoffs(Mutex<Batch>);

#[derive(Default)]
struct Batch {
    records: usize,
    due: Option<Instant>,
}

impl Handoffs {
    fn batch(&self) -> std::sync::MutexGuard<'_, Batch> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(crate) fn pending(&self) -> usize {
        self.batch().records
    }

    /// Only the page opening a window needs to start a timer.
    fn add(&self, records: usize, now: Instant) -> Option<Instant> {
        let mut batch = self.batch();
        batch.records += records;
        if batch.due.is_some() {
            return None;
        }
        batch.due = Some(now + WINDOW);
        batch.due
    }

    /// Keep the count visible until the pass finishes. A page arriving while the
    /// advisor reads can start its own window without losing its count.
    pub(super) fn begin(&self) -> usize {
        let mut batch = self.batch();
        batch.due = None;
        batch.records
    }

    pub(super) fn finish(&self, records: usize) {
        self.batch().records -= records;
    }
}

/// The receipt is in page order. Check only fresh incoming messages, using the
/// same people and sender overrides as the rule. A replay has no work to queue.
pub(crate) fn handed_in(shared: &Shared, page: &Page, done: &HandedIn) -> usize {
    let mut incoming = page
        .records
        .iter()
        .zip(&done.stored)
        .filter_map(|(r, stored)| {
            (matches!(stored.outcome, Outcome::Added | Outcome::Version)
                && r["type"] == MESSAGE
                && r["is_from_self"] != true)
                .then_some(r)
        })
        .peekable();
    if incoming.peek().is_none() {
        return 0;
    }
    let Ok(world) = wire::world(shared.db()) else {
        return 0;
    };
    let handles = Handles::of_world(&world);
    let overrides = Senders::open(shared.db())
        .and_then(|s| s.overrules())
        .unwrap_or_default();
    let records = incoming
        .filter(|r| {
            let Some(sender) = r["sender_id"].as_str() else {
                return false;
            };
            let machine = overrides.get(&handle(sender)).copied().unwrap_or_else(|| {
                r["automated"] == true || sources::files::automated::by_address(sender).is_some()
            });
            !machine
                && handles
                    .owner(sender)
                    .and_then(|id| world.entities.get(id))
                    .is_some_and(|e| e.kind.as_str() == PERSON)
        })
        .count();
    wait(shared, records);
    records
}

/// Records usually come first, and you add people from them. What someone wrote before
/// you added them waits for the same window as a new page.
pub(crate) fn people_added(shared: &Shared, added: &BTreeSet<EntityId>, stored: &[Event]) {
    let (Ok(world), Ok(automated)) = (
        wire::world(shared.db()),
        commitments::records::automated(shared.db()),
    ) else {
        return;
    };
    let handles = Handles::of_world(&world);
    let now = shared.now();
    let theirs = |e: &&Event| {
        e.kind.as_str() == MESSAGE
            // The pass does not read an older one for an ask (#235).
            && now < e.at.plus(commitments::REVIEW_AFTER)
            && !automated.is(e)
            && sent_by(e, &handles).is_some_and(|id| added.contains(id))
    };
    wait(shared, stored.iter().filter(theirs).count());
}

fn wait(shared: &Shared, records: usize) {
    if records == 0 {
        return;
    }
    if let Some(due) = shared.handoffs().add(records, Instant::now()) {
        tokio::spawn(read(shared.clone(), due));
    }
}

async fn read(shared: Shared, due: Instant) {
    tokio::select! {
        _ = shared.stopping() => return,
        _ = tokio::time::sleep_until(due) => {}
    }
    if shared.handoffs().batch().due != Some(due) {
        return;
    }
    let worker = shared.clone();
    let result = tokio::task::spawn_blocking(move || run(&worker, due)).await;
    if !matches!(result, Ok(Ok(()))) {
        // If setup failed before the pass began, let the next page try again.
        let mut batch = shared.handoffs().batch();
        if batch.due == Some(due) {
            batch.due = None;
        }
        shared.events().publish(
            "error",
            serde_json::json!({"error": "Could not check handed-in records. Try Sync now."}),
        );
    }
}

fn run(shared: &Shared, due: Instant) -> Result<(), axum::response::Response> {
    let raised = super::with_advisor(shared, |a| {
        // A manual pass may have taken this batch while we waited for the lock.
        if shared.handoffs().batch().due != Some(due) {
            return Ok(false);
        }
        Ok(!super::pass(shared, a)?.raised.is_empty())
    })?;
    if raised {
        let jobs = super::raised_jobs(shared)?;
        if !jobs.is_empty() {
            super::play(shared, jobs);
        }
    }
    Ok(())
}

#[test]
fn later_pages_do_not_move_the_deadline_or_get_cleared_by_an_earlier_pass() {
    let queue = Handoffs::default();
    let first = Instant::now();
    let due = queue.add(1, first).unwrap();
    assert_eq!(due, first + WINDOW);
    assert_eq!(queue.add(2, first + WINDOW / 2), None);
    assert_eq!(queue.batch().due, Some(due));
    let reading = queue.begin();
    assert_eq!(reading, 3);
    assert_eq!(queue.pending(), 3);
    let next = queue.add(1, due).unwrap();
    queue.finish(reading);
    assert_eq!(queue.pending(), 1);
    assert_eq!(queue.batch().due, Some(next));
}
