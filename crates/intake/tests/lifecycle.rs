//! #23, builds 1 and 3–7. Real logs and a real engine, no model endpoint.
use intake::{Intake, Interview, Profile};
use kernel::api::{Cut, LogId, Row, Store};
use kernel::engine::{Forms, Frame, simulate_run};
use kernel::ledger::SetupKey;
use kernel::nouns::{Change, Choice, Event, Time, Value};
use kernel::schema::Schema;
use privacy::erase::{Subject, erase};
use serde_json::json;
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use store::Db;

fn open(db: &Db) -> Intake<'_> {
    Intake::open(db, Schema::default(), Time(100)).unwrap()
}

fn number() -> Interview {
    serde_json::from_value(json!({
        "mode":"number","name":"Aurora","kind":"vendor","sentence":"A vendor that quotes a renewal.",
        "answers":["annual increase","3","15","8","80"]
    })).unwrap()
}

#[test]
fn only_confirmation_publishes_a_wider_assumption() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let i = open(&db);
    let mut wrong = number();
    wrong.answers[3] = "21".into();
    assert!(i.propose(wrong).is_err());
    let draft = i.propose(number()).unwrap();
    assert_eq!(
        db.read(
            LogId::Proposed,
            &Cut {
                recorded_at: Time(100)
            }
        )
        .unwrap()
        .rows
        .len(),
        1
    );
    assert!(i.world().entities.is_empty());
    assert!(
        db.projections()
            .unwrap()
            .tables
            .keys()
            .all(|k| !k.contains("vendor"))
    );
    assert_eq!(fs::read_dir(dir.path().join("kinds")).unwrap().count(), 0);
    let mut i = open(&db);
    i.confirm(&draft.id).unwrap();
    assert!(i.confirm(&draft.id).is_err());
    let p = &i.profiles["aurora"];
    let r = p.range.as_ref().unwrap();
    assert!(r.low < 3. && r.high > 15.);
    assert_eq!((r.best, r.sure), (8., 0.8));
    assert_eq!(p.entity.stated["estimate"], Value::Number(8.));
    assert!(open(&db).drafts().unwrap().is_empty());
}

/// Small talk says nothing of how somebody works with you, so a person needs no exchange.
#[test]
fn a_person_needs_no_exchange_and_one_begun_is_finished() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let person = |exchange: [&str; 3]| -> Interview {
        let [said, when, then] = exchange;
        serde_json::from_value(json!({"mode":"person","name":"Tomas Berg","kind":"person",
            "sentence":"Tomas looks after the lock.",
            "answers":[said, when, then, "tomas@example.org", "chat"]}))
        .unwrap()
    };
    let i = open(&db);
    let begun = i.propose(person(["We spoke about the lock", "", ""]));
    assert!(
        begun.is_err(),
        "an exchange needs when it was and what they did"
    );
    let whole = i.propose(person(["I asked for a date", "When I asked", "Gave one"]));
    assert!(whole.is_ok(), "a real one still counts: {whole:?}");
    let draft = i.propose(person(["", "", ""])).unwrap();
    let mut i = open(&db);
    i.confirm(&draft.id).unwrap();
    assert_eq!(i.profiles["tomas-berg"].name, "Tomas Berg");
    let beliefs = db
        .read(
            LogId::Beliefs,
            &Cut {
                recorded_at: Time(200),
            },
        )
        .unwrap();
    assert!(
        beliefs.rows.is_empty(),
        "no statement is made of nothing: {:?}",
        beliefs.rows
    );
}

#[test]
fn new_file_versions_preserve_the_world_of_a_recorded_run_even_in_one_second() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = open(&db);
    let d = i.propose(number()).unwrap();
    i.confirm(&d.id).unwrap();
    let frame = Frame {
        as_of: Time(100),
        recorded_at: Time(100),
        horizon: Time(110),
        seed: 42,
        setup: SetupKey {
            template: "yours/change".into(),
            observer: None,
            behaviours: vec![],
            model: None,
            prompts: None,
        },
    };
    let choice = Choice {
        template: "yours/wait".into(),
        subject: "aurora".into(),
        change: Change::Nothing,
    };
    let before = i.world();
    let run = simulate_run(&before, &Forms::new(), &[], &frame, &choice, 0).unwrap();
    let seq = db.record_run(&frame, &choice, 0, Time(100)).unwrap();
    let kind = dir.path().join("kinds/vendor.yaml");
    let entity = dir.path().join("kinds/entity-aurora.yaml");
    let old = fs::read_to_string(&kind).unwrap();
    fs::write(&kind, old.replace("quotes a renewal", "has a deadline")).unwrap();
    fs::write(
        &entity,
        fs::read_to_string(&entity)
            .unwrap()
            .replace("Aurora", "Borealis"),
    )
    .unwrap();
    for _ in 0..2 {
        let next = open(&db);
        assert_eq!(next.world().schema.kinds[&"yours/vendor".into()].version, 2);
        assert_eq!(next.profiles["aurora"].name, "Borealis");
        let past = next.world_for_run(seq).unwrap();
        assert_eq!(before.entities, past.entities);
        assert_eq!(before.schema, past.schema);
        assert_eq!(
            simulate_run(&past, &Forms::new(), &[], &frame, &choice, 0).unwrap(),
            run
        );
    }
    fs::write(kind, "kind: vendor\nattributes: {oops: {type: number}}").unwrap();
    assert!(Intake::open(&db, Schema::default(), Time(101)).is_err());
}

fn record(db: &Db, id: &str, fields: &[(&str, &str)]) {
    let mut e = Event::draft(
        "message",
        Time(10),
        vec![],
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), Value::Text(v.to_string())))
            .collect(),
    );
    e.id = id.into();
    e.recorded_at = Time(10);
    e.content_key = Some(id.into());
    db.append(LogId::Observed, Time(10), &[Row::Event(e)], None)
        .unwrap();
}

#[test]
fn both_sides_of_a_direct_exchange_count_but_not_the_owner_or_a_group_copy() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    for (id, to) in [
        ("sent", vec!["rae@example.org"]),
        ("group", vec!["rae@example.org", "tom@example.org"]),
    ] {
        let mut e = Event::draft(
            "message",
            Time(10),
            vec![],
            [
                ("sender_id".into(), Value::Text("me@example.org".into())),
                ("is_from_self".into(), Value::Bool(true)),
                (
                    "recipients".into(),
                    Value::Text(json!({"to":to,"cc":[]}).to_string()),
                ),
                ("source".into(), Value::Text("mail".into())),
            ]
            .into(),
        );
        e.id = id.into();
        e.recorded_at = Time(10);
        e.content_key = Some(id.into());
        db.append(LogId::Observed, Time(10), &[Row::Event(e)], None)
            .unwrap();
    }
    record(
        &db,
        "reply",
        &[("sender_id", "rae@example.org"), ("source", "mail")],
    );
    record(&db, "other", &[("sender_id", "tom@example.org")]);
    // Voice numbering starts over in each recording.
    for id in ["meeting:abc", "meeting:def"] {
        record(&db, id, &[("sender_id", "speaker 1"), ("thread_id", id)]);
    }
    let items = open(&db).discover().unwrap().drafts;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].input.from, "rae@example.org");
    assert_eq!(items[0].count, 2);
    assert_eq!(items[0].sources, ["mail"]);
    assert_eq!(items[0].input.sentence, "2 messages");

    // What a calendar sent for Rae is a record, and no message of theirs.
    for (id, subject) in [
        ("yes", "Accepted: Harbour walk"),
        ("off", "Canceled: Harbour walk"),
    ] {
        let from = ("sender_id", "rae@example.org");
        record(&db, id, &[from, ("subject", subject), ("source", "mail")]);
    }
    let items = open(&db).discover().unwrap().drafts;
    assert_eq!(items[0].count, 4);
    assert_eq!(items[0].input.sentence, "2 messages");
}

#[test]
fn a_person_is_described_by_what_you_said_and_not_by_an_old_count() {
    let about = |description: &str| {
        let profile = serde_json::from_value::<Profile>(json!({
            "name": "Rae", "description": description,
            "entity": {"id": "rae", "kind": "people/person", "keys": {}}
        }));
        profile.unwrap().about().to_owned()
    };
    for count in [
        "1 message",
        "52 messages",
        "Recurring person in 6 records",
        "12 turns · speaker in this transcript only",
        "Only receives your messages. A list or a group?",
    ] {
        assert_eq!(about(count), "", "{count}");
    }
    assert_eq!(
        about("Harbour team · rae@example.org · 52 messages"),
        "Harbour team · rae@example.org"
    );
    for yours in [
        "Rae books the harbour.",
        "Answers messages",
        "Sends 12 messages a day · on call",
    ] {
        assert_eq!(about(yours), yours);
    }
}

#[test]
fn recurrence_counts_once_per_record_and_ignore_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let fields = [
        ("sender_id", "opal@example.test"),
        ("name", "Unmapped"),
        ("counterparty", "Cloud Bakery"),
    ];
    record(&db, "a", &fields);
    assert!(open(&db).discover().unwrap().drafts.is_empty());
    record(&db, "b", &fields);
    let i = open(&db);
    let proposals = i.discover().unwrap().drafts;
    assert_eq!(proposals.len(), 3);
    assert!(proposals.iter().all(|p| p.count == 2));
    assert!(
        proposals
            .iter()
            .any(|p| p.unclassified && p.input.name == "Unmapped")
    );
    let p = proposals
        .iter()
        .find(|p| p.input.name == "opal@example.test")
        .unwrap();
    i.ignore(&p.id).unwrap();
    record(&db, "c", &fields);
    let again = open(&db).discover().unwrap().drafts;
    assert_eq!(again.len(), 2);
    assert!(again.iter().all(|p| p.count == 3));
    assert!(!again.iter().any(|x| x.id == p.id));
}

#[test]
fn one_signal_and_a_shared_name_are_insufficient_then_confirm_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let folder = dir.path().join("kinds");
    fs::write(folder.join("person.yaml"),"kind: yours/person\nversion: 1\nabout: A colleague, such as a reviewer\nkeys: [email, handle]\n").unwrap();
    for id in ["one", "two"] {
        fs::write(folder.join(format!("{id}.yaml")),format!("name: Iris\nentity:\n  id: {id}\n  kind: yours/person\n  keys: {{email: shared@example.test, handle: {id}}}\n")).unwrap();
    }
    let mut i = open(&db);
    assert!(i.merges().unwrap().is_empty());
    for id in ["one", "two"] {
        record(
            &db,
            id,
            &[
                ("sender_id", id),
                ("thread_id", id),
                ("recipients", r#"{"to":["third@example.test"],"cc":[]}"#),
            ],
        );
    }
    let proposals = i.merges().unwrap();
    assert_eq!(proposals.len(), 1);
    let links = ingest::Identities::open(&db).unwrap();
    assert_eq!(links.entity_of("two").unwrap().unwrap().as_str(), "two");
    let m = i.merge(&proposals[0].id).unwrap();
    assert_eq!(links.entity_of("two").unwrap().unwrap().as_str(), "one");
    assert_eq!(open(&db).world().entities.len(), 1);
    i.undo(&m).unwrap();
    assert_eq!(links.entity_of("two").unwrap().unwrap().as_str(), "two");
    assert_eq!(links.versions("two").unwrap().len(), 3);
    assert_eq!(open(&db).world().entities.len(), 2);
}

#[test]
fn links_are_qualitative_and_only_connect_confirmed_entities() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = open(&db);
    let link: Interview = serde_json::from_value(
        json!({"mode":"link","name":"Supplies","sentence":"A renewal affects the budget.",
        "from":"aurora","to":"budget","answers":["up","strong"]}),
    )
    .unwrap();
    assert!(i.propose(link.clone()).is_err());
    for name in ["Aurora", "Budget"] {
        let mut input = number();
        input.name = name.into();
        let d = i.propose(input).unwrap();
        i.confirm(&d.id).unwrap();
    }
    let d = i.propose(link).unwrap();
    assert!(i.world().relations.is_empty());
    i.confirm(&d.id).unwrap();
    let i = open(&db);
    assert_eq!(i.world().relations.len(), 1);
    assert_eq!(i.profiles["aurora"].links[0].strength, "strong");
}

#[test]
fn the_model_can_only_name_and_group_observed_counts() {
    use gateway::{Content, Kind, Outcome};
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    for id in ["a", "b"] {
        record(&db, id, &[("name", "Kite"), ("source", "work")]);
    }
    let i = open(&db);
    i.propose(number()).unwrap();
    assert_eq!(intake::naming_prompt().kind, Kind::Extraction);
    let results = i
        .discover_with(|request| {
            assert!(request.tools.is_empty());
            assert_eq!(
                request.content,
                vec![Content::record("work".into(), "a", "Kite")]
            );
            // A stored response. The model cannot override a count or a kind.
            let reply =
                serde_json::from_str(r#"{"name":"Kite Studio","group":"Studios"}"#).unwrap();
            Ok(Outcome::Value(reply))
        })
        .unwrap()
        .drafts;
    assert_eq!(results.len(), 1);
    assert!(results[0].unclassified && results[0].count == 2);
    assert_eq!(results[0].input.name, "Kite Studio");
    assert!(results[0].input.sentence.contains("Studios"));
}

#[test]
fn forecasts_are_tagged_only_while_merged_and_survive_undo() {
    use kernel::ledger::{Forecast, Origin};
    use kernel::questions::{Distribution, QuestionTemplate};
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let folder = dir.path().join("kinds");
    fs::write(folder.join("person.yaml"),"kind: yours/person\nabout: A colleague, such as a reviewer\nkeys: [email, phone, handle]\n").unwrap();
    for id in ["one", "two"] {
        fs::write(folder.join(format!("{id}.yaml")),format!("name: {id}\nentity:\n  id: {id}\n  kind: yours/person\n  keys: {{email: match@example.test, phone: shared, handle: {id}}}\n")).unwrap();
    }
    let mut i = open(&db);
    let forecast = |seed| {
        let at = Time(100);
        let template:QuestionTemplate=serde_json::from_value(json!({"question":"yours/reply-v1","about":"yours/person","answer":{"outcomes":["yes","no"]},"horizon":"1d","observer":"scoring/reply","controlled_by":"others"})).unwrap();
        let frame = Frame {
            as_of: at,
            recorded_at: at,
            horizon: Time(101),
            seed,
            setup: SetupKey {
                template: template.question.clone(),
                observer: None,
                behaviours: vec![],
                model: None,
                prompts: None,
            },
        };
        let f = Forecast::new(
            template.fill("one".into(), at, vec![]),
            frame,
            Distribution::Outcomes([("yes".into(), 0.5), ("no".into(), 0.5)].into()),
            Origin::Shadow,
            at,
        );
        db.append(LogId::Ledger, at, &[Row::Forecast(f.clone())], None)
            .unwrap();
        f.id.to_string()
    };
    forecast(1);
    let m = i.merge(&i.merges().unwrap()[0].id).unwrap();
    let during = forecast(2);
    i.undo(&m).unwrap();
    forecast(3);
    let tags: Vec<String> = db
        .read_sql(|c| {
            c.prepare("SELECT forecast FROM intake_tags")?
                .query_map([], |r| r.get(0))?
                .collect()
        })
        .unwrap();
    assert_eq!(tags, [during]);
    assert_eq!(
        db.read(
            LogId::Ledger,
            &Cut {
                recorded_at: Time(100)
            }
        )
        .unwrap()
        .rows
        .len(),
        3
    );
}

#[test]
fn a_later_account_or_self_mark_retracts_earlier_senders_before_naming() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    for (id, who) in [("a", "Sam"), ("b", "Alias"), ("c", "Second")] {
        for n in 0..2 {
            record(
                &db,
                &format!("{id}{n}"),
                &[("sender_id", who), ("source", "chat")],
            );
        }
    }
    let mut i = open(&db);
    let old = i.discover().unwrap().drafts;
    assert_eq!(old.len(), 3);
    let mut e = Event::draft(
        "message",
        Time(20),
        vec![],
        [
            ("sender_id".into(), Value::Text(" ALIAS ".into())),
            ("is_from_self".into(), Value::Bool(true)),
            (
                "seen_via".into(),
                Value::Text(
                    json!([
                        {"source":"work","account_id":"other"},
                        {"source":"mail","account_id":" SAM "}
                    ])
                    .to_string(),
                ),
            ),
        ]
        .into(),
    );
    e.id = "later".into();
    e.recorded_at = Time(20);
    db.append(LogId::Observed, Time(20), &[Row::Event(e)], None)
        .unwrap();
    // A second delivery of the same record leaves the first envelope intact.
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO ingest_lines(record,source,account,native) VALUES('later','copy','SECOND','42')",
            [],
        )
    }).unwrap();
    assert!(
        i.discover_with(|_| panic!("asked to name the owner"))
            .unwrap()
            .drafts
            .is_empty()
    );
    for d in old {
        assert!(
            i.confirm(&d.id)
                .unwrap_err()
                .to_string()
                .contains("records changed")
        );
    }
}

#[test]
fn a_reply_releases_a_held_address_and_invalidates_the_old_team_choice() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    for kind in ["person", "team"] {
        fs::write(dir.path().join(format!("kinds/{kind}.yaml")),
            format!("kind: yours/{kind}\nversion: 1\nabout: A contact, such as a reviewer\nkeys: [email]\n")).unwrap();
    }
    for id in ["one", "two"] {
        let mut e = Event::draft(
            "message",
            Time(10),
            vec![],
            [
                ("sender_id".into(), Value::Text("me".into())),
                ("is_from_self".into(), Value::Bool(true)),
                (
                    "recipients".into(),
                    Value::Text(json!({"to":["Rae@example.org"]}).to_string()),
                ),
                ("source".into(), Value::Text("mail".into())),
            ]
            .into(),
        );
        e.id = id.into();
        e.recorded_at = Time(10);
        e.content_key = Some(id.into());
        db.append(LogId::Observed, Time(10), &[Row::Event(e)], None)
            .unwrap();
    }
    let mut i = open(&db);
    let held = i.discover().unwrap().drafts.pop().unwrap();
    assert_eq!(held.input.kind, "yours/team");
    assert_eq!(
        held.input.sentence,
        "Only receives your messages. A list or a group?"
    );
    record(
        &db,
        "reply",
        &[("sender_id", "rae@example.org"), ("source", "chat")],
    );
    let person = i.discover().unwrap().drafts.pop().unwrap();
    assert_eq!(person.input.kind, "yours/person");
    assert_eq!(person.count, 3);
    assert!(i.confirm(&held.id).is_err());
    i.confirm(&person.id).unwrap();
    assert_eq!(i.profiles["rae-example-org"].sources, ["chat", "mail"]);
}

/// A page or a scheduled job may open the cards at any moment of an erasure, and each
/// opening stores what it finds in `kinds/`. One that read the person's file after their
/// rows were erased, and before the file was gone, brought them back (seen in issue 334).
#[test]
fn a_person_forgotten_while_the_cards_are_opened_stays_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let kinds = dir.path().join("kinds");
    fs::write(
        kinds.join("contact.yaml"),
        "kind: contact\nabout: Someone you write to, such as Rae\nkeys: [email]\n",
    )
    .unwrap();
    let people = ["ana", "ben", "cy", "dee", "eli", "fay"];
    for id in people {
        fs::write(
            kinds.join(format!("{id}.yaml")),
            format!(
                "name: {id}\nentity: {{id: {id}, kind: yours/contact, \
                 keys: {{email: {id}@example.org}}, stated: {{}}}}\n"
            ),
        )
        .unwrap();
    }
    assert_eq!(open(&db).profiles.len(), people.len());
    // An erasure rewrites each snapshot, so these make it last while the cards are opened.
    for at in 1..=3 {
        db.snapshot(Time(at)).unwrap();
    }
    for id in people {
        let done = AtomicBool::new(false);
        let (erased, opened) = thread::scope(|on| {
            let page = on.spawn(|| {
                let mut opened = 0;
                while !done.load(Ordering::SeqCst) {
                    open(&db);
                    opened += 1;
                }
                opened
            });
            let erased = erase(&db, &Subject::Person(vec![id.into()]), Time(100));
            done.store(true, Ordering::SeqCst);
            (erased.unwrap(), page.join().unwrap())
        });
        assert!(opened > 0, "the cards were opened beside the erasure");
        assert_eq!(erased.files, [format!("kinds/{id}.yaml")]);
        assert!(erased.left.is_empty(), "{id}: {:?}", erased.left);
        assert!(!open(&db).profiles.contains_key(id), "{id} is back");
    }
}
