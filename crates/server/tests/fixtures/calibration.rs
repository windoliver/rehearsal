//! Three independent batches of invented mail. Only the starting probabilities
//! and observed replies are scripted. The ordinary shadow forecaster commits the
//! distributions, applies the weekly map and scores replies and silence.
use std::collections::BTreeMap;

use kernel::api::{Cursor, LogId, Row, Store};
use kernel::engine::Frame;
use kernel::nouns::{Event, EventId, SourceId, Span, Time, Value};
use kernel::questions::{Distribution, Question};
use scoring::{Predictor, Seen};
use serde_json::json;
use store::Db;

struct Overconfident;

impl Predictor for Overconfident {
    fn predict(&self, q: &Question, _: &Frame, _: &Seen) -> Result<Option<Distribution>, String> {
        let yes = if q.subject.as_str() == "maya" {
            0.9
        } else {
            0.1
        };
        Ok(Some(Distribution::Outcomes(BTreeMap::from([
            ("yes".into(), yes),
            ("no".into(), 1.0 - yes),
        ]))))
    }
}

fn message(at: Time, thread: &str, person: &str, sent: bool) -> Event {
    let id = format!("{thread}-{}", if sent { "sent" } else { "reply" });
    let me = "sam@example.com";
    let (from, to) = if sent { (me, person) } else { (person, me) };
    let mut record = Event::draft(
        "message",
        at,
        vec![],
        BTreeMap::from([
            ("is_from_self".into(), Value::Bool(sent)),
            ("sender_id".into(), Value::Text(from.into())),
            (
                "recipients".into(),
                Value::Text(json!({"to":[to],"cc":[]}).to_string()),
            ),
            ("thread_id".into(), Value::Text(thread.into())),
            (
                "seen_via".into(),
                Value::Text(json!([{"source":"sample","native_id":id}]).to_string()),
            ),
        ]),
    );
    record.id = EventId::new(id);
    record.recorded_at = at;
    record
}

pub fn populate(db: &Db) {
    let world = server::wire::Loop::read(db).unwrap();
    let scoring = world.scoring();
    for (month, maya, dan) in [(9, 18, 12), (10, 18, 12), (11, 9, 21)] {
        let start = Time::parse(&format!("2026-{month:02}-12T10:00:00Z")).unwrap();
        let received = start.plus(Span(7200));
        let mut answers = vec![];
        for i in 0..60 {
            let (person, n) = if i % 2 == 0 {
                ("maya@example.org", maya)
            } else {
                ("dan@example.org", dan)
            };
            let thread = format!("survey-{month}-{i}");
            let at = start.plus(Span(i));
            let request = message(at, &thread, person, true);
            let opened = scoring.open(db, &request, at, &Overconfident).unwrap();
            assert_eq!(opened.len(), 1);
            assert!(opened[0].live);
            assert_eq!(opened[0].calibrated, month > 9);
            db.append(LogId::Observed, at, &[Row::Event(request)], None)
                .unwrap();
            if (i / 2 * 7) % 30 < n {
                let mut reply = message(at.plus(Span(3600)), &thread, person, false);
                reply.recorded_at = received;
                answers.push(Row::Event(reply));
            }
        }
        db.append(LogId::Observed, received, &answers, None)
            .unwrap();
        let watermark = start.plus(Span(5 * 86400));
        db.append(
            LogId::Observed,
            watermark,
            &[],
            Some(&Cursor {
                source: SourceId::new("sample"),
                position: watermark.to_string(),
                watermark,
            }),
        )
        .unwrap();
        let result = scoring.settle(db, watermark).unwrap();
        assert_eq!(result.resolved, 60);
        assert_eq!(result.open, 0);
    }
}
