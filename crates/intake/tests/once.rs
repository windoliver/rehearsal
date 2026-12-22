//! Issue 332: a sender is suggested from the second message on, so a small import can leave
//! no one to suggest. The senders who wrote once are then counted for you to pick from, with
//! the reason. Real logs, no model, and every address here is invented.
use intake::Intake;
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, Time, Value};
use kernel::schema::Schema;
use std::fs;
use store::{Db, Target};

fn open(db: &Db) -> Intake<'_> {
    Intake::open(db, Schema::default(), Time(100)).unwrap()
}

fn folder() -> (tempfile::TempDir, Db) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    fs::write(
        dir.path().join("kinds/person.yaml"),
        "kind: yours/person\nversion: 1\nabout: A colleague, such as a reviewer\nkeys: [email]\n",
    )
    .unwrap();
    (dir, db)
}

fn message(db: &Db, id: &str, from: &str, more: &[(&str, Value)]) {
    let mut fields = vec![
        ("sender_id".to_owned(), Value::Text(from.into())),
        ("source".to_owned(), Value::Text("mail".into())),
    ];
    fields.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
    let mut e = Event::draft("message", Time(10), vec![], fields.into_iter().collect());
    e.id = id.into();
    e.recorded_at = Time(10);
    e.content_key = Some(id.into());
    db.append(LogId::Observed, Time(10), &[Row::Event(e)], None)
        .unwrap();
}

/// How many are suggested, the reason when no one is, and who wrote once.
fn counted(db: &Db) -> (usize, String, Vec<String>) {
    let counts = open(db).current_counts().unwrap();
    let once = counts.once;
    let from = once.senders.into_iter().map(|d| d.input.from).collect();
    (counts.drafts.len(), once.why.to_owned(), from)
}

fn id_of(db: &Db, from: &str) -> String {
    let once = open(db).current_counts().unwrap().once.senders;
    once.into_iter().find(|d| d.input.from == from).unwrap().id
}

const EACH: &str = "Each sender wrote once";
const OTHER: &str = "Every other sender wrote once";

#[test]
fn three_senders_with_one_message_each_are_yours_to_pick_and_nothing_is_added_before() {
    let (_dir, db) = folder();
    for who in ["maya@example.org", "dan@example.org", "noor@example.org"] {
        message(&db, who, who, &[]);
    }
    message(
        &db,
        "digest",
        "digest@example.net",
        &[("automated", Value::Bool(true))],
    );
    // You wrote this one, so its reader is no sender.
    let to = Value::Text(r#"{"to":["eli@example.org"],"cc":[]}"#.into());
    let sent = [("is_from_self", Value::Bool(true)), ("recipients", to)];
    message(&db, "sent", "sam@example.com", &sent);
    // A voice in a recording is no sender either.
    let meeting = [("thread_id", Value::Text("meeting:a".into()))];
    message(&db, "voice", "speaker 1", &meeting);

    let all = ["dan@example.org", "maya@example.org", "noor@example.org"].map(str::to_owned);
    assert_eq!(counted(&db), (0, EACH.into(), all.to_vec()));
    assert!(open(&db).discover().unwrap().drafts.is_empty());
    assert!(open(&db).drafts().unwrap().is_empty(), "none is stored");
    assert!(open(&db).profiles.is_empty());

    let entity = open(&db)
        .confirm_with_entity(&id_of(&db, "maya@example.org"))
        .unwrap()
        .unwrap();
    assert_eq!(open(&db).profiles[&entity].sources, ["mail"]);
    open(&db).ignore(&id_of(&db, "dan@example.org")).unwrap();
    assert_eq!(counted(&db), (0, EACH.into(), vec![all[2].clone()]));

    // From the second message on, as before.
    message(&db, "again", "noor@example.org", &[]);
    assert_eq!(counted(&db), (1, String::new(), vec![]));
    // One you ignored stays away.
    message(&db, "dan again", "dan@example.org", &[]);
    assert_eq!(counted(&db).0, 1);
}

#[test]
fn a_sender_who_recurs_is_reviewed_first_and_a_known_one_leaves_the_rest_out() {
    let (_dir, db) = folder();
    for (id, who) in [
        ("offer 1", "shop@example.net"),
        ("offer 2", "shop@example.net"),
        ("one", "maya@example.org"),
    ] {
        message(&db, id, who, &[]);
    }
    assert_eq!(counted(&db), (1, String::new(), vec![]));
    let shop = open(&db).discover().unwrap().drafts.remove(0);
    assert_eq!(shop.input.from, "shop@example.net");

    // No one is left to suggest, and the shop did write twice.
    open(&db).ignore(&shop.id).unwrap();
    let maya = vec!["maya@example.org".to_owned()];
    assert_eq!(counted(&db), (0, OTHER.into(), maya));

    // Someone in World who writes often: this is a mailbox, not a small import.
    message(&db, "two", "maya@example.org", &[]);
    let maya = open(&db).discover().unwrap().drafts.remove(0);
    open(&db).confirm(&maya.id).unwrap();
    message(&db, "noor", "noor@example.org", &[]);
    assert_eq!(counted(&db), (0, String::new(), vec![]));
}

/// A mail says "Maya Lin <mlin@example.org>". World offered to add "Mlin".
#[test]
fn a_sender_is_offered_by_the_name_their_mail_gives() {
    let (_dir, db) = folder();
    let named = |name: &str| [("sender_name", Value::Text(name.into()))];
    message(&db, "one", "mlin@example.org", &named("Maya Lin"));
    let once = open(&db).current_counts().unwrap().once.senders;
    assert_eq!(
        (&*once[0].input.name, &*once[0].input.from),
        ("Maya Lin", "mlin@example.org")
    );
    // Whoever writes twice too, and by the name of their newest message that gives one.
    message(&db, "two", "mlin@example.org", &named("Maya Lin-Ortiz"));
    message(&db, "three", "mlin@example.org", &[]);
    message(&db, "four", "mlin@example.org", &named("Maya\u{7}"));
    let drafts = open(&db).current_counts().unwrap().drafts;
    assert_eq!(drafts.len(), 1);
    assert_eq!(
        (&*drafts[0].input.name, &*drafts[0].input.from),
        ("Maya Lin-Ortiz", "mlin@example.org")
    );
}

/// A suggestion that lost a record to an erasure is a sender who wrote once.
#[test]
fn an_older_draft_of_the_same_sender_does_not_block_the_pick() {
    let (_dir, db) = folder();
    for id in ["one", "two"] {
        message(&db, id, "maya@example.org", &[]);
    }
    assert_eq!(open(&db).discover().unwrap().drafts.len(), 1);
    db.erase(&Target::Records(["two".into()].into())).unwrap();
    let id = id_of(&db, "maya@example.org");
    assert!(open(&db).confirm_with_entity(&id).unwrap().is_some());
}
