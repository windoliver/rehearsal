//! Issue #128, sentence 2: person intake passes over a message a machine sent, so a
//! notice sender is never offered as a person and costs no naming call. Your word on a
//! sender stands over the mark, either way. Every address here is invented.
use gateway::{Content, Outcome};
use ingest::Senders;
use intake::Intake;
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, Time, Value};
use kernel::schema::Schema;
use store::Db;

fn message(db: &Db, id: &str, from: &str, automated: bool) {
    let mut fields = vec![
        ("sender_id".to_owned(), Value::Text(from.into())),
        ("source".to_owned(), Value::Text("mail".into())),
    ];
    if automated {
        fields.push(("automated".into(), Value::Bool(true)));
        fields.push(("automated_by".into(), Value::Text("List-Id".into())));
    }
    let mut e = Event::draft("message", Time(10), vec![], fields.into_iter().collect());
    e.id = id.into();
    e.recorded_at = Time(10);
    e.content_key = Some(id.into());
    db.append(LogId::Observed, Time(10), &[Row::Event(e)], None)
        .unwrap();
}

/// The people offered, and what the model was asked to name.
fn offered(db: &Db) -> (Vec<String>, Vec<Content>) {
    let mut named = Vec::new();
    let drafts = Intake::open(db, Schema::default(), Time(100))
        .unwrap()
        .discover_with(|request| {
            named.extend(request.content);
            Ok(Outcome::Failed(vec![]))
        })
        .unwrap();
    (
        drafts.drafts.into_iter().map(|d| d.input.from).collect(),
        named,
    )
}

#[test]
fn a_notice_sender_is_not_offered_as_a_person_until_you_say_it_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    for n in 0..3 {
        message(&db, &format!("n{n}"), "builds@code.test", true);
    }
    for n in 0..2 {
        message(&db, &format!("p{n}"), "rae@example.org", false);
    }
    let named = |record: &str, sender: &str| vec![Content::record("mail".into(), record, sender)];
    assert_eq!(
        offered(&db),
        (
            vec!["rae@example.org".to_owned()],
            named("p0", "rae@example.org")
        )
    );

    let senders = Senders::open(&db).unwrap();
    senders
        .overrule("builds@code.test", Some(false), Time(20))
        .unwrap();
    senders
        .overrule("Rae@Example.org", Some(true), Time(20))
        .unwrap();
    assert_eq!(
        offered(&db),
        (
            vec!["builds@code.test".to_owned()],
            named("n0", "builds@code.test")
        )
    );
}
