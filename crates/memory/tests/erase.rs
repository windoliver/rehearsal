//! Forgetting a person (done when 4): erasing them removes their episodes, beliefs, card
//! versions and vectors, from the database and from every snapshot, and leaves what is
//! held about someone else.

#[path = "../../store/tests/support/overlap.rs"]
mod overlap;
mod support;

use std::sync::Arc;

use kernel::api::{Cut, LogId, Row, Store};
use memory::{Goal, Item, Memory, Purpose, Query};
use support::*;

const HER_WORDS: &str = "Zephyrine quartzline marmalade protocol";
const HER_BELIEF: &str = "a glockenspiel review is scheduled";
const HIS_WORDS: &str = "Thistledown ledger for the harbour office";

#[test]
fn erasing_a_person_removes_their_episodes_beliefs_card_versions_and_vectors() {
    let db = Arc::new(folder("erase"));
    let gateway = gateway(db.clone(), Stored::from_fixture("maya"));
    let memory = Memory::open(&db).unwrap();
    let at = t("2026-11-03T09:00:00Z");
    // Hers: an episode by the write path, a belief, a stated goal and two card versions.
    let hers = episode(
        "ep-w1",
        "t1",
        &[MAYA],
        vec![line("w1", at, MAYA, HER_WORDS)],
        0.6,
    );
    memory.write(&gateway, &hers, at.plus(hours(1))).unwrap();
    let b = memory
        .propose(
            &claim(MAYA, HER_BELIEF, "asks for the minutes in writing"),
            &[r("w1")],
            at.plus(hours(2)),
        )
        .unwrap();
    memory
        .state_goal(
            &Goal {
                about: e(MAYA),
                goal: "Keep the marmalade protocol".into(),
                quote: HER_WORDS.into(),
                record: r("w1"),
                said_at: at,
            },
            at.plus(hours(2)),
        )
        .unwrap();
    let rows = memory.rows_of(&e(MAYA), at.plus(hours(2))).unwrap();
    memory
        .write_card(&e(MAYA), rows.clone(), "first", at.plus(hours(3)))
        .unwrap();
    memory
        .write_card(&e(MAYA), rows, "second", at.plus(hours(4)))
        .unwrap();
    // His: an episode and a belief.
    let his = note("ep-o1", "t9", ODILE, at, HIS_WORDS);
    memory.store_episode(&his, at).unwrap();
    let his_belief = memory
        .propose(
            &claim(ODILE, "the harbour office calls", "answers within the hour"),
            &[r("ep-o1")],
            at.plus(hours(2)),
        )
        .unwrap();
    // Retrieval records a use of each, and a snapshot copies everything.
    let mut q = Query {
        about: e(MAYA),
        text: "marmalade protocol".into(),
        as_of: at.plus(hours(5)),
        budget: 4_000,
        purpose: Purpose::Other,
        trust: Default::default(),
        record_use: true,
    };
    memory.retrieve(&q).unwrap();
    db.snapshot(at.plus(hours(5))).unwrap();
    let before = bytes_on_disk(&db);
    assert!(
        before
            .iter()
            .all(|(_, bytes)| contains(bytes, HER_WORDS.as_bytes())),
        "her words are on disk before"
    );

    let erased = memory.erase(&e(MAYA)).unwrap();
    assert_eq!(erased.episodes, 1);
    assert!(erased.beliefs >= 1);
    assert_eq!(erased.cards, 2);
    assert!(erased.vectors >= 2, "{erased:?}");

    // Nothing of hers is left in any table, index, vector or snapshot.
    for (path, bytes) in bytes_on_disk(&db) {
        for needle in [HER_WORDS, HER_BELIEF, "marmalade"] {
            assert!(
                !contains(&bytes, needle.as_bytes()),
                "{needle:?} is left in {}",
                path.display()
            );
        }
        assert!(
            contains(&bytes, HIS_WORDS.as_bytes()),
            "his words went from {}",
            path.display()
        );
    }
    assert!(memory.episode("ep-w1").unwrap().is_none());
    assert!(memory.cards(&e(MAYA)).unwrap().is_empty());
    assert!(
        memory
            .goals(&e(MAYA), at.plus(hours(9)))
            .unwrap()
            .is_empty()
    );
    assert!(
        memory
            .beliefs(&e(MAYA), at.plus(hours(9)))
            .unwrap()
            .is_empty()
    );
    assert!(memory.belief(&b).unwrap().is_none());
    // The kernel's belief rows stay as content-free markers, so the log still adds up.
    let rows = db
        .read(
            LogId::Beliefs,
            &Cut {
                recorded_at: at.plus(hours(9)),
            },
        )
        .unwrap()
        .rows;
    for row in rows {
        let Row::Belief(v) = row else { continue };
        if v.id == b {
            assert_eq!(v.estimate, kernel::nouns::Value::Text(String::new()));
        }
    }
    // Retrieval finds nothing of hers; his belief and episode are as they were.
    q.as_of = at.plus(hours(9));
    q.record_use = false;
    let got = memory.retrieve(&q).unwrap();
    assert!(got.items.is_empty() && got.card.is_none(), "{got:?}");
    assert_eq!(
        memory.belief(&his_belief).unwrap().unwrap().claim.behaviour,
        "answers within the hour"
    );
    assert_eq!(memory.episode("ep-o1").unwrap().unwrap().0, his);
    let q = Query {
        about: e(ODILE),
        text: "harbour office".into(),
        ..q
    };
    assert!(
        memory
            .retrieve(&q)
            .unwrap()
            .items
            .iter()
            .any(|i| matches!(i, Item::Episode { id, .. } if id == "ep-o1"))
    );
}

#[test]
fn a_snapshot_asked_for_while_a_person_is_erased_holds_nothing_of_theirs() {
    let db = Arc::new(folder("erase-overlap"));
    let memory = Memory::open(&db).unwrap();
    let at = t("2026-11-03T09:00:00Z");
    for (id, thread, who, words) in [
        ("ep-w1", "t1", MAYA, HER_WORDS),
        ("ep-o1", "t9", ODILE, HIS_WORDS),
    ] {
        memory
            .store_episode(&note(id, thread, who, at, words), at)
            .unwrap();
    }
    db.snapshot(at.plus(hours(1))).unwrap();

    let (erased, _) =
        overlap::asking_for_snapshots(&db, at.plus(hours(2)), || memory.erase(&e(MAYA)));
    assert_eq!(erased.unwrap().episodes, 1);
    for (path, bytes) in bytes_on_disk(&db) {
        assert!(
            !contains(&bytes, HER_WORDS.as_bytes()),
            "her words are left in {}",
            path.display()
        );
        assert!(
            contains(&bytes, HIS_WORDS.as_bytes()),
            "his words went from {}",
            path.display()
        );
    }
}
