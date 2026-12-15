//! Issue #57, through the production loop: a reply forecast is filed under a set-up key
//! that names the reply observer and follows the messages it reads back through the
//! behaviours that emit them. A changed observer, model, prompt set or such a behaviour
//! starts a new track record; the key is stored with the forecast; and history under an
//! old key gives the new one no calibration, badge or track record.
//!
//! The pack is the invented `fy` pack in `tests/fixtures/fy`: a reply that a reminder can
//! prompt, and a sigh that leads nowhere.

mod support;

use std::collections::BTreeMap;
use std::path::Path;

use kernel::engine::World;
use kernel::ledger::SetupKey;
use kernel::nouns::{BehaviourId, Entity, EntityId, KindId, QuestionTemplateId, Span, Time};
use kernel::questions::Question;
use kernel::schema::load_pack;
use scoring::calendar::{CHAT, Calendars, WorkingHours};
use scoring::calibrate;
use scoring::ledger::Ledger;
use scoring::observe::{REPLY, REPLY_VERSION};
use scoring::select::badge;
use scoring::{Predictor, Scoring};
use support::*;

const QUESTION: &str = "fy/replies-v1";

fn fy_person(id: &str) -> (EntityId, Entity) {
    let entity = Entity {
        id: EntityId::new(id),
        kind: KindId::new("fy/person"),
        keys: BTreeMap::from([("email".to_owned(), address(id))]),
        stated: BTreeMap::new(),
    };
    (entity.id.clone(), entity)
}

fn fy_world() -> World {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fy");
    let pack = load_pack(&dir, &[]).unwrap_or_else(|e| panic!("the fy pack does not load: {e}"));
    World {
        schema: pack.full,
        entities: [YOU, MAYA, DAN, PRIYA].into_iter().map(fy_person).collect(),
        relations: Vec::new(),
    }
}

/// The world with one behaviour's form version raised to 2.
fn form_v2(behaviour: &str) -> World {
    let mut world = fy_world();
    world
        .schema
        .behaviours
        .get_mut(&BehaviourId::new(behaviour))
        .unwrap()
        .form_version = "2".into();
    world
}

/// A chat message from you opens the reply question, due four working hours on.
fn fy_scoring(world: &World) -> Scoring<'_> {
    let mut s = Scoring::new(
        world,
        vec![rule("chat", QUESTION, CHAT)],
        Calendars::only(WorkingHours::office(jiff::tz::TimeZone::UTC)),
    );
    s.you = Some(EntityId::new(YOU));
    s
}

/// The set-up key the loop files one message's forecast under.
fn filed_under(s: &Scoring, name: &str) -> SetupKey {
    let db = Folder::new(name);
    let at = mon("10:00");
    let (opened, _) = deliver(
        &db,
        s,
        &Stub::saying(0.6),
        &sent("m1", at, "chat", MAYA),
        at,
    );
    opened[0].forecast.frame.setup.clone()
}

#[test]
fn the_loop_files_a_reply_forecast_under_the_reply_observer_and_what_it_reads_and_stores_that_key()
{
    let world = fy_world();
    let s = fy_scoring(&world);
    let db = Folder::new("filed-under");
    let at = mon("10:00");
    let (opened, _) = deliver(
        &db,
        &s,
        &Stub::saying(0.6),
        &sent("m1", at, "chat", MAYA),
        at,
    );
    let key = &opened[0].forecast.frame.setup;
    let observer = key.observer.as_ref().expect("the key names the observer");
    assert_eq!(
        (observer.observer.as_str(), observer.version.as_str()),
        (REPLY, REPLY_VERSION)
    );
    assert_eq!(observer.reads, [kernel::nouns::EventType::new("message")]);
    let named: Vec<&str> = key
        .behaviours
        .iter()
        .map(|b| b.behaviour.as_str())
        .collect();
    assert_eq!(named, ["fy/remind-v1", "fy/reply-v1"]);

    // Stored with the forecast: the whole key, and its digest beside it.
    let stored = forecasts(&db);
    assert_eq!(stored.len(), 1);
    assert_eq!(&stored[0].frame.setup, key, "the key reads back whole");
    let column: String = db
        .read_sql(|c| c.query_row("SELECT setup FROM forecasts", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(column, key.digest());
}

#[test]
fn a_changed_observer_model_prompt_set_or_behaviour_it_reads_is_a_new_set_up_and_a_sigh_is_not() {
    let world = fy_world();
    let base = filed_under(&fy_scoring(&world), "base").digest();

    let mut observer = fy_scoring(&world);
    for key in observer
        .observer_keys
        .iter_mut()
        .filter(|k| k.observer == REPLY)
    {
        key.version = format!("after {REPLY_VERSION}");
    }
    let mut model = fy_scoring(&world);
    model.model = Some("another-model".into());
    let mut prompts = fy_scoring(&world);
    prompts.prompts = Some("another-prompt-set".into());
    let reply = form_v2("fy/reply-v1");
    let remind = form_v2("fy/remind-v1");
    let sigh = form_v2("fy/sigh-v1");

    for (what, s) in [
        ("the observer's version", observer),
        ("the model", model),
        ("the prompt set", prompts),
        ("the reply's form", fy_scoring(&reply)),
        ("the reminder's form", fy_scoring(&remind)),
    ] {
        assert_ne!(filed_under(&s, what).digest(), base, "{what}");
    }
    assert_eq!(
        filed_under(&fy_scoring(&sigh), "sigh").digest(),
        base,
        "nothing the observer reads follows from a sigh"
    );

    // The key the loop made for this template before #57: no observer, no behaviours.
    let before = SetupKey {
        template: QuestionTemplateId::new(QUESTION),
        observer: None,
        behaviours: Vec::new(),
        model: None,
        prompts: None,
    };
    assert_ne!(before.digest(), base);
}

#[test]
fn a_loop_that_cannot_say_what_an_observer_reads_opens_nothing_for_its_questions() {
    let world = fy_world();
    let mut s = fy_scoring(&world);
    s.observer_keys.clear();
    let db = Folder::new("undeclared");
    let at = mon("10:00");
    let why = s
        .open(
            &db.db,
            &sent("m1", at, "chat", MAYA),
            at,
            &Stub::saying(0.6),
        )
        .expect_err("no key, no forecast");
    assert!(why.to_string().contains(REPLY), "{why}");
    assert!(forecasts(&db).is_empty());
}

/// Whether `who` answers the messages of day `day`: each person all one way on a day, by
/// turns.
fn replies(who: &str, day: i64) -> bool {
    let n = [MAYA, DAN, PRIYA].iter().position(|p| *p == who).unwrap() as i64;
    (day + n) % 2 == 0
}

/// A forecaster that knows the answer.
struct Knows;

impl Predictor for Knows {
    fn predict(
        &self,
        q: &Question,
        _: &kernel::engine::Frame,
        _: &scoring::Seen,
    ) -> Result<Option<kernel::questions::Distribution>, String> {
        let day = (q.opened.0 - mon("00:00").0).div_euclid(86_400);
        Ok(Some(yes_no(if replies(q.subject.as_str(), day) {
            0.95
        } else {
            0.05
        })))
    }
}

#[test]
fn history_under_an_old_set_up_gives_the_new_one_no_calibration_badge_or_track_record() {
    let world = fy_world();
    let old = fy_scoring(&world);
    let db = Folder::new("old-history");

    // A week of 60 live chat forecasts under the old set-up, twelve a day over three
    // people, each settled.
    let people = [MAYA, DAN, PRIYA];
    for i in 0..60 {
        let who = people[i % 3];
        let day = (i / 12) as i64;
        let at = mon("09:00")
            .plus(days(day))
            .plus(Span(1200 * (i % 12) as i64));
        deliver(
            &db,
            &old,
            &Knows,
            &sent(&format!("m{i}"), at, "chat", who),
            at,
        );
        if replies(who, day) {
            let r = at.plus(Span(600));
            deliver(
                &db,
                &old,
                &Knows,
                &received(&format!("r{i}"), r, "chat", who),
                r,
            );
        }
    }
    let saturday = t("2026-03-07T12:00:00Z");
    read_to(&db, "chat", saturday, saturday);
    assert_eq!(old.settle(&db.db, saturday).unwrap().open, 0);

    // The old set-up has earned what the new one would need.
    let monday = t("2026-03-09T10:00:00Z");
    let (same, _) = deliver(
        &db,
        &old,
        &Knows,
        &sent("same", monday, "chat", MAYA),
        monday,
    );
    assert!(same[0].calibrated, "the same set-up is calibrated");
    let filed = same[0].forecast.frame.setup.digest();

    // A new version of the observer: a new set-up.
    let mut new = fy_scoring(&world);
    for key in new.observer_keys.iter_mut() {
        key.version = format!("{}-next", key.version);
    }
    let later = monday.plus(Span(300));
    let (changed, _) = deliver(
        &db,
        &new,
        &Knows,
        &sent("changed", later, "chat", DAN),
        later,
    );
    let setup = changed[0].forecast.frame.setup.digest();
    assert_ne!(setup, filed);
    assert!(
        !changed[0].calibrated,
        "no calibration from the old history"
    );

    let l = Ledger::read(&db.db, Time::LATEST).unwrap();
    assert!(calibrate::calibration(&l, &setup, later).is_none());
    assert_eq!(badge(&l, &setup), None, "no badge from the old history");
    let track = l.track_record(&setup).expect("its own track record");
    assert_eq!((track.forecasts, track.scored), (1, 0));

    // The old history stays readable under the key it was filed under.
    let kept = l.track_record(&filed).expect("the old track record");
    assert_eq!((kept.forecasts, kept.scored), (61, 60));
    assert!(
        badge(&l, &filed).is_some(),
        "the old set-up keeps its badge"
    );
    let columns: Vec<(String, String)> = db
        .read_sql(|c| {
            let mut stmt = c.prepare("SELECT id, setup FROM forecasts")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .unwrap();
    for f in forecasts(&db) {
        let (_, column) = columns.iter().find(|(id, _)| id == f.id.as_str()).unwrap();
        assert_eq!(&f.frame.setup.digest(), column, "{}", f.id);
    }
}
