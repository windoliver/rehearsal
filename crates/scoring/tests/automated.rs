//! Issue #128, sentence 2: a record a machine sent opens no reply forecast. Your word on
//! a sender stands over the mark ingest put on its records, either way.

mod support;

use kernel::nouns::{Event, Value};
use scoring::observe::Automated;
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
