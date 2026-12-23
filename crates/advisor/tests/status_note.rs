//! Issue 137: a draft status note of the week, for someone else, on a real data folder,
//! the work pack's invented projects and people, and the real advisor and commitments.
//!
//! The week ends Friday 20 March 2026 at noon, UTC. Its records, all invented:
//!
//! - Lumen dashboard landed on Tuesday. Garnet landed in February, outside the week.
//! - Maya wrote on Monday, about Atlas, that she would send the new cutover date by
//!   Thursday: it waits on her.
//! - You described Atlas's date moving again on Wednesday, and took a choice.
//! - You promised Daniel on Tuesday to get back to him on the launch date, and did on
//!   Wednesday, in the same thread, where you also promised the review notes by the
//!   next Tuesday.
//! - A promise found at 0.6 stays in "maybe".
//!
//! No test calls a model, and nothing is sent anywhere.

mod support;

use std::path::{Path, PathBuf};

use advisor::situations::Advisor;
use advisor::status_note::{self, Part, StatusNote};
use commitments::extract::FoundKind;
use commitments::records::{Author, Record};
use commitments::{Commitments, Extraction, Found, People};
use jiff::tz::TimeZone;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::engine::World;
use kernel::nouns::{EntityId, Event, EventId, EventType, Time, Value};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use store::Db;
use support::{observe, scratch, t};

fn packs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

/// The work pack's invented world, with the people pack it uses, and its observed log as
/// it stood before the week the note covers.
fn work() -> (World, Vec<Event>) {
    let people = load_pack(&packs().join("people"), &[]).expect("the people pack loads");
    let work = load_pack(&packs().join("work"), &[&people]).expect("the work pack loads");
    let mut fixtures = load_fixtures(&work).expect("its fixtures load");
    let monday = t("2026-03-16T00:00:00Z");
    fixtures.events.retain(|e| e.recorded_at < monday);
    (fixtures.world, fixtures.events)
}

/// The end of the week the note covers.
fn now() -> Time {
    t("2026-03-20T12:00:00Z")
}

/// The last time anything was stored in the observed log.
fn last_recorded(db: &Db) -> Time {
    Time(
        db.read_sql(|c| {
            c.query_row(
                "SELECT max(coalesce((SELECT max(recorded_at) FROM observed), 0),
                            coalesce((SELECT max(recorded_at) FROM cursors), 0))",
                [],
                |r| r.get(0),
            )
        })
        .unwrap(),
    )
}

/// An event in the observed log, stored at `at` or after the last thing stored.
fn record(db: &Db, id: &str, kind: &str, at: Time, entities: &[&str], fields: &[(&str, Value)]) {
    let e = Event {
        id: EventId::new(id),
        kind: EventType::new(kind),
        at,
        recorded_at: at.max(last_recorded(db)),
        entities: entities.iter().map(|e| EntityId::new(*e)).collect(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    };
    db.append(
        LogId::Observed,
        e.recorded_at,
        &[Row::Event(e.clone())],
        None,
    )
    .unwrap();
}

/// The people the world knows, by entity id.
struct Known;

impl People for Known {
    fn entity(&self, handle: &str) -> Option<EntityId> {
        ["maya", "daniel"]
            .contains(&handle)
            .then(|| EntityId::new(handle))
    }
}

/// A message, and the promise found in it, kept as an item; confirmed unless it was
/// found at under 0.8.
#[allow(clippy::too_many_arguments)]
fn promise(
    db: &Db,
    id: &str,
    at: Time,
    from_you: bool,
    other: &str,
    entities: &[&str],
    thread: &str,
    says: &str,
    found: Found,
) -> Option<String> {
    let text = |s: &str| Value::Text(s.to_owned());
    let mut fields = vec![
        ("thread_id", text(thread)),
        ("body_text", text(says)),
        ("is_from_self", Value::Bool(from_you)),
    ];
    if from_you {
        fields.push(("recipients", text(&format!(r#"{{"to":["{other}"]}}"#))));
    } else {
        fields.push(("sender_id", text(other)));
        fields.push(("recipients", text(r#"{"to":["you"]}"#)));
    }
    record(db, id, "message", at, entities, &fields);
    let event = observed(db)
        .into_iter()
        .find(|e| e.id.as_str() == id)
        .unwrap();
    let r = Record {
        seq: 1,
        event,
        source: "mail".into(),
        thread: Some(thread.into()),
        author: if from_you {
            Author::You
        } else {
            Author::Person(other.into())
        },
        to: vec![if from_you { other.into() } else { "you".into() }],
        text: says.into(),
    };
    let sure = found.confidence >= 0.8;
    let c = Commitments::open(db).unwrap();
    let applied = c
        .apply(
            &r,
            &Extraction {
                found: vec![found],
                label: "test".into(),
            },
            &Known,
            at,
        )
        .unwrap();
    let item = applied.items.first()?.clone();
    if sure {
        c.confirm(&item, None, &Known, at).unwrap();
    }
    Some(item)
}

fn found(sentence: &str, what: &str, owner: &str, due: Option<&str>, kind: FoundKind) -> Found {
    Found {
        sentence: sentence.into(),
        what: what.into(),
        owner: owner.into(),
        to: "recipient".into(),
        due: due.map(str::to_owned),
        kind,
        confidence: 0.95,
        same_as: None,
    }
}

fn observed(db: &Db) -> Vec<Event> {
    db.read(
        LogId::Observed,
        &Cut {
            recorded_at: Time::LATEST,
        },
    )
    .unwrap()
    .rows
    .into_iter()
    .filter_map(|r| match r {
        Row::Event(e) => Some(e),
        _ => None,
    })
    .collect()
}

/// A data folder holding the week. Returns it, its world, the situation you decided on
/// and the item ids: Maya's, the launch date, the review notes, and the one in "maybe".
fn the_week(name: &str) -> (Db, World, String, [String; 4]) {
    let db = Db::create(&scratch(name)).expect("a new data folder");
    let (world, events) = work();
    observe(&db, &events);

    let maya = promise(
        &db,
        "m-cutover",
        t("2026-03-16T09:00:00Z"),
        false,
        "maya",
        &["maya", "atlas"],
        "atlas-cutover",
        "I'll send the new cutover date by Thursday.",
        found(
            "I'll send the new cutover date by Thursday.",
            "send the new cutover date",
            "author",
            Some("2026-03-19"),
            FoundKind::Other,
        ),
    )
    .unwrap();
    let launch = promise(
        &db,
        "m-launch",
        t("2026-03-17T09:00:00Z"),
        true,
        "daniel",
        &["daniel"],
        "dash-review",
        "I'll get back to you on the launch date.",
        found(
            "I'll get back to you on the launch date.",
            "get back to Daniel on the launch date",
            "author",
            None,
            FoundKind::Reply,
        ),
    )
    .unwrap();
    record(
        &db,
        "ev-lumen-landed",
        "work/landed",
        t("2026-03-17T10:00:00Z"),
        &["lumen"],
        &[],
    );
    record(
        &db,
        "ev-atlas-slipped",
        "work/slipped",
        t("2026-03-18T08:00:00Z"),
        &["atlas"],
        &[],
    );

    let situation = {
        let advisor = Advisor::new(&db, &world, Vec::new()).unwrap();
        let s = advisor
            .describe(
                "Atlas's date moved again",
                Some(&EntityId::new("atlas")),
                t("2026-03-18T09:00:00Z"),
            )
            .unwrap();
        let choice = s
            .choices
            .first()
            .map_or("other", |c| c.choice.as_str())
            .to_owned();
        advisor
            .take(&s.id, &choice, t("2026-03-18T11:00:00Z"))
            .unwrap();
        s.id
    };

    let notes = promise(
        &db,
        "m-notes",
        t("2026-03-18T15:00:00Z"),
        true,
        "daniel",
        &["daniel"],
        "dash-review",
        "The launch date is the 30th. I'll send the review notes by Tuesday.",
        found(
            "I'll send the review notes by Tuesday.",
            "send the review notes",
            "author",
            Some("2026-03-24"),
            FoundKind::Other,
        ),
    )
    .unwrap();
    let mut unsure = found(
        "Maybe I can look at the alerts too.",
        "look at the alerts",
        "author",
        None,
        FoundKind::Other,
    );
    unsure.confidence = 0.6;
    let maybe = promise(
        &db,
        "m-alerts",
        t("2026-03-19T10:00:00Z"),
        true,
        "daniel",
        &["daniel"],
        "dash-review",
        "Maybe I can look at the alerts too.",
        unsure,
    )
    .unwrap();

    // Your reply in the thread keeps the launch-date promise, by rule; and every open
    // item with a date carries its owner's kept-by-date forecast.
    let c = Commitments::open(&db).unwrap();
    c.read(None, now()).unwrap();
    c.commit(&*commitments::kept::observers(&db), now())
        .unwrap();
    (db, world, situation, [maya, launch, notes, maybe])
}

fn draft(db: &Db, world: &World, lines: usize) -> StatusNote {
    status_note::draft(db, world, &TimeZone::UTC, lines, now()).unwrap()
}

/// Every line, in the order the note gives it, with its group's name.
fn lines(note: &StatusNote) -> Vec<(String, Part, String, Vec<String>)> {
    note.groups
        .iter()
        .flat_map(|g| {
            g.lines.iter().map(|l| {
                (
                    g.name.clone(),
                    l.part,
                    l.text.clone(),
                    l.cites.iter().map(|c| c.as_str().to_owned()).collect(),
                )
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Acceptance 1: what landed, what waits on whom and since when, what you decided,
// what is next; each line cites its record.

#[test]
fn a_draft_says_what_landed_waits_was_decided_and_comes_next_each_citing_its_record() {
    let (db, world, situation, [maya, launch, notes, _]) = the_week("parts");
    let c = Commitments::open(&db).unwrap();
    let item = |id: &str| c.item(id).unwrap().unwrap();
    assert_eq!(
        item(&launch).state,
        commitments::State::Done,
        "kept by rule"
    );

    let note = draft(&db, &world, status_note::LINES);
    let all = lines(&note);
    let of = |part: Part| -> Vec<&(String, Part, String, Vec<String>)> {
        all.iter().filter(|l| l.1 == part).collect()
    };

    // What landed: the project from the tracker, and the promise you kept.
    let landed = of(Part::Landed);
    assert_eq!(landed.len(), 2, "{all:#?}");
    assert!(
        landed
            .iter()
            .any(|l| l.2.contains("Lumen dashboard") && l.3 == ["ev-lumen-landed"]),
        "{landed:#?}"
    );
    assert!(
        landed
            .iter()
            .any(|l| l.2.contains("get back to Daniel on the launch date")
                && l.3 == [item(&launch).record.as_str()]),
        "{landed:#?}"
    );

    // What waits, on whom, and since when.
    let [waiting] = of(Part::Waiting).try_into().expect("one wait");
    assert!(waiting.2.contains("maya"), "{waiting:?}");
    assert!(waiting.2.contains("since Mon 16 Mar"), "{waiting:?}");
    assert!(
        waiting.2.contains("send the new cutover date"),
        "{waiting:?}"
    );
    assert_eq!(waiting.3, [item(&maya).record.as_str()]);

    // What you decided, citing the record of your choice.
    let advisor = Advisor::new(&db, &world, Vec::new()).unwrap();
    let decision = advisor
        .decisions()
        .unwrap()
        .into_iter()
        .find(|d| d.situation == situation)
        .unwrap();
    let [decided] = of(Part::Decided).try_into().expect("one decision");
    assert!(
        decided.2.contains("Atlas's date moved again"),
        "{decided:?}"
    );
    assert_eq!(decided.3, [decision.record.clone().unwrap()]);

    // What is next: what you owe, by its date.
    let [next] = of(Part::Next).try_into().expect("one thing next");
    assert!(next.2.contains("send the review notes"), "{next:?}");
    assert!(next.2.contains("daniel"), "{next:?}");
    assert!(next.2.contains("Tue 24 Mar"), "{next:?}");
    assert_eq!(next.3, [item(&notes).record.as_str()]);

    // Each line shows its citation in the text you copy.
    for (_, _, text, cites) in &all {
        for cite in cites {
            assert!(note.text.contains(&format!("[{cite}]")), "{text}");
        }
        assert!(note.text.contains(text.as_str()), "{text}");
    }
}

// ---------------------------------------------------------------------------
// Acceptance 2: grouped by project, in an order the page states.

#[test]
fn lines_are_grouped_by_project_in_the_order_the_note_states() {
    let (db, world, _, _) = the_week("grouped");
    let note = draft(&db, &world, status_note::LINES);

    // Atlas has the latest record of the two projects: your decision on Wednesday.
    let names: Vec<&str> = note.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Atlas migration", "Lumen dashboard", "Other"]);
    assert_eq!(
        note.groups
            .iter()
            .map(|g| g.project.clone())
            .collect::<Vec<_>>(),
        [
            Some(EntityId::new("atlas")),
            Some(EntityId::new("lumen")),
            None
        ]
    );
    // In each project: landed, waiting, decided, next.
    for g in &note.groups {
        let parts: Vec<Part> = g.lines.iter().map(|l| l.part).collect();
        let mut sorted = parts.clone();
        sorted.sort();
        assert_eq!(parts, sorted, "{}", g.name);
    }
    let atlas: Vec<Part> = note.groups[0].lines.iter().map(|l| l.part).collect();
    assert_eq!(atlas, [Part::Waiting, Part::Decided]);
    let other: Vec<Part> = note.groups[2].lines.iter().map(|l| l.part).collect();
    assert_eq!(other, [Part::Landed, Part::Next]);

    // The rule that orders them is stated beside the note.
    assert!(note.order.contains("latest record first"), "{}", note.order);
    assert!(
        note.order.contains("landed, waiting, decided, next"),
        "{}",
        note.order
    );
    assert_eq!(note.order, status_note::order(status_note::LINES));
    // The headings come in the same order in the text.
    let at = |name: &str| note.text.find(&format!("\n{name}\n")).expect(name);
    assert!(at("Atlas migration") < at("Lumen dashboard"));
    assert!(at("Lumen dashboard") < at("Other"));
}

// ---------------------------------------------------------------------------
// Acceptance 1: at most a set number of lines.

#[test]
fn a_draft_has_at_most_the_set_number_of_lines_and_says_how_many_it_left_out() {
    let (db, world, _, _) = the_week("limit");
    let whole = draft(&db, &world, status_note::LINES);
    let total = lines(&whole).len();
    assert_eq!(total, 5, "{:#?}", lines(&whole));
    assert_eq!(whole.left_out, 0);

    let short = draft(&db, &world, 3);
    assert_eq!(short.limit, 3);
    assert_eq!(
        lines(&short),
        lines(&whole)[..3].to_vec(),
        "the first three in order"
    );
    assert_eq!(short.left_out, 2);
    assert!(short.order.contains("At most 3 lines"), "{}", short.order);
    // A project with nothing left in the note has no heading.
    assert!(short.groups.iter().all(|g| !g.lines.is_empty()));
    assert!(!short.text.contains("\nOther\n"), "{}", short.text);
}

/// Issue 263: a line a door holds back is counted, not shown, and takes no room under the
/// limit. With every line held back, the note does not say the week was empty.
#[test]
fn a_line_held_back_is_counted_and_takes_no_room_under_the_limit() {
    let (db, world, _, _) = the_week("held");
    let whole = draft(&db, &world, status_note::LINES);
    let first = lines(&whole)[0].3.clone();
    let held = |hold: &dyn Fn(&[&Event]) -> bool| {
        let id = |id: &EventId, _: Option<&Event>| id.to_string();
        status_note::draft_with_citations(
            &db,
            &world,
            &TimeZone::UTC,
            4,
            now(),
            |_| Vec::new(),
            |_, cited| hold(cited),
            id,
        )
        .unwrap()
    };
    let note = held(&|cited| cited.iter().any(|e| first.contains(&e.id.to_string())));
    assert_eq!(lines(&note), lines(&whole)[1..].to_vec());
    assert_eq!((note.withheld, note.left_out), (1, 0));
    let none = held(&|_| true);
    assert_eq!((none.withheld, none.groups.len()), (5, 0));
    assert!(none.text.contains("kept on this machine"), "{}", none.text);
    assert!(!none.text.contains("Nothing to report"), "{}", none.text);
}

// ---------------------------------------------------------------------------
// Acceptance 3: no line without a record; no forecast or share.

#[test]
fn every_line_cites_a_stored_record_and_none_shows_a_forecast_or_a_share() {
    let (db, world, _, [maya, _, notes, maybe]) = the_week("records");
    let c = Commitments::open(&db).unwrap();
    // The forecasts exist: the open items with a date carry them.
    for id in [&maya, &notes] {
        assert!(c.item(id).unwrap().unwrap().p_kept.is_some(), "{id}");
    }
    let note = draft(&db, &world, status_note::LINES);
    let stored: Vec<String> = observed(&db)
        .into_iter()
        .map(|e| e.id.as_str().to_owned())
        .collect();
    for (_, _, text, cites) in lines(&note) {
        assert!(!cites.is_empty(), "{text}");
        for cite in &cites {
            assert!(stored.contains(cite), "{cite} is not a stored record");
        }
    }
    // Not in the week, not one of the four parts, or not confirmed: no line.
    assert!(!note.text.contains("Garnet"), "{}", note.text);
    assert!(!note.text.contains("ev-atlas-slipped"), "{}", note.text);
    assert!(!note.text.contains("look at the alerts"), "{}", note.text);
    let maybe = c.item(&maybe).unwrap().unwrap();
    assert_eq!(maybe.state, commitments::State::Maybe);

    // No forecast or share, in the text or in what the screen reads.
    assert!(!note.text.contains('%'), "{}", note.text);
    let json = serde_json::to_string(&note).unwrap();
    for word in [
        "p_kept",
        "forecast",
        "share",
        "record_of_owner",
        "at_risk",
        "%",
    ] {
        assert!(!json.contains(word), "{word} in {json}");
    }
}

// ---------------------------------------------------------------------------
// Acceptance 4: nothing is sent, and drafting stores nothing.

#[test]
fn drafting_stores_and_sends_nothing() {
    let (db, world, _, _) = the_week("nothing-sent");
    let rows = |log: LogId| {
        db.read(
            log,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap()
        .rows
        .len()
    };
    let before = (rows(LogId::Observed), rows(LogId::Ledger));
    let first = draft(&db, &world, status_note::LINES);
    let again = draft(&db, &world, status_note::LINES);
    assert_eq!((rows(LogId::Observed), rows(LogId::Ledger)), before);
    assert_eq!(first, again, "the same week drafts the same note");
}

/// A week with nothing in it drafts an empty note that says so.
#[test]
fn an_empty_week_drafts_a_note_that_says_nothing_happened() {
    let db = Db::create(&scratch("empty")).expect("a new data folder");
    let (world, events) = work();
    observe(&db, &events);
    let note = draft(&db, &world, status_note::LINES);
    assert!(note.groups.is_empty(), "{:#?}", note.groups);
    assert!(note.text.contains("Nothing to report"), "{}", note.text);
}

/// A later version of a stored message: its text edited, or the message deleted.
fn newer(db: &Db, of: &str, id: &str, says: &str, deleted: bool) {
    let old = observed(db)
        .into_iter()
        .find(|e| e.id.as_str() == of)
        .unwrap();
    let mut e = Event {
        id: EventId::new(id),
        supersedes: Some(old.id.clone()),
        recorded_at: now(),
        deleted,
        ..old
    };
    e.fields
        .insert("body_text".to_owned(), Value::Text(says.to_owned()));
    db.append(LogId::Observed, now(), &[Row::Event(e)], None)
        .unwrap();
}

/// Acceptance 3: a promise whose message was deleted has no record left, so no line;
/// one whose message was edited cites the message as it is now.
#[test]
fn a_line_goes_with_its_deleted_record_and_follows_an_edited_one() {
    let (db, world, _, _) = the_week("versions");
    newer(&db, "m-cutover", "m-cutover-gone", "", true);
    newer(
        &db,
        "m-notes",
        "m-notes-edited",
        "I'll send the review notes by Tuesday, promise.",
        false,
    );
    let note = draft(&db, &world, status_note::LINES);
    assert!(!note.text.contains("cutover"), "{}", note.text);
    let all = lines(&note);
    let next = all.iter().find(|l| l.1 == Part::Next).expect("the notes");
    assert!(next.2.contains("send the review notes"), "{next:?}");
    assert_eq!(next.3, ["m-notes-edited"]);
}

/// Acceptance 3: a choice taken in the second its situation was raised is stamped a
/// second later, inside the nudge's window, though it is already recorded. A note
/// drafted in that second lists the decision and cites the record of the choice it can
/// read, not a record it cannot.
#[test]
fn a_choice_taken_in_the_second_it_was_raised_cites_its_record_at_once() {
    let db = Db::create(&scratch("same-second")).expect("a new data folder");
    let (world, events) = work();
    observe(&db, &events);
    let advisor = Advisor::new(&db, &world, Vec::new()).unwrap();
    let s = advisor
        .describe(
            "Atlas's date moved again",
            Some(&EntityId::new("atlas")),
            now(),
        )
        .unwrap();
    let choice = s
        .choices
        .first()
        .map_or("other", |c| c.choice.as_str())
        .to_owned();
    advisor.take(&s.id, &choice, now()).unwrap();
    let took = observed(&db)
        .into_iter()
        .find(|e| e.kind.as_str() == advisor::situations::TOOK)
        .expect("the choice is recorded");
    assert!(took.at > now() && took.recorded_at <= now(), "{took:?}");

    let mut read = Vec::new();
    let note = status_note::draft_with_citations(
        &db,
        &world,
        &TimeZone::UTC,
        status_note::LINES,
        now(),
        |_| Vec::new(),
        |_, _| false,
        |id, record| {
            read.push((id.as_str().to_owned(), record.map(|e| e.id.clone())));
            id.to_string()
        },
    )
    .unwrap();
    let decided: Vec<_> = lines(&note)
        .into_iter()
        .filter(|l| l.1 == Part::Decided)
        .collect();
    assert_eq!(decided.len(), 1, "{}", note.text);
    assert_eq!(decided[0].3, [took.id.as_str()]);
    assert_eq!(
        read,
        [(took.id.as_str().to_owned(), Some(took.id.clone()))],
        "the decided line cites a record it cannot read"
    );
}

/// An ask made of you (issue 127) is what you answer next, in the asker's words and not
/// as if you had promised it; once you answer, it landed.
#[test]
fn an_ask_made_of_you_reads_as_an_answer_you_owe() {
    let (db, mut world, _, _) = the_week("asked");
    let maya = world.entities.get_mut(&EntityId::new("maya")).unwrap();
    maya.keys.insert("mail".into(), "maya".into());
    let text = |s: &str| Value::Text(s.to_owned());
    record(
        &db,
        "m-ask",
        "message",
        t("2026-03-19T11:00:00Z"),
        &["maya"],
        &[
            ("thread_id", text("budget")),
            ("body_text", text("Can you send the budget?")),
            ("is_from_self", Value::Bool(false)),
            ("sender_id", text("maya")),
            ("recipients", text(r#"{"to":["you"]}"#)),
        ],
    );
    let read = Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .read_asks(None, now())
        .unwrap();
    assert_eq!(read.asks, 1, "{read:?}");

    let says = |note: &StatusNote| -> Vec<String> {
        lines(note)
            .into_iter()
            .filter(|l| l.3 == ["m-ask"])
            .map(|l| l.2)
            .collect()
    };
    let note = draft(&db, &world, status_note::LINES);
    assert_eq!(
        says(&note),
        ["Next: answer maya on \u{201c}Can you send the budget?\u{201d}, no date set"]
    );

    record(
        &db,
        "m-answer",
        "message",
        t("2026-03-20T09:00:00Z"),
        &["maya"],
        &[
            ("thread_id", text("budget")),
            ("body_text", text("Here it is.")),
            ("is_from_self", Value::Bool(true)),
            ("recipients", text(r#"{"to":["maya"]}"#)),
        ],
    );
    Commitments::open(&db).unwrap().read(None, now()).unwrap();
    let note = draft(&db, &world, status_note::LINES);
    assert_eq!(
        says(&note),
        ["Landed: answered maya on \u{201c}Can you send the budget?\u{201d}, Fri 20 Mar"]
    );
}

/// What you answered in a chat is talk, and the note is about work: it has no line for it.
/// An answer to an ask with a date has one, and so has what you have not answered.
#[test]
fn a_question_you_answered_in_a_chat_is_no_news() {
    let (db, mut world, _, _) = the_week("chat");
    let maya = world.entities.get_mut(&EntityId::new("maya")).unwrap();
    maya.keys.insert("mail".into(), "maya".into());
    let text = |s: &str| Value::Text(s.to_owned());
    let says = |id: &str, at: &str, thread: &str, words: &str, yours: bool| {
        record(
            &db,
            id,
            "message",
            t(at),
            &["maya"],
            &[
                ("channel_id", text("D0MAYA")),
                ("thread_id", text(thread)),
                ("body_text", text(words)),
                ("is_from_self", Value::Bool(yours)),
                ("sender_id", text(if yours { "you" } else { "maya" })),
                ("recipients", text(r#"{"to":["you"]}"#)),
            ],
        );
    };
    says(
        "m-join",
        "2026-03-18T11:00:00Z",
        "join",
        "Are you joining?",
        false,
    );
    says(
        "m-plan",
        "2026-03-18T12:00:00Z",
        "plan",
        "Can you send the plan by Friday?",
        false,
    );
    says(
        "m-hall",
        "2026-03-19T11:00:00Z",
        "hall",
        "Can you book the hall?",
        false,
    );
    let read = Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .read_asks(None, now())
        .unwrap();
    assert_eq!(read.asks, 3, "{read:?}");
    says("m-yes", "2026-03-18T11:01:00Z", "join", "On my way.", true);
    says(
        "m-sent",
        "2026-03-18T12:30:00Z",
        "plan",
        "Here it is.",
        true,
    );
    Commitments::open(&db).unwrap().read(None, now()).unwrap();

    let mut parts: Vec<(Part, Vec<String>)> = lines(&draft(&db, &world, status_note::LINES))
        .into_iter()
        .filter(|l| ["m-join", "m-plan", "m-hall"].contains(&l.3[0].as_str()))
        .map(|l| (l.1, l.3))
        .collect();
    parts.sort();
    assert_eq!(
        parts,
        [
            (Part::Landed, vec!["m-plan".to_owned()]),
            (Part::Next, vec!["m-hall".to_owned()]),
        ]
    );
}

/// Issue #264: an ask that names a weekday is due that day, and the note says the date was
/// read from the message.
#[test]
fn an_ask_by_a_weekday_reads_as_due_that_day() {
    let (db, mut world, _, _) = the_week("asked-by-friday");
    let maya = world.entities.get_mut(&EntityId::new("maya")).unwrap();
    maya.keys.insert("mail".into(), "maya".into());
    let text = |s: &str| Value::Text(s.to_owned());
    // Thursday 19 March.
    record(
        &db,
        "m-ask",
        "message",
        t("2026-03-19T11:00:00Z"),
        &["maya"],
        &[
            ("thread_id", text("budget")),
            ("body_text", text("Can you send the budget by Friday?")),
            ("is_from_self", Value::Bool(false)),
            ("sender_id", text("maya")),
            ("recipients", text(r#"{"to":["you"]}"#)),
        ],
    );
    let read = Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .read_asks(None, now())
        .unwrap();
    assert_eq!(read.asks, 1, "{read:?}");
    let note = draft(&db, &world, status_note::LINES);
    let says: Vec<String> = lines(&note)
        .into_iter()
        .filter(|l| l.3 == ["m-ask"])
        .map(|l| l.2)
        .collect();
    assert_eq!(
        says,
        [
            "Next: answer maya on \u{201c}Can you send the budget by Friday?\u{201d}, \
             due Fri 20 Mar, read from the message"
        ]
    );
}

/// Issue #235, sentence 3: what is next with no date goes oldest first, not by its text,
/// and the rule beside the note says so.
#[test]
fn what_is_next_with_no_date_goes_oldest_first() {
    let (db, mut world, _, _) = the_week("undated");
    let maya = world.entities.get_mut(&EntityId::new("maya")).unwrap();
    maya.keys.insert("mail".into(), "maya".into());
    let text = |s: &str| Value::Text(s.to_owned());
    for (id, at, says) in [
        ("m-second", "2026-03-18T11:00:00Z", "Can you book the hall?"),
        ("m-first", "2026-03-17T11:00:00Z", "Can you send the menu?"),
        (
            "m-third",
            "2026-03-19T11:00:00Z",
            "Can you approve the colours?",
        ),
    ] {
        record(
            &db,
            id,
            "message",
            t(at),
            &["maya"],
            &[
                ("thread_id", text(id)),
                ("body_text", text(says)),
                ("is_from_self", Value::Bool(false)),
                ("sender_id", text("maya")),
                ("recipients", text(r#"{"to":["you"]}"#)),
            ],
        );
    }
    let read = Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .read_asks(None, now())
        .unwrap();
    assert_eq!(read.asks, 3, "{read:?}");
    let note = draft(&db, &world, status_note::LINES);
    let undated: Vec<String> = lines(&note)
        .into_iter()
        .filter(|l| l.1 == Part::Next && l.2.ends_with("no date set"))
        .map(|l| l.3.concat())
        .collect();
    assert_eq!(undated, ["m-first", "m-second", "m-third"]);
    assert!(
        note.order
            .contains("next by its date, then those with no date, oldest first"),
        "{}",
        note.order
    );
}
