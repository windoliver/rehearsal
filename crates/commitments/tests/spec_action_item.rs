//! `[ActionItem]` on the real store: the properties of `spec/tla/ActionItem.tla`,
//! searched by the harness of package 0.3 over a real data folder. Each fails with its
//! first-wording switch on and passes with all of them off.
//!
//! The one promise: Maya will send you the budget sheet by the first date. A step of the
//! model's clock is 3 days, so its grace of one step is the 3 days of the rule. The
//! source has its first 50 items answered, so the promise shows as open. Every record is
//! a message in one thread. The model's extraction and the judge are stand-ins that read
//! only which record they were given: a mention states the first date, the
//! renegotiation the second, and the judge reads the done record as done and the release
//! as released. No source is read past any date, so an item no record closes ends
//! unobserved, as the model's does.

mod support;

use std::cell::Cell;

use commitments::extract::{Extraction, Extractor, Failed, Listed, NoPeople};
use commitments::records::Record;
use commitments::{Commitments, FirstWording, Found, Reader, State};
use judge::{Rubric, Verdict};
use kernel::nouns::{Event, Time};
use scoring::calendar::WorkingHours;
use spec::action_item::{Config, ItemState, Observation, Property, System, check};
use support::*;

const THREAD: &str = "budget-sheet";

/// The time of a step of the model's clock: 3 days a step from a Monday at midnight.
fn step_time(step: u32) -> Time {
    t("2026-01-05T00:00:00Z").plus(days(3 * i64::from(step)))
}

/// A date of the model as the model of extraction states it: the day of that step.
fn day(step: u32) -> String {
    step_time(step).to_string()[..10].to_owned()
}

/// Lists what each record states, by its id.
struct Script {
    d1: String,
    d2: String,
}

impl Extractor for Script {
    fn extract(&self, record: &Record, _: &[Listed]) -> Result<Extraction, Failed> {
        let id = record.id().as_str();
        let (sentence, due) = if id.starts_with("mention-") {
            (record.text.clone(), &self.d1)
        } else if id.starts_with("renegotiation") {
            (record.text.clone(), &self.d2)
        } else {
            return Ok(Extraction {
                found: Vec::new(),
                label: String::new(),
            });
        };
        let owner =
            if record.event.fields.get("is_from_self") == Some(&kernel::nouns::Value::Bool(true)) {
                "recipient"
            } else {
                "author"
            };
        let to = if owner == "author" {
            "recipient"
        } else {
            "author"
        };
        Ok(Extraction {
            found: vec![Found {
                due: Some(due.clone()),
                ..promise(&sentence, "send the budget sheet", owner, to, None, 0.9)
            }],
            label: String::new(),
        })
    }
}

/// Reads the done record as done and the release as released; anything else as neither.
struct Reads;

impl Verdict for Reads {
    fn verdict(&self, _: &Rubric, reply: &Event, _: Option<&Event>, _: Time) -> Option<String> {
        let record = reply.id.as_str().split('~').next()?;
        Some(
            if record.starts_with("done") {
                "done"
            } else if record.starts_with("release") {
                "released"
            } else {
                "neither"
            }
            .into(),
        )
    }
}

struct Real {
    folder: Folder,
    flaws: Vec<FirstWording>,
    script: Script,
    rubric: Rubric,
    step: u32,
    made: Cell<u32>,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        Real {
            folder: Folder::graduated("action-item").fast(),
            flaws: flaws.to_vec(),
            script: Script {
                d1: day(config.d1),
                d2: day(config.d2),
            },
            rubric: commitments::kept::rubric(),
            step: 0,
            made: Cell::new(0),
        }
    }

    fn commitments(&self) -> Commitments<'_> {
        self.folder.commitments().as_first_worded(&self.flaws)
    }

    /// The present: inside the current step, a minute later than the last thing done.
    fn now(&self) -> Time {
        let n = self.made.get() + 1;
        self.made.set(n);
        step_time(self.step).plus(kernel::nouns::Span(60 * i64::from(n)))
    }

    /// A record is stored and extraction reads it.
    fn says(&mut self, id: &str, from: &str, to: &str, body: &str) -> Time {
        let now = self.now();
        let id = format!("{id}-{}", self.made.get());
        put(
            &self.folder,
            &message(&id, now, MAIL, from, &[to], THREAD, body),
            now,
        );
        self.commitments()
            .extract(&self.script, &NoPeople, now)
            .unwrap();
        now
    }

    fn read(&self, now: Time) {
        let reader = Reader {
            rubric: &self.rubric,
            verdict: &Reads,
        };
        self.commitments().read(Some(reader), now).unwrap();
    }
}

impl System for Real {
    fn tick(&mut self) {
        self.step += 1;
    }

    fn mention(&mut self, m: usize) {
        let body = if m == 0 {
            "I'll send you the budget sheet."
        } else {
            "As I said, the budget sheet is coming."
        };
        self.says(&format!("mention-{m}"), MAYA, YOU, body);
    }

    fn renegotiate(&mut self) {
        self.says(
            "renegotiation",
            YOU,
            MAYA,
            "The later date works for the budget sheet.",
        );
    }

    fn done(&mut self) {
        let now = self.says("done", MAYA, YOU, "Here is the budget sheet.");
        self.read(now);
    }

    fn release(&mut self) {
        let now = self.says("release", YOU, MAYA, "No need for the sheet any more.");
        self.read(now);
    }

    fn review(&mut self) {
        let now = self.now();
        let reader = Reader {
            rubric: &self.rubric,
            verdict: &Reads,
        };
        self.commitments().review(Some(reader), now).unwrap();
    }

    fn observe(&self) -> Observation {
        let now = step_time(self.step);
        let utc = WorkingHours::office(jiff::tz::TimeZone::UTC);
        let items = self
            .folder
            .commitments()
            .all()
            .unwrap()
            .into_iter()
            .filter(|i| i.thread.as_deref() == Some(THREAD))
            .map(|i| match i.state {
                State::Maybe | State::Open if i.late(&utc, now) => ItemState::Late,
                State::Maybe | State::Open => ItemState::Open,
                State::Done if i.kept == Some(true) => ItemState::Kept,
                State::Done | State::Broken => ItemState::Slipped,
                State::Released => ItemState::Released,
                State::Unobserved | State::Dismissed | State::Expired => ItemState::Unobserved,
            })
            .collect();
        Observation { items }
    }
}

fn first_worded(flaw: FirstWording, property: Property) {
    let found = check(&Config::written(), &[property], |c| Real::new(c, &[flaw]))
        .expect_err("the first wording breaks it");
    assert_eq!(found.property, format!("{property:?}"), "{found}");
}

#[test]
fn as_first_worded_the_same_promise_in_two_messages_counts_twice() {
    first_worded(FirstWording::ItemPerMention, Property::CountedOnce);
}

#[test]
fn as_first_worded_an_agreed_new_date_counts_as_slipped() {
    first_worded(
        FirstWording::MovedIsNotAnOutcome,
        Property::AgreedMoveIsNotBroken,
    );
}

#[test]
fn as_first_worded_an_item_no_record_closes_never_ends() {
    first_worded(FirstWording::NoEnd, Property::Ends);
}

#[test]
fn corrected_one_item_per_promise_a_move_is_not_broken_and_every_item_ends() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("{found}");
    }
}
