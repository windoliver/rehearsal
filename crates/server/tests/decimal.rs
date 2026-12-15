//! #62. A real file mapping, kernel predicates and SQLite ledger, including a late file.
mod support;

use kernel::api::{self, Cursor, Cut, LogId, Row, Store};
use kernel::engine::{Frame, World};
use kernel::ledger::{Forecast, Origin, Rule, SetupKey};
use kernel::nouns::{Time, Value};
use kernel::questions::{AnswerShape, Distribution};
use kernel::schema::load_pack;
use scoring::{Scoring, calendar::Calendars, ledger::Ledger};
use server::views::ledger;
use sources::files::{FileSource, Format, pack_mappings};
use std::path::Path;
use store::Db;
use support::{folder, t};

#[test]
fn statement_amounts_survive_correction_export_and_restart() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/decimal");
    let pack = load_pack(&dir, &[]).expect("a numeric question can read a decimal amount");
    let layout = pack_mappings(&pack).unwrap().pop().unwrap();
    let world = World {
        schema: pack.full,
        entities: Default::default(),
        relations: vec![],
    };
    let scoring = Scoring::new(&world, vec![], Calendars::default());
    let root = folder("decimal");
    let db = Db::open(&root).unwrap();
    let opened = t("2026-03-03T00:00:00Z");
    let now = t("2026-03-06T00:00:00Z");
    let late = t("2026-03-07T00:00:00Z");
    let q = world
        .schema
        .questions
        .values()
        .next()
        .unwrap()
        .fill("pond".into(), opened, vec![]);
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: q.due,
        seed: 1,
        setup: SetupKey::for_template(&world.schema, &q.template, &[], None, None).unwrap(),
    };
    let d: Distribution = serde_json::from_value(serde_json::json!({
        "decimal": {"unit": "USD", "points": (["9007199254740992"; 5])}
    }))
    .unwrap();
    let f = Forecast::new(q, frame, d, Origin::Shadow, opened);
    api::commit(&db, &f, &*scoring.observers()).unwrap();
    let read = |db: &Db, file: &str, at: Time| {
        let source = FileSource::new(
            "statements".into(),
            dir.join(file),
            Format::Table(Box::new(layout.clone())),
            at,
        );
        // Re-read from the start of each file without rolling the source's watermark back.
        let source_id = "statements".into();
        let watermark = db
            .read(LogId::Observed, &Cut { recorded_at: at })
            .unwrap()
            .watermarks
            .get(&source_id)
            .copied()
            .unwrap_or(Time::EARLIEST);
        let cursor = Cursor {
            source: source_id,
            position: String::new(),
            watermark,
        };
        api::observe(db, &source, &cursor, at).unwrap().added
    };
    assert_eq!(read(&db, "first.csv", now), 4);
    let first = scoring.settle(&db, now).unwrap();
    assert_eq!((first.resolved, first.scored), (1, 1));
    assert_eq!(read(&db, "late.csv", late), 1);
    let second = scoring.settle(&db, late).unwrap();
    assert_eq!((second.corrected, second.scored), (1, 1));
    drop(db);

    let db = Db::open(&root).unwrap();
    assert_eq!(read(&db, "late.csv", late), 0);
    assert_eq!(scoring.settle(&db, late).unwrap(), api::Settled::default());
    let long = "9007199254740993.0000000000000000000000000000000000000100";
    let amounts: Vec<_> = db
        .read(LogId::Observed, &Cut { recorded_at: late })
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| {
            if let Row::Event(e) = r {
                Some(e.fields["amount"].clone())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        amounts,
        ["-12.5000", "0.10", "9007199254740993", "-3.25", long].map(|s| Value::Text(s.into()))
    );
    let history = Ledger::read(&db, late).unwrap();
    assert_eq!(history.forecasts(), std::slice::from_ref(&f));
    assert_eq!(history.settlements(&f.id).len(), 2);
    let loss = "0.500000000000000000000000000000000000005";
    for (row, expected) in history.settlements(&f.id).iter().zip(["0.5", loss]) {
        let s = history.score_of(&row.id).unwrap();
        assert_eq!(s.rule, Rule::Pinball);
        assert_eq!(
            serde_json::to_value(&s.value).unwrap(),
            serde_json::json!({"unit":"USD","amount":expected})
        );
    }
    let view = serde_json::to_value(ledger::view(&db, late, &[]).unwrap()).unwrap();
    let schema =
        serde_json::from_str(include_str!("../../../web/schema/ledger.schema.json")).unwrap();
    jsonschema::validator_for(&schema)
        .unwrap()
        .validate(&view)
        .unwrap();
    let row = &view["panels"]["forecasts"]["data"]["rows"][0];
    assert_eq!(row["said"]["lo"], "9007199254740992");
    assert_eq!(row["outcome"], format!("{long} USD"));
    assert_eq!(row["score"], format!("{loss} USD"));
    // #203. The screen formats these; they reach it exact.
    assert_eq!(
        (&row["money"]["unit"], &row["money"]["outcome"]),
        (&serde_json::json!("USD"), &serde_json::json!(long))
    );
    assert_eq!(row["money"]["score"], loss);
    let csv = ledger::csv(&db, late).unwrap();
    assert!(
        csv.contains("9007199254740992 to 9007199254740992 USD"),
        "{csv}"
    );
    assert!(
        csv.contains(&format!("correction,value,{long} USD,{loss},")),
        "{csv}"
    );
    assert!(
        csv.contains("superseded,value,9007199254740993 USD,0.5,"),
        "{csv}"
    );
    assert_eq!(history.summary(late, 30).scored, 1);

    // The next question's three baselines see the correction exactly once.
    // At another currency there is no history, even with the same template ID.
    let mut next = f.clone();
    next.question.opened = t("2026-03-08T00:00:00Z");
    next.committed_at = next.question.opened;
    let baselines = scoring::baselines::three(&history, &next);
    assert_eq!(baselines.len(), 3);
    let after = &history.current(&f.id).unwrap().found;
    let kernel::ledger::Resolved::Value(actual) = after else {
        panic!("expected an amount")
    };
    for (_, baseline) in baselines {
        let (_, loss) = kernel::ledger::score(&baseline, actual).unwrap();
        assert_eq!(loss.to_string(), "0 USD");
    }
    next.question.answer = AnswerShape::Number {
        unit: "decimal:EUR".into(),
    };
    let Distribution::Decimal { unit, .. } = &mut next.distribution else {
        unreachable!()
    };
    *unit = "EUR".into();
    assert!(scoring::baselines::three(&history, &next).is_empty());
}

#[test]
fn simulated_amounts_interpolate_in_order_and_ignore_other_units() {
    use kernel::questions::Log;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/decimal");
    let pack = load_pack(&dir, &[]).unwrap();
    let now = t("2026-03-05T00:00:00Z");
    let q = pack.schema.questions.values().next().unwrap().fill(
        "pond".into(),
        t("2026-03-03T00:00:00Z"),
        vec![],
    );
    let file = FileSource::new(
        "test".into(),
        dir.join("first.csv"),
        Format::Table(Box::new(pack_mappings(&pack).unwrap().pop().unwrap())),
        now,
    );
    let logs: Vec<_> = file
        .import()
        .unwrap()
        .events
        .into_iter()
        .map(|e| Log {
            events: vec![e],
            now,
            read_to: now,
        })
        .collect();
    let asked = q.ask(&*api::predicate_observers(), &logs).unwrap();
    assert_eq!((asked.values, asked.void), (3, 1));
    assert_eq!(
        serde_json::to_value(asked.distribution.unwrap()).unwrap(),
        serde_json::json!({
            "decimal":{"unit":"USD", "points":["-9.98","-6.2","0.1","4503599627370496.55","7205759403792794.42"]}
        })
    );
}
