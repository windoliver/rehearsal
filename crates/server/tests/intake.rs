mod support;
use serde_json::{Value, json};
use server::context_items::ContextItems;
use std::fs;
use support::*;

fn validate(name: &str, view: &Value) {
    let schema: Value = serde_json::from_str(
        &fs::read_to_string(format!("../../web/schema/{name}.schema.json")).unwrap(),
    )
    .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    if let Some(e) = validator.iter_errors(view).next() {
        panic!("{e} at {} in {view}", e.instance_path())
    }
}

#[test]
fn card_and_context_share_content_and_restrict_it_before_reading() {
    let root = folder("intake-card");
    let running = start_with(
        &root,
        vec![server::intake_routes::routes(ContextItems::Absent)],
        vec![],
    );
    let call = |method, path, body: Value| {
        let (code, v) = send_json(running.info(), method, path, &body);
        assert_eq!(code, 200, "{path} {v}");
        v
    };
    let input = json!({"mode":"person","name":"Opal","kind":"person","sentence":"The reviewer on Aurora.",
        "answers":["We discussed the release yesterday.","the schedule slips","asks for a written plan","opal@example.test","work"]});
    let d = call("POST", "/intake", json!({"action":"draft","input":input}));
    let world = call("GET", "/view/world", Value::Null);
    validate("world", &world);
    assert_eq!(world["panels"]["graph"]["data"]["nodes"], json!([]));
    assert_ne!(
        send_json(running.info(), "GET", "/view/entity/opal", &Value::Null).0,
        200
    );
    call("POST", "/intake", json!({"action":"confirm","id":d["id"]}));
    let card = call("GET", "/view/entity/opal", Value::Null);
    validate("entity", &card);
    let row = &card["panels"]["beliefs"]["data"]["rows"][0];
    assert_eq!(row["confidence"], 0.6);
    assert_eq!(row["then"], "asks for a written plan");
    let context = || call("POST", "/context", json!({"entity":"Opal"}));
    assert_eq!(
        context(),
        json!(format!(
            "{}/world/person/opal",
            running.info().url.trim_end_matches('/')
        ))
    );
    server::settings::set(&root, "endpoints.work", "hosted").unwrap();
    let text = context();
    assert!(
        text.as_str()
            .unwrap()
            .contains(row["then"].as_str().unwrap()),
        "{text}"
    );
    assert!(!text.as_str().unwrap().contains("We discussed"));
    call(
        "POST",
        "/intake",
        json!({"action":"edit","entity":"opal","id":row["id"],"when":"the schedule slips","then":"asks for a call"}),
    );
    let card = call("GET", "/view/entity/opal", Value::Null);
    let rows = &card["panels"]["beliefs"]["data"]["rows"];
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["then"], "asks for a call");
    assert!(
        fs::read_to_string(root.join("kinds/entity-opal.yaml"))
            .unwrap()
            .contains("asks for a call")
    );
    call(
        "POST",
        "/intake",
        json!({"action":"delete","entity":"opal","id":rows[0]["id"]}),
    );
    let card = call("GET", "/view/entity/opal", Value::Null);
    assert_eq!(card["panels"]["beliefs"]["data"]["rows"], json!([]));
    assert_eq!(
        memory::Memory::open(running.shared().db())
            .unwrap()
            .cards(&"opal".into())
            .unwrap()
            .len(),
        3
    );
    running.stop();
}

#[test]
fn an_edit_of_only_capitals_or_punctuation_keeps_the_row_in_its_new_wording() {
    let root = folder("intake-wording");
    let running = start_with(
        &root,
        vec![server::intake_routes::routes(ContextItems::Absent)],
        vec![],
    );
    let call = |method, path, body: Value| {
        let (code, v) = send_json(running.info(), method, path, &body);
        assert_eq!(code, 200, "{path} {v}");
        v
    };
    let input = json!({"mode":"person","name":"Opal","kind":"person","sentence":"The reviewer on Aurora.",
        "answers":["We discussed the release yesterday.","the schedule slips","asks for a written plan","opal@example.test","work"]});
    let d = call("POST", "/intake", json!({"action":"draft","input":input}));
    call("POST", "/intake", json!({"action":"confirm","id":d["id"]}));
    let rows = || {
        call("GET", "/view/entity/opal", Value::Null)["panels"]["beliefs"]["data"]["rows"].clone()
    };
    for (when, then) in [
        ("the schedule slips", "Asks for a written plan"),
        ("the schedule slips", "Asks for a written plan."),
        ("The schedule slips", "Asks for a written plan."),
        // Back to the first wording, whose row is closed by now.
        ("the schedule slips", "asks for a written plan"),
    ] {
        let id = rows()[0]["id"].clone();
        call(
            "POST",
            "/intake",
            json!({"action":"edit","entity":"opal","id":id,"when":when,"then":then}),
        );
        let rows = rows();
        assert_eq!(rows.as_array().unwrap().len(), 1, "{when}, {then}: {rows}");
        assert_eq!(
            (&rows[0]["when"], &rows[0]["then"]),
            (&json!(when), &json!(then))
        );
        // The screen waits for the edited row to leave the card, so the new one has its own id.
        assert_ne!(rows[0]["id"], id);
    }
    running.stop();
}

#[test]
fn hygiene_is_per_attribute_and_opening_world_is_not_a_model_read() {
    let root = folder("intake-hygiene");
    let clock = clock();
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::intake_routes::routes(ContextItems::Absent),
    ]));
    let file = root.join("kinds/project.yaml");
    let mut text =
        "kind: project\nabout: A deadline, such as the Aurora release\nattributes:\n".to_string();
    for n in 0..11 {
        text.push_str(&format!(
            "  field{n}: {{type: text, about: 'A milestone, e.g. stage {n}'}}\n"
        ));
    }
    fs::write(&file, &text).unwrap();
    let notes = || {
        let (code, v) = send_json(running.info(), "GET", "/view/world", &Value::Null);
        assert_eq!(code, 200, "{v}");
        validate("world", &v);
        v["panels"]["kinds"]["data"]["items"][0]["notes"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(notes(), 1);
    clock.advance(kernel::nouns::Span(30 * 86400));
    assert_eq!(notes(), 12);
    text.push_str("  fresh: {type: text, about: 'A new stage, e.g. review'}\n");
    fs::write(&file, text).unwrap();
    assert_eq!(notes(), 12);
    running.stop();
}

#[test]
fn one_restricted_episode_blocks_even_an_otherwise_shareable_card_and_its_items() {
    use memory::{Claim, Episode, Goal, Line, Memory};
    use server::context_items::{Item, Owner, State};
    let root = folder("intake-evidence");
    let items = ContextItems::Registered(|_, entity| {
        Ok(vec![
            Item {
                entity: entity.clone(),
                owner: Owner::You,
                state: State::Open,
                sentence: "Check the cover.".into(),
            },
            Item {
                entity: entity.clone(),
                owner: Owner::Them,
                state: State::Open,
                sentence: "Bring the proofs.".into(),
            },
            Item {
                entity: entity.clone(),
                owner: Owner::Unnamed,
                state: State::Maybe,
                sentence: "Find a printer.".into(),
            },
        ])
    });
    let running = start_with(&root, vec![server::intake_routes::routes(items)], vec![]);
    let shared = running.shared();
    let now = shared.now();
    let folder = root.join("kinds");
    fs::write(
        folder.join("person.yaml"),
        "kind: person\nabout: A reviewer, e.g. Sky\n",
    )
    .unwrap();
    fs::write(
        folder.join("sky.yaml"),
        "name: Sky\nentity: {id: sky, kind: yours/person}\nsources: [personal]\n",
    )
    .unwrap();
    server::settings::set(&root, "endpoints.personal", "hosted").unwrap();
    let context = || send_json(running.info(), "POST", "/context", &json!({"entity":"sky"})).1;
    let text = context();
    assert!(
        text.as_str().unwrap().contains("Bring the proofs."),
        "{text}"
    );
    let m = Memory::open(shared.db()).unwrap();
    let quote = "I want a proof by Monday.";
    let e = Episode {
        id: "proof".into(),
        thread: "print".into(),
        about: vec!["sky".into()],
        importance: 0.4,
        lines: vec![Line {
            record: "r1".into(),
            source: "work".into(),
            at: now,
            from: "sky".into(),
            text: quote.into(),
        }],
    };
    m.store_episode(&e, now).unwrap();
    m.state_goal(
        &Goal {
            about: "sky".into(),
            goal: "Check the proof".into(),
            quote: quote.into(),
            record: "r1".into(),
            said_at: now,
        },
        now,
    )
    .unwrap();
    m.propose(
        &Claim {
            about: "sky".into(),
            situation: "the artwork is ready".into(),
            behaviour: "asks for a printed proof".into(),
        },
        &["r1".into()],
        now,
    )
    .unwrap();
    let (code, card) = send_json(running.info(), "GET", "/view/entity/sky", &Value::Null);
    assert_eq!(code, 200, "{card}");
    validate("entity", &card);
    let row = &card["panels"]["beliefs"]["data"]["rows"][0];
    let state = &row["state"]["text"];
    assert_eq!(state[0], "Candidate · expires ");
    assert!(state[1]["on"].is_string(), "{state}");
    let citation = &row["citations"][0];
    assert!(citation[0]["on"].is_string(), "{citation}");
    assert!(citation[1].as_str().unwrap().contains(quote));
    assert_eq!(
        context(),
        json!(format!(
            "http://127.0.0.1:{}/world/person/sky",
            running.info().port
        ))
    );
    server::settings::set(&root, "endpoints.work", "hosted").unwrap();
    let text = context();
    for expected in [
        "Check the cover.",
        "Bring the proofs.",
        quote,
        "Check the proof",
        "asks for a printed proof",
    ] {
        assert!(
            text.as_str().unwrap().contains(expected) && card.to_string().contains(expected),
            "{text}"
        );
    }
    assert!(!text.to_string().contains("Find a printer"));
    running.stop();
}

#[test]
fn classifying_and_revising_a_record_keeps_its_original_source_restriction() {
    use kernel::api::{LogId, Row, Store};
    use kernel::nouns::Event;

    let root = folder("intake-classify");
    let running = start_with(
        &root,
        vec![server::intake_routes::routes(ContextItems::Absent)],
        vec![],
    );
    let shared = running.shared();
    let now = shared.now();
    server::settings::set(&root, "endpoints.personal", "hosted").unwrap();
    for id in ["receipt-one", "receipt-two"] {
        let mut event = Event::draft(
            "purchase",
            now,
            vec![],
            [
                (
                    "merchant".into(),
                    kernel::nouns::Value::Text("Paper Moon".into()),
                ),
                ("source".into(), kernel::nouns::Value::Text("work".into())),
            ]
            .into(),
        );
        event.id = id.into();
        event.recorded_at = now;
        event.content_key = Some(id.into());
        shared
            .db()
            .append(LogId::Observed, now, &[Row::Event(event)], None)
            .unwrap();
    }
    let post = |body: Value| {
        let (code, v) = send_json(running.info(), "POST", "/intake", &body);
        assert_eq!(code, 200, "{v}");
        v
    };
    let mut draft = post(json!({"action":"list"}))[0].clone();
    assert_eq!(draft["unclassified"], true);
    for name in ["Paper Moon", "Paper Moon Studio"] {
        let input = json!({"mode":"thing","name":name,"kind":"vendor","sentence":"A stationery supplier.",
            "answers":["The price changes","The size of the order","How often will we reorder?","personal"]});
        draft = post(json!({"action":"draft","input":input,"replace":draft["id"]}));
    }
    post(json!({"action":"confirm","id":draft["id"]}));
    let context = || {
        send_json(
            running.info(),
            "POST",
            "/context",
            &json!({"entity":"paper-moon-studio"}),
        )
        .1
    };
    assert_eq!(
        context(),
        json!(format!(
            "http://127.0.0.1:{}/world/vendor/paper-moon-studio",
            running.info().port
        ))
    );
    server::settings::set(&root, "endpoints.work", "hosted").unwrap();
    assert!(
        context()
            .as_str()
            .unwrap()
            .contains("A stationery supplier")
    );
    running.stop();
}

#[test]
fn world_reroutes_links_from_the_merged_entity_until_undo() {
    let root = folder("intake-graph");
    let running = start_with(
        &root,
        vec![server::intake_routes::routes(ContextItems::Absent)],
        vec![],
    );
    let dir = root.join("kinds");
    fs::write(
        dir.join("person.yaml"),
        "kind: person\nabout: A colleague, e.g. Harper\nkeys: [email, phone]\n",
    )
    .unwrap();
    for id in ["a", "b"] {
        fs::write(dir.join(format!("{id}.yaml")),format!("name: {id}\nentity: {{id: {id}, kind: yours/person, keys: {{email: test@example.test, phone: fictional}}}}\n")).unwrap();
    }
    fs::write(
        dir.join("c.yaml"),
        "name: C\nentity: {id: c, kind: yours/person}\n",
    )
    .unwrap();
    let call = |method, path, body: Value| {
        let (code, v) = send_json(running.info(), method, path, &body);
        assert_eq!(code, 200, "{v}");
        v
    };
    let world = || call("GET", "/view/world", Value::Null)["panels"].clone();
    let post = |v| call("POST", "/intake", v);
    for to in ["a", "c"] {
        let draft = post(
            json!({"action":"draft","input":{"mode":"link","name":"Supports","from":"b","to":to,
            "sentence":"Helps out.","answers":["up","strong"]}}),
        );
        post(json!({"action":"confirm","id":draft["id"]}));
    }
    let before = world();
    let pair = |v: &Value| v["found"]["data"]["merges"][0]["id"].clone();
    post(json!({"action":"merge","id":pair(&before)}));
    let merged = world();
    let links = merged["graph"]["data"]["links"].as_array().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        [&links[0]["from"], &links[0]["to"], &links[0]["label"]],
        ["a", "c", "Supports · up strong"]
    );
    post(json!({"action":"undo","id":pair(&merged)}));
    assert_eq!(
        world()["graph"]["data"]["links"],
        before["graph"]["data"]["links"]
    );
    running.stop();
}

#[test]
fn opening_world_and_listing_drafts_never_wait_for_a_model() {
    use kernel::api::{LogId, Row, Store};
    use kernel::nouns::Event;
    let root = folder("intake-no-network");
    let running = start_with(
        &root,
        vec![server::intake_routes::routes_with::<
            server::local_model::Records,
        >(ContextItems::Absent)],
        vec![],
    );
    let shared = running.shared();
    let now = shared.now();
    for id in ["first", "second"] {
        let mut event = Event::draft(
            "purchase",
            now,
            vec![],
            [
                (
                    "merchant".into(),
                    kernel::nouns::Value::Text("Paper Moon".into()),
                ),
                (
                    "source".into(),
                    kernel::nouns::Value::Text("personal".into()),
                ),
            ]
            .into(),
        );
        event.id = id.into();
        event.recorded_at = now;
        event.content_key = Some(id.into());
        shared
            .db()
            .append(LogId::Observed, now, &[Row::Event(event)], None)
            .unwrap();
    }
    let cfg = root.join("local-model.json");
    fs::write(&cfg, r#"{"model":"x","port":1,"unknown":1}"#).unwrap();
    let malformed = send_json(running.info(), "GET", "/view/world", &Value::Null).0;
    let blocked = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    blocked.set_nonblocking(true).unwrap();
    fs::write(
        cfg,
        json!({"model":"test","port":blocked.local_addr().unwrap().port(),"allow_records":true})
            .to_string(),
    )
    .unwrap();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = done.clone();
    let t = std::thread::spawn(move || {
        let mut connections = 0;
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            if let Ok((stream, _)) = blocked.accept() {
                connections += 1;
                drop(stream)
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        connections
    });
    let world = send_json(running.info(), "GET", "/view/world", &Value::Null);
    let listing = send_json(running.info(), "POST", "/intake", &json!({"action":"list"}));
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        (malformed, world.0, listing.0, t.join().unwrap()),
        (200, 200, 200, 0)
    );
    assert!(listing.1.to_string().contains("Paper Moon"));
    running.stop();
}

#[test]
fn attention_reads_only_the_latest_512_record_candidates() {
    use kernel::api::{LogId, Row, Store};
    use kernel::nouns::Event;
    let root = folder("intake-window");
    let running = start_with(
        &root,
        vec![server::intake_routes::routes(ContextItems::Absent)],
        vec![],
    );
    let input = json!({"mode":"thing","name":"Juniper","kind":"vendor","sentence":"A supplier.",
        "answers":["The price changes","The order size","How often will we reorder?","personal"]});
    let (status, d) = send_json(
        running.info(),
        "POST",
        "/intake",
        &json!({"action":"draft","input":input}),
    );
    assert_eq!(status, 200, "{d}");
    assert_eq!(
        send_json(
            running.info(),
            "POST",
            "/intake",
            &json!({"action":"confirm","id":d["id"]})
        )
        .0,
        200
    );
    let shared = running.shared();
    let now = shared.now();
    let rows: Vec<_> = (0..513)
        .map(|n| {
            let line = if n == 0 {
                "Juniper: outdated".into()
            } else {
                format!("Other: {n}")
            };
            let mut event = Event::draft(
                "document",
                now,
                vec![],
                [("body_text".into(), kernel::nouns::Value::Text(line))].into(),
            );
            event.id = kernel::nouns::EventId::new(format!("record-{n}"));
            event.recorded_at = now;
            event.content_key = Some(format!("record-{n}").into());
            Row::Event(event)
        })
        .collect();
    shared
        .db()
        .append(LogId::Observed, now, &rows, None)
        .unwrap();
    let (code, card) = send_json(running.info(), "GET", "/view/entity/juniper", &Value::Null);
    assert_eq!(code, 200, "{card}");
    assert!(
        card["overview"]["update"].is_null(),
        "{}",
        card["overview"]["update"]
    );
    running.stop();
}

#[test]
fn bulk_review_requires_the_current_list_of_one_kind_before_writing_anything() {
    use kernel::api::{LogId, Row, Store};
    use kernel::nouns::Event;
    let root = folder("intake-review");
    fs::create_dir_all(root.join("kinds")).unwrap();
    for kind in ["person", "vendor"] {
        fs::write(root.join(format!("kinds/{kind}.yaml")),
            format!("kind: yours/{kind}\nversion: 1\nabout: A contact, such as a reviewer\nkeys: [email, handle]\n")).unwrap();
    }
    let running = start_with(
        &root,
        vec![server::intake_routes::routes(ContextItems::Absent)],
        vec![],
    );
    let shared = running.shared();
    let now = shared.now();
    let add = |id: &str, address: &str| {
        let mut e = Event::draft(
            "message",
            now,
            vec![],
            [
                (
                    "sender_id".into(),
                    kernel::nouns::Value::Text(address.into()),
                ),
                (
                    "merchant".into(),
                    kernel::nouns::Value::Text("Cloud Bakery".into()),
                ),
            ]
            .into(),
        );
        e.id = id.into();
        e.recorded_at = now;
        e.content_key = Some(id.into());
        shared
            .db()
            .append(LogId::Observed, now, &[Row::Event(e)], None)
            .unwrap();
    };
    // These deliberately have the same slug. They must keep distinct records.
    for n in 0..2 {
        add(&format!("a{n}"), "anne.lee@example.org");
        add(&format!("b{n}"), "anne-lee@example.org");
    }
    let world = || {
        let (code, v) = send_json(running.info(), "GET", "/view/world", &Value::Null);
        assert_eq!(code, 200, "{v}");
        validate("world", &v);
        v["panels"].clone()
    };
    let reviews = |w: &Value, kind: &str| {
        w["found"]["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == kind)
            .map(|r| r["review"].clone())
            .collect::<Vec<_>>()
    };
    let decide = |decision: &str, tokens: &[Value]| {
        let body = json!({
            "action":"review", "decision":decision, "kind":"yours/person", "reviews":tokens
        });
        send_json(running.info(), "POST", "/intake", &body).0
    };
    let w = world();
    let people = reviews(&w, "yours/person");
    let vendors = reviews(&w, "yours/vendor");
    assert_eq!(people.len(), 2);
    assert_eq!(vendors.len(), 1);
    assert!(people.iter().all(Value::is_string));
    assert_eq!(decide("add", &people[..1]), 400);
    assert_eq!(
        decide("ignore", &[people[0].clone(), vendors[0].clone()]),
        400
    );
    add("new", "anne.lee@example.org");
    assert_eq!(decide("add", &people), 400);
    let current = world();
    assert_eq!(current["graph"]["data"]["nodes"], json!([]));
    // A refresh in another tab must not let an old decision through.
    assert_eq!(decide("ignore", &people), 400);
    let people = reviews(&current, "yours/person");
    assert_eq!(decide("add", &people), 200);
    assert_eq!(decide("add", &people), 400);
    let after = world();
    let mut records: Vec<_> = after["graph"]["data"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["totals"]["records"].as_u64().unwrap())
        .collect();
    records.sort();
    assert_eq!(records, [2, 3]);
    assert_eq!(reviews(&after, "yours/vendor").len(), 1);
    running.stop();
}

/// What a set-up built is its starting point, not a change (#262). `reviewed` retires the
/// model changes made so far from Today, leaves evidence from a source listed, and a
/// change made after it still shows.
#[test]
fn reviewed_retires_the_model_changes_so_far_and_a_later_change_still_shows() {
    use kernel::api::{LogId, Row, Store};
    use kernel::nouns::Event;
    let root = folder("intake-reviewed");
    let running = start_with(
        &root,
        vec![
            server::intake_routes::routes(ContextItems::Absent),
            server::decision::routes::<advisor::rehearse::Unwired>(),
        ],
        vec![],
    );
    let dir = root.join("kinds");
    fs::write(
        dir.join("person.yaml"),
        "kind: person\nabout: A colleague, e.g. Harper\nkeys: [email]\n",
    )
    .unwrap();
    for id in ["a", "b"] {
        fs::write(
            dir.join(format!("{id}.yaml")),
            format!(
                "name: {}\nentity: {{id: {id}, kind: yours/person}}\n",
                id.to_uppercase()
            ),
        )
        .unwrap();
    }
    let call = |method, path, body: Value| {
        let (code, v) = send_json(running.info(), method, path, &body);
        assert_eq!(code, 200, "{method} {path} → {v}");
        v
    };
    let post = |v| call("POST", "/intake", v);
    let draft = post(
        json!({"action":"draft","input":{"mode":"link","name":"Supports","from":"b","to":"a",
        "sentence":"Helps out.","answers":["up","strong"]}}),
    );
    post(json!({"action":"confirm","id":draft["id"]}));
    // Evidence from a source, which is not a model change.
    let shared = running.shared();
    let now = shared.now();
    let mut event = Event::draft(
        "document",
        now,
        vec![],
        [(
            "body_text".into(),
            kernel::nouns::Value::Text("A: moved to Friday.".into()),
        )]
        .into(),
    );
    event.id = kernel::nouns::EventId::new("record-a");
    event.recorded_at = now;
    event.content_key = Some("record-a".into());
    shared
        .db()
        .append(LogId::Observed, now, &[Row::Event(event)], None)
        .unwrap();
    let rows = |reason: &str| -> Vec<String> {
        call("GET", "/view/today", Value::Null)["updates"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["reason"] == reason)
            .map(|n| {
                format!(
                    "{} · {}",
                    n["name"].as_str().unwrap(),
                    n["detail"].as_str().unwrap()
                )
            })
            .collect()
    };
    assert_eq!(
        rows("Model updated"),
        ["B · A connection changed. Check the direction and strength of its effect."]
    );
    assert_eq!(rows("New context").len(), 1);

    assert_eq!(post(json!({"action":"reviewed"}))["reviewed"], 1);
    assert!(rows("Model updated").is_empty());
    assert_eq!(rows("New context").len(), 1, "evidence stays listed");
    assert_eq!(post(json!({"action":"reviewed"}))["reviewed"], 0);

    let card = call("GET", "/view/entity/b", Value::Null);
    let previous = card["overview"]["outgoing"][0]["previous"].clone();
    post(
        json!({"action":"connection","entity":"b","previous":previous,
        "direction":"up","strength":"weak"}),
    );
    assert_eq!(
        rows("Model updated"),
        ["B · Supports · up strong → up weak"]
    );

    // One you take back is on no card, and the list says so. The page you had open is old.
    let outgoing = || call("GET", "/view/entity/b", Value::Null)["overview"]["outgoing"].clone();
    let unlink = json!({"action":"unlink","entity":"b","previous":outgoing()[0]["previous"]});
    post(unlink.clone());
    assert_eq!(outgoing(), Value::Null);
    assert_eq!(rows("Model updated"), ["B · Supports · removed"]);
    let (code, again) = send_json(running.info(), "POST", "/intake", &unlink);
    assert_ne!(code, 200, "{again}");
    running.stop();
}
