//! Issue #128, sentence 2: a record a machine sent opens no reply forecast. Your word on
//! a sender stands over the mark ingest put on its records, either way. Issue #234: such
//! a record is no reply either.

mod support;

use kernel::nouns::{Event, Time, Value};
use scoring::ledger::{Ledger, Status};
use scoring::observe::{Automated, REPLY};
use support::*;

/// A message marked as a machine's, such as your own out-of-office reply.
fn marked(mut e: Event) -> Event {
    e.fields.insert("automated".into(), Value::Bool(true));
    e.fields.insert(
        "automated_by".into(),
        Value::Text("Auto-Submitted: auto-replied".into()),
    );
    e
}

#[test]
fn a_message_a_machine_sent_opens_no_reply_forecast_unless_you_say_its_sender_is_a_person() {
    let world = world();
    let db = Folder::new("automated-opens");
    let stub = Stub::saying(0.6);
    let at = |h: i64| mon("10:00").plus(hours(h));

    let s = scoring(&world);
    let (opened, _) = deliver(
        &db,
        &s,
        &stub,
        &marked(sent("a1", at(0), "mail", MAYA)),
        at(0),
    );
    assert!(opened.is_empty(), "an automatic reply opens nothing");
    let (opened, _) = deliver(&db, &s, &stub, &sent("p1", at(1), "mail", MAYA), at(1));
    assert_eq!(opened.len(), 1, "a message you wrote opens its forecast");

    let person = scoring(&world).with_automated(Automated::new([(address(YOU), false)]));
    let (opened, _) = deliver(
        &db,
        &person,
        &stub,
        &marked(sent("a2", at(2), "mail", DAN)),
        at(2),
    );
    assert_eq!(opened.len(), 1, "you said the sender is a person");

    let machine = scoring(&world).with_automated(Automated::new([(address(YOU), true)]));
    let (opened, _) = deliver(
        &db,
        &machine,
        &stub,
        &sent("p2", at(3), "mail", PRIYA),
        at(3),
    );
    assert!(opened.is_empty(), "you said the sender is a machine");
}

/// What the one forecast about Maya stands at, and the records it cites.
fn standing(db: &Folder) -> (Status, Vec<String>) {
    let mut rows = Ledger::read(&db.db, Time::LATEST).unwrap().rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = rows.remove(0);
    let cites = row.cites.iter().map(|id| id.to_string()).collect();
    (row.status, cites)
}

fn yes() -> Status {
    Status::Value(Value::Text("yes".into()))
}

/// Issue #234, sentences 1 and 2.
#[test]
fn an_automatic_reply_settles_nothing_unless_you_say_its_sender_is_a_person() {
    let world = world();
    let stub = Stub::saying(0.6);
    let at = |h: i64| mon("10:00").plus(hours(h));
    let db = Folder::new("automated-reply");
    let s = scoring(&world);
    deliver(&db, &s, &stub, &sent("ask", at(0), "mail", MAYA), at(0));
    let away = marked(received("away", at(1), "mail", MAYA));
    deliver(&db, &s, &stub, &away, at(1));
    assert_eq!(standing(&db), (Status::Open, Vec::new()));

    // You say Maya's address is a person's: that message was her reply after all.
    let person = scoring(&world).with_automated(Automated::new([(address(MAYA), false)]));
    person.settle(&db.db, at(1)).unwrap();
    assert_eq!(standing(&db), (yes(), vec!["away".to_owned()]));

    // With the mark standing, the message she writes herself is her reply.
    let db = Folder::new("automated-then-reply");
    deliver(&db, &s, &stub, &sent("ask", at(0), "mail", MAYA), at(0));
    deliver(&db, &s, &stub, &away, at(1));
    let back = received("back", at(3), "mail", MAYA);
    deliver(&db, &s, &stub, &back, at(3));
    assert_eq!(standing(&db), (yes(), vec!["back".to_owned()]));
}

/// Issue #234, sentence 3: a forecast keeps the reading of the observer version its
/// set-up key names, so one already scored on an automatic reply keeps its score.
#[test]
fn a_forecast_opened_under_the_first_observer_version_is_still_read_by_it() {
    let world = world();
    let stub = Stub::saying(0.6);
    let at = |h: i64| mon("10:00").plus(hours(h));
    let db = Folder::new("automated-first-version");
    let mut first = scoring(&world);
    for key in &mut first.observer_keys {
        key.version = "1".into();
    }
    let ask = sent("ask", at(0), "mail", MAYA);
    let (opened, _) = deliver(&db, &first, &stub, &ask, at(0));
    let observer = opened[0].forecast.frame.setup.observer.clone().unwrap();
    assert_eq!(observer.version, "1");

    let now = scoring(&world);
    let away = marked(received("away", at(1), "mail", MAYA));
    deliver(&db, &now, &stub, &away, at(1));
    assert_eq!(standing(&db), (yes(), vec!["away".to_owned()]));
    let key = now.observer_keys.iter().find(|k| k.observer == REPLY);
    assert_eq!(key.unwrap().version, "2", "what opens now is a new set-up");
}
