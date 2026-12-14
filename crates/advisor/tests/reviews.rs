//! A change waiting on a reviewer plays that reviewer's own record of reviews (#131,
//! sentence 4), on the work pack's invented world: Dan reviews within hours, Tomas
//! rarely within two days. No model is called.

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use advisor::runs::{Ask, Runner, Runs, Step};
use kernel::engine::World;
use kernel::nouns::{ChoiceTemplateId, Entity, EntityId, Event, EventId, KindId};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use store::Db;
use support::{observe, scratch, t};

/// Two days after Tomas was asked to review Atlas !42, with every fixture record known.
const AS_OF: &str = "2026-03-27T09:00:00Z";

fn work() -> (World, Vec<Event>) {
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let people = load_pack(&packs.join("people"), &[]).expect("the people pack loads");
    let pack = load_pack(&packs.join("work"), &[&people]).expect("the work pack loads");
    let fixtures = load_fixtures(&pack).expect("its fixtures load");
    (fixtures.world, fixtures.events)
}

/// The work pack's world and log with one more invented change of Maya's, put up an
/// hour before the as-of time and waiting on `reviewer`.
fn waiting_on(reviewer: &str, name: &str) -> (Arc<Db>, World) {
    let (mut world, mut events) = work();
    world.entities.insert(
        EntityId::new("probe"),
        Entity {
            id: EntityId::new("probe"),
            kind: KindId::new("work/change"),
            keys: BTreeMap::from([("change_id".to_owned(), "storage/probe!1".to_owned())]),
            stated: BTreeMap::new(),
        },
    );
    let mut asked = Event::draft(
        "work/review_waiting",
        t("2026-03-27T08:00:00Z"),
        vec![EntityId::new("probe"), EntityId::new(reviewer)],
        BTreeMap::new(),
    );
    asked.id = EventId::new("probe-asked");
    asked.recorded_at = t("2026-03-27T08:01:00Z");
    events.push(asked);
    let db = Arc::new(Db::create(&scratch(name)).expect("a new data folder"));
    observe(&db, &events);
    (db, world)
}

/// The share of runs in which the probe is reviewed within two days, for each choice.
fn reviewed(reviewer: &str, name: &str) -> BTreeMap<String, f64> {
    let (db, world) = waiting_on(reviewer, name);
    let runner = Runner::new(&db, &world).unwrap();
    let ask = Ask {
        subject: EntityId::new("probe"),
        choices: ["work/leave_review", "work/nudge", "work/ask_other"]
            .into_iter()
            .map(ChoiceTemplateId::new)
            .collect(),
        situation: "a change waiting on its reviewer".into(),
        lead: None,
        weights: BTreeMap::new(),
        as_of: t(AS_OF),
        horizon: None,
        wider: false,
        seed: 7,
        runs: Runs {
            first: 200,
            max: 200,
        },
        candidates: Vec::new(),
    };
    runner.create("job", &ask, t(AS_OF)).unwrap();
    assert_eq!(runner.work("job", || t(AS_OF)).unwrap(), Step::Settled);
    let shown = runner.shown("job", t(AS_OF)).unwrap();
    shown
        .choices
        .iter()
        .map(|c| {
            let q = c
                .questions
                .iter()
                .find(|q| q.template.as_str() == "work/reviewed_within-v1")
                .expect("every choice opens the shared question");
            (
                c.choice.to_string(),
                q.raw.get("yes").copied().unwrap_or(0.0),
            )
        })
        .collect()
}

/// The same change, waiting the same hour, is far more often reviewed in time when it
/// waits on Dan, whose five reviews all came within a day, than on Tomas, who reviewed
/// one of his five within two days. A nudge puts it in front of the same reviewer again,
/// so it plays that reviewer's record once more. Asking someone else is a fresh request
/// to no one named: it plays the pack's pooled figures, the same whoever was asked first.
#[test]
fn a_change_waiting_on_a_reviewer_plays_that_reviewers_own_record() {
    let dan = reviewed("daniel", "reviews-dan");
    let tomas = reviewed("tomas", "reviews-tomas");
    let leave = |s: &BTreeMap<String, f64>| s["work/leave_review"];
    assert!(
        leave(&dan) > 0.75 && leave(&tomas) < 0.5,
        "left to wait: Dan {dan:?}, Tomas {tomas:?}"
    );
    for (who, s) in [("Dan", &dan), ("Tomas", &tomas)] {
        assert!(
            s["work/nudge"] > s["work/leave_review"],
            "a nudge to {who} adds a chance: {s:?}"
        );
    }
    assert_eq!(
        dan["work/ask_other"], tomas["work/ask_other"],
        "asking someone else plays the pooled figures"
    );
}
