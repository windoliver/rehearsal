#[path = "../../learn/tests/support/mod.rs"]
mod history;
use history::*;
use kernel::nouns::EventId;
use memory::{Memory, Outcome};

#[test]
fn only_the_settlement_that_moved_the_belief_names_it() {
    let db = folder("decision-feedback");
    let now = t("2026-10-03T00:00:00Z");
    let m = Memory::open(&db).unwrap();
    let b = m
        .state(&claim(MAYA, "the plan changes", "asks for a date"), now)
        .unwrap();
    let at = now.plus(days(1));
    let f = forecast(REPLY, MAYA, now, at, yes_no(0.6), vec![]);
    let other = forecast(REPLY, MAYA, now, at, yes_no(0.4), vec![]);
    for row in [&f, &other] {
        append(&db, at, settled(row, yes(), at, &[]));
    }
    let outcome = Outcome {
        forecast: f.id.clone(),
        row: resolution(&f, yes(), at).id,
        record: EventId::new("record-1"),
        thread: "t".into(),
        at,
        observed: 1.,
        stated: 0.6,
        situation: vec![],
    };
    m.step(&b, &outcome, at).unwrap();
    let v = server::views::ledger::view(&db, at, &[]).unwrap();
    let rows = &v.panels.forecasts.data().rows;
    assert_eq!(rows[0].changed.as_deref(), Some("none"));
    assert!(
        rows[1]
            .changed
            .as_ref()
            .unwrap()
            .contains("asks for a date"),
        "{rows:?}"
    );
}

mod support;

#[test]
fn approving_the_weekly_review_changes_the_set_and_closes_the_old_activation() {
    use advisor::delivery::{Config, Delivery, Silent};
    use kernel::nouns::Span;
    use learn::fidelity::{Fidelity, Setup};
    let root = support::folder("approval");
    let db = store::Db::open(&root).unwrap();
    let w = server::wire::world(&db).unwrap();
    let monday = t("2026-03-16T09:00:00Z");
    let now = monday.plus(Span(60));
    let learn = learn::Learn::open(&db).unwrap();
    let fidelity = Fidelity::open(&db).unwrap();
    let old = fidelity
        .observe(
            &Setup {
                model: "stored".into(),
                prompts: "A".into(),
            },
            monday,
        )
        .unwrap();
    db.write_sql(|tx|tx.execute(
        r#"INSERT INTO learn_proposals (id,week,change,reason,state,current,candidate,accepted_on,at)
        VALUES ('p',?1,'{"to":"card_fields","fields":["behaviour","count"]}','keep the count','proposed',0.2,0.1,12,?2)"#,
        [scoring::calibrate::week_of(monday).0,monday.0-3600])).unwrap();
    let d = Delivery::new(
        &db,
        &w,
        Config {
            zone: jiff::tz::TimeZone::UTC,
            ..Default::default()
        },
    )
    .unwrap();
    d.tick(&[], &Silent, monday.plus(Span(-60))).unwrap();
    d.tick(&[], &Silent, now).unwrap();
    let check = d
        .board(now)
        .unwrap()
        .check_ins
        .into_iter()
        .find(|c| c.review.is_some())
        .unwrap();
    let clock = support::clock();
    clock.set(now);
    let server = support::start(support::options(&root, &clock).routes(vec![
        server::core_routes(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let (code, body) = support::send_json(
        server.info(),
        "POST",
        &format!("/decision/review/{}", check.id),
        &serde_json::json!({"answer":"approve"}),
    );
    assert_eq!(code, 200, "{body}");
    assert_eq!(
        learn.weekly_proposal(monday).unwrap().unwrap().state,
        learn::proposal::State::Applied
    );
    assert_ne!(old.n, fidelity.current().unwrap().unwrap().n);
}

// #259. A lesson with fewer than ten scored uses shows its counts with "too few to judge".
#[test]
fn the_methods_list_says_which_lessons_have_too_few_scored_uses_to_judge() {
    use kernel::nouns::Span;
    use learn::playbook::Origin;
    use scoring::ledger::PAST_FREQUENCY;

    let root = support::folder("lessons-too-few");
    let now = t("2026-11-02T09:00:00Z");
    {
        let db = store::Db::open(&root).unwrap();
        let learn = learn::Learn::open(&db).unwrap();
        let once = learn
            .add_lesson(
                "When Maya is asked on a Friday, expect the reply on Monday.",
                Origin::Ledger,
                now,
            )
            .unwrap();
        let ten = learn
            .add_lesson(
                "When a date slips, tell Maya the same day.",
                Origin::Text,
                now,
            )
            .unwrap();
        for i in 0..10 {
            let at = now.plus(days(1)).plus(Span(i));
            let f = forecast(REPLY, MAYA, now, at, yes_no(0.5), vec![]);
            let value = if i == 0 { 0.45 } else { 0.1 };
            append(
                &db,
                at,
                scored(&f, yes(), at, value, &[(PAST_FREQUENCY, 0.4)]),
            );
            learn.used(&ten, &f.id, now).unwrap();
            if i == 0 {
                learn.used(&once, &f.id, now).unwrap();
            }
        }
        let at = now.plus(days(2));
        learn.credit(&ledger(&db, at), at).unwrap();
    }
    let running = support::start_with(
        &root,
        vec![server::decision::routes::<advisor::rehearse::Unwired>()],
        vec![],
    );
    let (code, body) = support::get(running.info(), "/methods");
    assert_eq!(code, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    let record = |origin: &str| {
        let l = v["lessons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["origin"] == origin)
            .unwrap();
        (
            l["helped"].clone(),
            l["harmed"].clone(),
            l["retired"].clone(),
            l["too_few"].clone(),
        )
    };
    use serde_json::json;
    assert_eq!(
        record("ledger"),
        (json!(0), json!(1), json!(false), json!(true))
    );
    assert_eq!(
        record("text"),
        (json!(9), json!(1), json!(false), json!(false))
    );
}
