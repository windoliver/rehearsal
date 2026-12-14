//! Sentences 6, 7, 8 and 10 of the issue, and "done when" 2: the set-up key and what
//! restarts a track record; calibration per question template, pooled across entities,
//! once 50 forecasts are scored, and the probability committed is the one displayed; the
//! display threshold per template; one active behaviour per governed thing, and tier
//! badges 3 and 4.

mod support;

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use kernel::api::Row;
use kernel::engine::Frame;
use kernel::ledger::{
    BehaviourKey, Forecast, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey, brier,
};
use kernel::nouns::{
    BehaviourId, EntityId, Event, EventId, EventType, KindId, QuestionTemplateId, Time, Value,
};
use kernel::questions::Question;
use kernel::schema::{BehaviourDef, Grounding, Target};
use scoring::calendar::{Calendars, Window, WorkingHours};
use scoring::ledger::Ledger;
use scoring::select::{Tier, badge, select};
use scoring::{OpenRule, Scoring};
use stats::calibrate::Platt;
use support::*;

// ---------------------------------------------------------------------------
// The set-up key

fn fill_request(id: &str, at: Time) -> Event {
    Event {
        id: EventId::new(id),
        kind: EventType::new("_toy/fill_request"),
        at,
        recorded_at: at,
        entities: vec![EntityId::new("pump-1")],
        fields: BTreeMap::from([(
            "seen_via".to_owned(),
            Value::Text(format!(
                r#"[{{"source":"plant","account_id":"a","native_id":"{id}"}}]"#
            )),
        )]),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

fn pump_rule(opens: &str) -> OpenRule {
    OpenRule {
        on: EventType::new("_toy/fill_request"),
        when: BTreeMap::new(),
        via: Vec::new(),
        opens: QuestionTemplateId::new(opens),
        window: Window::Horizon,
        plays: None,
    }
}

const FILLED_BY: &str = "_toy/filled_by-v1";
const PUMP_FILL: &str = "_toy/pump_fill-v1";

#[test]
fn a_change_of_form_model_prompt_set_or_template_starts_a_new_track_record_and_a_refit_does_not() {
    let (_pack, installed) = toy();
    let mut refit = installed.clone();
    let def = refit
        .schema
        .behaviours
        .get_mut(&BehaviourId::new(PUMP_FILL))
        .unwrap();
    def.params.insert("p_start".into(), Value::Number(0.6));
    let mut new_form = installed.clone();
    new_form
        .schema
        .behaviours
        .get_mut(&BehaviourId::new(PUMP_FILL))
        .unwrap()
        .form_version = "2".into();
    let mut new_template = installed.clone();
    let mut v2 = new_template.schema.questions[&QuestionTemplateId::new(FILLED_BY)].clone();
    v2.question = QuestionTemplateId::new("_toy/filled_by-v2");
    new_template
        .schema
        .questions
        .insert(v2.question.clone(), v2);

    let db = Folder::new("setup-key");
    let stub = Stub::saying(0.6);
    let hours_utc = || Calendars::only(WorkingHours::office(TimeZone::UTC));
    let mut setups = Vec::new();
    let mut open =
        |world: &kernel::engine::World, opens: &str, model: &str, prompts: &str, day: i64| {
            let mut s = Scoring::new(world, vec![pump_rule(opens)], hours_utc());
            s.model = Some(model.into());
            s.prompts = Some(prompts.into());
            let at = mon("09:00").plus(days(day));
            let (opened, _) = deliver(&db, &s, &stub, &fill_request(&format!("req-{day}"), at), at);
            setups.push(opened[0].forecast.frame.setup.digest());
        };
    open(&installed, FILLED_BY, "m1", "p1", 0);
    open(&refit, FILLED_BY, "m1", "p1", 1);
    open(&new_form, FILLED_BY, "m1", "p1", 2);
    open(&installed, FILLED_BY, "m2", "p1", 3);
    open(&installed, FILLED_BY, "m1", "p2", 4);
    open(&new_template, "_toy/filled_by-v2", "m1", "p1", 7);

    assert_eq!(setups[0], setups[1], "a refit keeps the track record");
    for (i, other) in setups.iter().enumerate().skip(2) {
        assert_ne!(&setups[0], other, "change {i} starts a new track record");
    }
    let l = Ledger::read(&db.db, Time::LATEST).unwrap();
    let records = l.track_records();
    assert_eq!(records.len(), 5);
    assert_eq!(l.track_record(&setups[0]).unwrap().forecasts, 2);
}

const REPLIES: &str = "test/reply-v1";

/// A behaviour that answers a message with a message, as a pack's reply behaviour such as
/// the fx pack's `fx/reply-v1` does.
fn reply_behaviour() -> BehaviourDef {
    BehaviourDef {
        behaviour: BehaviourId::new(REPLIES),
        kind: KindId::new(PERSON),
        about: "answers a message six times in ten, an hour later".into(),
        governs: Target::Event(EventType::new("message")),
        form: "base_rate".into(),
        form_version: "1".into(),
        grounding: Grounding::Fitted,
        on: vec![EventType::new("message")],
        resumes: false,
        reads: Vec::new(),
        emits: vec![EventType::new("message")],
        settable: Vec::new(),
        params: BTreeMap::from([("rate".to_owned(), Value::Number(0.6))]),
        assumed: None,
        backtest: Some("fixtures only".into()),
        active: true,
    }
}

#[test]
fn a_reply_template_settled_by_the_reply_observer_starts_a_new_track_record_when_its_behaviour_s_form_changes()
 {
    let mut installed = world();
    installed
        .schema
        .behaviours
        .insert(BehaviourId::new(REPLIES), reply_behaviour());
    let changed = |change: &dyn Fn(&mut BehaviourDef)| {
        let mut w = installed.clone();
        change(
            w.schema
                .behaviours
                .get_mut(&BehaviourId::new(REPLIES))
                .unwrap(),
        );
        w
    };
    let refit = changed(&|b| {
        b.params.insert("rate".into(), Value::Number(0.7));
    });
    let new_form = changed(&|b| b.form = "timing".into());
    let new_form_version = changed(&|b| b.form_version = "2".into());
    let new_class = changed(&|b| b.grounding = Grounding::Voice);

    let db = Folder::new("reply-setup-key");
    let stub = Stub::saying(0.6);
    let mut setups = Vec::new();
    for (day, world) in [&installed, &refit, &new_form, &new_form_version, &new_class]
        .into_iter()
        .enumerate()
    {
        let s = scoring(world);
        let at = mon("09:00").plus(days(day as i64));
        let (opened, _) = deliver(
            &db,
            &s,
            &stub,
            &sent(&format!("m{day}"), at, "chat", MAYA),
            at,
        );
        assert_eq!(opened[0].forecast.question.template.as_str(), CHAT_REPLY);
        setups.push(opened[0].forecast.frame.setup.digest());
    }

    assert_eq!(setups[0], setups[1], "a refit keeps the track record");
    for (i, other) in setups.iter().enumerate().skip(2) {
        assert_ne!(&setups[0], other, "change {i} starts a new track record");
    }
    let l = Ledger::read(&db.db, Time::LATEST).unwrap();
    assert_eq!(l.track_records().len(), 4);
    assert_eq!(l.track_record(&setups[0]).unwrap().forecasts, 2);
}

// ---------------------------------------------------------------------------
// Calibration and the display threshold

/// `n` live chat forecasts in the week of 2 March, twelve a day, spread over three
/// people, each settled. Each person replies to all of a day's messages or to none, by
/// turns; a reply answers every message of theirs still in its window, so a day is all
/// one way. Returns the folder and the raw probabilities and outcomes.
fn a_week_of(name: &str, n: usize) -> (Folder, Vec<f64>, Vec<bool>) {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new(name);
    let people = [MAYA, DAN, PRIYA];
    let raw = |who: &str| match who {
        MAYA => 0.9,
        DAN => 0.7,
        _ => 0.8,
    };
    let predictor = By(|q: &Question| raw(q.subject.as_str()));
    let (mut ps, mut ys) = (Vec::new(), Vec::new());
    for i in 0..n {
        let who = people[i % 3];
        let at = mon("09:00")
            .plus(days((i / 12) as i64))
            .plus(kernel::nouns::Span(1200 * (i % 12) as i64));
        let (opened, _) = deliver(
            &db,
            &s,
            &predictor,
            &sent(&format!("m{i}"), at, "chat", who),
            at,
        );
        assert!(!opened[0].calibrated);
        let replied = (i / 12 + i % 3) % 2 == 0;
        if replied {
            let r = at.plus(kernel::nouns::Span(600));
            deliver(
                &db,
                &s,
                &predictor,
                &received(&format!("r{i}"), r, "chat", who),
                r,
            );
        }
        ps.push(raw(who));
        ys.push(replied);
    }
    let saturday = t("2026-03-07T12:00:00Z");
    read_to(&db, "chat", saturday, saturday);
    let settled = s.settle(&db.db, saturday).unwrap();
    assert_eq!(settled.open, 0);
    (db, ps, ys)
}

#[test]
fn calibration_waits_for_50_scored_forecasts_and_what_is_committed_is_what_is_displayed() {
    let monday = t("2026-03-09T10:00:00Z");

    let (db, _, _) = a_week_of("calibration-49", 49);
    let world = world();
    let s = scoring(&world);
    let (opened, _) = deliver(
        &db,
        &s,
        &Stub::saying(0.9),
        &sent("next", monday, "chat", MAYA),
        monday,
    );
    assert!(!opened[0].calibrated, "none before 50");
    assert_eq!(p_yes(&opened[0].forecast.distribution), 0.9);

    let (db, ps, ys) = a_week_of("calibration-50", 50);
    // Late evidence on the first of the 50 changes neither the sample nor its order.
    let before = Ledger::read(&db.db, Time::LATEST).unwrap();
    let first = &before.forecasts()[0];
    let setup = first.frame.setup.digest();
    deliver(
        &db,
        &s,
        &Stub::default(),
        &received("earlier", mon("09:05"), "chat", MAYA),
        t("2026-03-08T12:00:00Z"),
    );
    let revised = Ledger::read(&db.db, Time::LATEST).unwrap();
    assert_eq!(
        revised.current(&first.id).unwrap().cites,
        [EventId::new("earlier")]
    );
    assert_eq!(
        scoring::calibrate::calibration(&revised, &setup, monday)
            .unwrap()
            .fitted_on,
        50
    );
    assert_eq!(
        scoring::calibrate::display(&revised, &setup, monday),
        scoring::calibrate::display(&before, &setup, monday)
    );
    let (opened, _) = deliver(
        &db,
        &s,
        &Stub::saying(0.9),
        &sent("next", monday, "chat", MAYA),
        monday,
    );
    assert!(opened[0].calibrated, "pooled across the three of them");
    let map = Platt::fit(&ps, &ys).unwrap();
    let committed = p_yes(&opened[0].forecast.distribution);
    assert!(
        (committed - map.map(0.9)).abs() < 1e-9,
        "{committed} != {}",
        map.map(0.9)
    );
    assert!(committed < 0.8, "half of them replied");

    let l = Ledger::read(&db.db, Time::LATEST).unwrap();
    let row = l
        .rows()
        .into_iter()
        .find(|r| r.id == opened[0].forecast.id)
        .unwrap();
    assert_eq!(
        row.said, opened[0].forecast.distribution,
        "the probability committed is the one displayed"
    );
}

#[test]
fn a_prediction_under_the_display_threshold_is_stored_scored_and_not_shown() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("display");
    let stub = Stub::saying(0.9);
    let mut first = None;
    for i in 0..20 {
        let at = mon("09:00").plus(kernel::nouns::Span(1200 * i));
        let (opened, _) = deliver(
            &db,
            &s,
            &stub,
            &sent(&format!("m{i}"), at, "chat", MAYA),
            at,
        );
        first.get_or_insert(opened[0].clone());
        let r = at.plus(kernel::nouns::Span(600));
        deliver(
            &db,
            &s,
            &stub,
            &received(&format!("r{i}"), r, "chat", MAYA),
            r,
        );
    }
    let first = first.unwrap();
    assert!(
        !first.shown,
        "nothing is shown before there is a record to show it on"
    );

    let (chat, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m-chat", mon("17:00"), "chat", DAN),
        mon("17:00"),
    );
    assert!(chat[0].shown, "twenty right: shown");
    let (mail, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("m-mail", mon("17:05"), "mail", DAN),
        mon("17:05"),
    );
    assert!(!mail[0].shown, "kept per question template");

    let l = Ledger::read(&db.db, Time::LATEST).unwrap();
    let row = l
        .rows()
        .into_iter()
        .find(|r| r.id == first.forecast.id)
        .unwrap();
    assert!(!row.shown);
    assert!(row.score.is_some(), "stored and scored");
    let chat_row = l
        .rows()
        .into_iter()
        .find(|r| r.id == chat[0].forecast.id)
        .unwrap();
    assert!(chat_row.shown);
}

// ---------------------------------------------------------------------------
// Selection and tier badges, from ledger rows

fn key(id: &str, grounding: Grounding) -> BehaviourKey {
    BehaviourKey {
        behaviour: BehaviourId::new(id),
        class: grounding,
        form: "toy_fill".into(),
        form_version: "1".into(),
    }
}

fn setup(behaviours: Vec<BehaviourKey>, model: &str) -> SetupKey {
    SetupKey {
        template: QuestionTemplateId::new(FILLED_BY),
        observer: None,
        behaviours,
        model: Some(model.into()),
        prompts: None,
    }
}

/// A forecast of `setup` for the question opened at `hour` on Monday, settled `outcome`
/// and scored, with the baselines given.
#[allow(clippy::too_many_arguments)]
fn scored(
    rows: &mut Vec<Row>,
    world: &kernel::engine::World,
    setup: &SetupKey,
    origin: Origin,
    hour: i64,
    p: f64,
    outcome: &str,
    baselines: [f64; 3],
) {
    let opened = mon("00:00").plus(hours(hour));
    let template = &world.schema.questions[&QuestionTemplateId::new(FILLED_BY)];
    let question = template.fill(EntityId::new("pump-1"), opened, Vec::new());
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: question.due,
        seed: 1,
        setup: setup.clone(),
    };
    let f = Forecast::new(question, frame, yes_no(p), origin, opened);
    let settled_at = opened.plus(hours(7));
    let r = Resolution {
        id: format!("res-{}", f.id),
        forecast: f.id.clone(),
        found: Resolved::Value(Value::Text(outcome.into())),
        by: SettledBy::Rule,
        cites: Vec::new(),
        as_of: settled_at,
        recorded_at: settled_at,
    };
    let names = [
        scoring::ledger::GLOBAL_BASE_RATE,
        scoring::ledger::PAST_FREQUENCY,
        scoring::ledger::LAST_OUTCOME,
    ];
    let s = Score {
        id: format!("score-{}", f.id),
        forecast: f.id.clone(),
        of: r.id.clone(),
        rule: Rule::Brier,
        value: kernel::ledger::Loss::Number(brier(&p_map(p), outcome)),
        baselines: names
            .iter()
            .map(|n| n.to_string())
            .zip(baselines.map(kernel::ledger::Loss::Number))
            .collect(),
        setup: setup.digest(),
        recorded_at: settled_at,
    };
    rows.extend([Row::Forecast(f), Row::Resolution(r), Row::Score(s)]);
}

fn p_map(p: f64) -> BTreeMap<String, f64> {
    BTreeMap::from([("yes".into(), p), ("no".into(), 1.0 - p)])
}

const PUMP_RULE: &str = "_toy/pump_fill_rule-v1";

/// The toy pack with a second behaviour for the pump's fills, inactive, by rule.
fn with_candidate() -> kernel::engine::World {
    let (_pack, mut world) = toy();
    let mut rule = world.schema.behaviours[&BehaviourId::new(PUMP_FILL)].clone();
    rule.behaviour = BehaviourId::new(PUMP_RULE);
    rule.grounding = Grounding::Rule;
    rule.active = false;
    world.schema.behaviours.insert(rule.behaviour.clone(), rule);
    world
}

fn active(world: &kernel::engine::World, ledger: &Ledger) -> BehaviourId {
    let selection = select(&world.schema, ledger);
    let target = (
        kernel::nouns::KindId::new("_toy/pump"),
        Target::Event(EventType::new("_toy/filled")),
    );
    let chosen = selection.active[&target].clone();
    let applied = selection.apply(&world.schema);
    let on: Vec<&BehaviourId> = applied
        .behaviours
        .values()
        .filter(|b| b.active && b.governs == target.1)
        .map(|b| &b.behaviour)
        .collect();
    assert_eq!(on, [&chosen], "exactly one active");
    chosen
}

#[test]
fn one_behaviour_is_active_per_governed_thing_the_best_on_the_same_questions() {
    let world = with_candidate();
    let a = setup(vec![key(PUMP_FILL, Grounding::Assumed)], "m");
    let b = setup(vec![key(PUMP_RULE, Grounding::Rule)], "m");
    let base = [0.5, 0.5, 0.5];

    // Nothing scored under both: the one active stays, though the other is simpler.
    assert_eq!(active(&world, &Ledger::default()).as_str(), PUMP_FILL);

    // A is good on four questions B never saw, and bad on the one both were scored on.
    let mut rows = Vec::new();
    for hour in [1, 2, 4, 5] {
        scored(
            &mut rows,
            &world,
            &a,
            Origin::Shadow,
            hour,
            0.9,
            "yes",
            base,
        );
    }
    scored(&mut rows, &world, &a, Origin::Shadow, 3, 0.1, "yes", base);
    scored(&mut rows, &world, &b, Origin::Backtest, 3, 0.5, "yes", base);
    assert_eq!(active(&world, &Ledger::from_rows(rows)).as_str(), PUMP_RULE);

    // A tie goes to the simpler.
    let mut rows = Vec::new();
    scored(&mut rows, &world, &a, Origin::Shadow, 1, 0.7, "yes", base);
    scored(&mut rows, &world, &b, Origin::Backtest, 1, 0.7, "yes", base);
    assert_eq!(active(&world, &Ledger::from_rows(rows)).as_str(), PUMP_RULE);

    // Better on the same questions wins, even if not simpler.
    let mut rows = Vec::new();
    scored(&mut rows, &world, &a, Origin::Shadow, 1, 0.9, "yes", base);
    scored(&mut rows, &world, &b, Origin::Backtest, 1, 0.7, "yes", base);
    assert_eq!(active(&world, &Ledger::from_rows(rows)).as_str(), PUMP_FILL);
}

#[test]
fn tier_badges_3_and_4_belong_to_one_template_under_one_set_up() {
    let world = with_candidate();
    let s = setup(vec![key(PUMP_FILL, Grounding::Assumed)], "m");
    let digest = s.digest();
    let base = [0.5, 0.5, 2.0];
    let many = |n: usize, wrong_every: Option<usize>, base: [f64; 3], origin: Origin| {
        let mut rows = Vec::new();
        for i in 0..n {
            let wrong = wrong_every.is_some_and(|k| i % k == 0);
            let outcome = if wrong { "no" } else { "yes" };
            scored(
                &mut rows,
                &world,
                &s,
                origin,
                i as i64 * 8,
                0.9,
                outcome,
                base,
            );
        }
        rows
    };

    assert_eq!(
        badge(
            &Ledger::from_rows(many(29, None, base, Origin::Shadow)),
            &digest
        ),
        None
    );
    assert_eq!(
        badge(
            &Ledger::from_rows(many(30, None, base, Origin::Shadow)),
            &digest
        ),
        Some(Tier::Scored)
    );
    // Backtests do not count.
    let mut rows = many(29, None, base, Origin::Shadow);
    // The same questions in the backtest ledger: another origin, another forecast.
    rows.extend(many(31, None, base, Origin::Backtest));
    assert_eq!(badge(&Ledger::from_rows(rows), &digest), None);
    // Beaten by one baseline: no badge.
    assert_eq!(
        badge(
            &Ledger::from_rows(many(30, None, [0.5, 0.01, 2.0], Origin::Shadow)),
            &digest
        ),
        None
    );
    // Fifty, its 80% ranges always hold: they hold too often for tier 4.
    assert_eq!(
        badge(
            &Ledger::from_rows(many(50, None, base, Origin::Shadow)),
            &digest
        ),
        Some(Tier::Scored)
    );
    // Fifty, one in five wrong: they hold 80% of the time.
    assert_eq!(
        badge(
            &Ledger::from_rows(many(50, Some(5), base, Origin::Shadow)),
            &digest
        ),
        Some(Tier::Calibrated)
    );
    // Another set-up has earned nothing.
    let other = setup(vec![key(PUMP_FILL, Grounding::Assumed)], "another model");
    assert_eq!(
        badge(
            &Ledger::from_rows(many(50, Some(5), base, Origin::Shadow)),
            &other.digest()
        ),
        None
    );
}

#[test]
fn unlike_decimal_losses_cannot_choose_a_behaviour_together() {
    use kernel::api::{self, LogId, Store};
    use kernel::questions::{AnswerShape, Distribution, Predicate};

    let world = with_candidate();
    let db = Folder::new("decimal-selection");
    let scoring = Scoring::new(&world, vec![], Calendars::default());
    for (start, unit) in [(mon("09:00"), "USD"), (tue("09:00"), "EUR")] {
        let mut q = world.schema.questions[&QuestionTemplateId::new(FILLED_BY)].fill(
            "pump-1".into(),
            start,
            vec![],
        );
        q.template = QuestionTemplateId::new(format!("fx/{}-v1", unit.to_lowercase()));
        q.answer = AnswerShape::Number {
            unit: format!("decimal:{unit}"),
        };
        q.settle = Some(Predicate::Latest {
            event: "transaction".into(),
            field: "amount".into(),
        });
        for (id, grounding, prediction) in [
            (PUMP_FILL, Grounding::Assumed, "1"),
            (PUMP_RULE, Grounding::Rule, "2"),
        ] {
            let mut setup = setup(vec![key(id, grounding)], "m");
            setup.template = q.template.clone();
            let frame = Frame {
                as_of: start,
                recorded_at: start,
                horizon: q.due,
                seed: 1,
                setup,
            };
            let distribution = Distribution::Decimal {
                unit: unit.into(),
                points: Box::new(std::array::from_fn(|_| prediction.parse().unwrap())),
            };
            let f = Forecast::new(q.clone(), frame, distribution, Origin::Shadow, start);
            api::commit(&*db, &f, &*scoring.observers()).unwrap();
        }
        let mut e = Event::draft(
            "transaction",
            q.due,
            vec![q.subject.clone()],
            BTreeMap::from([
                ("currency".into(), Value::Text(unit.into())),
                ("amount".into(), Value::Text("2.00".into())),
            ]),
        );
        e.id = EventId::new(unit);
        e.recorded_at = q.due;
        db.append(
            LogId::Observed,
            q.due,
            &[Row::Event(e)],
            Some(&cursor("file", q.due)),
        )
        .unwrap();
        assert_eq!(scoring.settle(&*db, q.due).unwrap().scored, 2);
        let ledger = Ledger::read(&*db, q.due).unwrap();
        // Rule wins on USD alone. Pooling would also pick it after EUR arrives.
        // With no single comparable mean, the schema's active candidate stays.
        assert_eq!(
            active(&world, &ledger).as_str(),
            if unit == "USD" { PUMP_RULE } else { PUMP_FILL }
        );
    }
}
