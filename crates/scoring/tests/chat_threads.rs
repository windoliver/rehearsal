//! Issue #130: chat read with its threads. An invented Slack channel replayed through the
//! real reader: your ask to Maya, which she answers inside its thread; a second ask to her
//! in the same channel; and her lunch order, posted in the channel. The reply settles the
//! forecast its parent opened and no other, and the lunch order settles nothing.
//!
//! Every name, id and text here is invented.

mod support;

use std::cell::RefCell;
use std::path::Path;

use kernel::api::{Cursor, Source};
use kernel::engine::World;
use kernel::nouns::{EntityId, Event, EventId, SourceId, Time, Value};
use scoring::ledger::{ForecastRow, Ledger, Status};
use sources::live::{Config, Kind, Reader, Request, Response, Transport};
use support::*;

/// The recorded pages of `slack-cedar.json`, replayed in order.
struct Recorded(RefCell<Vec<(String, serde_json::Value)>>);

impl Transport for Recorded {
    fn send(&self, r: Request) -> Result<Response, String> {
        let (part, body) = self.0.borrow_mut().remove(0);
        assert!(r.url.contains(&part), "expected {part} in {}", r.url);
        Ok(Response {
            status: 200,
            bytes: body.to_string().into_bytes(),
            ..Default::default()
        })
    }
}

/// The channel as the Slack reader reads it at noon, oldest first.
fn channel() -> Vec<Event> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures/chat/slack-cedar.json");
    let tape: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let tape = Recorded(RefCell::new(
        tape["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_str().unwrap().to_owned(), p[1].clone()))
            .collect(),
    ));
    let config = Config {
        kind: Kind::Slack,
        account: "U0SAM".into(),
        container: "C0CEDAR".into(),
        token: "invented".into(),
        ..Default::default()
    };
    let start = Cursor {
        source: SourceId::new("chat"),
        position: String::new(),
        watermark: Time::EARLIEST,
    };
    let mut events = Reader::new(config, &tape, mon("12:00"))
        .read(&start)
        .unwrap()
        .events;
    events.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    events
}

/// The people of the shared world, known in Slack by their user ids.
fn slack_world() -> World {
    let mut world = world();
    for (who, user) in [(YOU, "U0SAM"), (MAYA, "U0MAYA"), (DAN, "U0DAN")] {
        world
            .entities
            .get_mut(&EntityId::new(who))
            .unwrap()
            .keys
            .insert("slack".into(), user.into());
    }
    world
}

fn row(db: &Folder, opened: Time) -> ForecastRow {
    Ledger::read(&db.db, Time::LATEST)
        .unwrap()
        .rows()
        .into_iter()
        .find(|r| r.subject.as_str() == MAYA && r.opened == opened)
        .unwrap_or_else(|| panic!("no forecast about Maya opened at {opened}"))
}

#[test]
fn a_thread_reply_settles_the_ask_it_answers_and_no_other() {
    let world = slack_world();
    let s = scoring(&world);
    let db = Folder::new("chat-threads");
    let stub = Stub::saying(0.6);
    let events = channel();
    let at: Vec<Time> = events.iter().map(|e| e.at).collect();
    assert_eq!(
        at,
        [mon("10:00"), mon("10:05"), mon("10:15"), mon("11:00")],
        "the ask, the second ask, the lunch order and the reply"
    );
    let (ask, second, lunch, reply) = (&events[0], &events[1], &events[2], &events[3]);

    for e in [ask, second] {
        let (opened, _) = deliver(&db, &s, &stub, e, e.at);
        assert_eq!(
            opened.len(),
            1,
            "an ask that mentions Maya opens one forecast"
        );
        assert_eq!(opened[0].forecast.question.subject, EntityId::new(MAYA));
    }

    // Her lunch order, in the same channel but not in either thread.
    deliver(&db, &s, &stub, lunch, lunch.at);
    assert_eq!(row(&db, mon("10:00")).status, Status::Open);
    assert_eq!(row(&db, mon("10:05")).status, Status::Open);

    // Her reply inside the first ask's thread.
    deliver(&db, &s, &stub, reply, reply.at);
    let first = row(&db, mon("10:00"));
    assert_eq!(
        first.status,
        Status::Value(Value::Text("yes".into())),
        "{first:#?}"
    );
    assert_eq!(first.cites, vec![reply.id.clone()]);
    assert_eq!(
        row(&db, mon("10:05")).status,
        Status::Open,
        "the reply answers its own thread only"
    );

    // The channel read past the second ask's window, with nothing else from Maya.
    read_to(&db, "chat", mon("16:00"), mon("16:00"));
    s.settle(&db.db, mon("16:00")).unwrap();
    let second = row(&db, mon("10:05"));
    assert_eq!(
        second.status,
        Status::Value(Value::Text("no".into())),
        "{second:#?}"
    );
    assert_eq!(second.cites, Vec::<EventId>::new());
}
