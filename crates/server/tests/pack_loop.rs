//! Issue 63: a pack's dated events and the stored relations, in the production loop.
//!
//! The pack is `fixtures/packs/plan`, invented: Atlas, owned by Maya, and Beacon, which
//! depends on Atlas. A milestone set on a project is a dated event the pack declares:
//! its choice `plan/set_milestone` injects one and opens `plan/lands_within-v1`. Its
//! records come in as an invented tracker's export, read through the pack's own column
//! mapping, by `POST /add` on a server started with the production registry and the
//! app's own model, the kernel's engine.
//!
//! - Acceptance 1: one milestone opens exactly one question, about the project it names,
//!   and importing it again changes nothing.
//! - Acceptance 2: the engine plays over the relations the store holds, and a view built
//!   for one entity holds only what a relation carries to it. Who a handle is follows
//!   the identity links, before and after a confirmed merge, its undoing, and a restart.
//! - Acceptance 3: once the pack is archived (#36 writes the mark), a new milestone opens
//!   nothing, and the forecast it opened before still settles and replays.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ingest::Identities;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::engine::view_of;
use kernel::ledger::{Origin, Resolved};
use kernel::nouns::{Entity, EntityId, Event, KindId, Relation, RelationTypeId, Span, Time, Value};
use kernel::questions::Distribution;
use kernel::schema::checks::{PointCheck, Tier, check_pack};
use kernel::schema::fixtures::Fixtures;
use kernel::schema::{Pack, load_pack};
use schedule::ManualClock;
use scoring::ledger::Ledger;
use scoring::{Predictor, Seen};
use server::wire::{self, Scored};
use server::{Running, ServerFile};
use store::Db;
use support::*;

/// The app's own wiring: the kernel's engine makes every forecast.
type W = Scored;

const STATED: &str = "2026-11-25T09:00:00Z";
const SINCE: &str = "2026-11-01T00:00:00Z";

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fixture(rel: &str) -> PathBuf {
    manifest().join("tests/fixtures").join(rel)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

fn entity(id: &str, kind: &str, key: &str, value: &str) -> Entity {
    Entity {
        id: EntityId::new(id),
        kind: KindId::new(kind),
        keys: BTreeMap::from([(key.to_owned(), value.to_owned())]),
        stated: BTreeMap::new(),
    }
}

fn relation(kind: &str, from: &str, to: &str) -> Relation {
    Relation {
        kind: RelationTypeId::new(kind),
        from: EntityId::new(from),
        to: EntityId::new(to),
        since: t(SINCE),
        until: None,
    }
}

/// A data folder with the plan pack in `packs/`, its kinds, Atlas, Beacon and Maya in
/// the store, and the three relations of its fixture world unless `related` is false.
fn plan_folder(name: &str, related: bool) -> PathBuf {
    let root = folder(name);
    copy_dir(&fixture("packs/plan"), &root.join("packs/plan"));
    let db = Db::open(&root).unwrap();
    let packs = wire::packs(&root).expect("the plan pack loads");
    let at = t(STATED);
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    for e in [
        entity("atlas", "plan/project", "tracker", "ATL-1"),
        entity("beacon", "plan/project", "tracker", "BCN-1"),
        entity("maya", "plan/person", "email", "maya@example.invalid"),
    ] {
        db.put_entity(&e, at).unwrap();
    }
    if related {
        for r in [
            relation("plan/owns", "maya", "atlas"),
            relation("plan/owned_by", "atlas", "maya"),
            relation("plan/depends_on", "beacon", "atlas"),
        ] {
            db.put_relation(&r, at).unwrap();
        }
    }
    root
}

fn plan_server(root: &Path, clock: &Arc<ManualClock>) -> Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::pack_routes::routes(),
        server::ingest_routes::routes::<W>(),
    ]))
}

/// `POST /add` of one file through the importer or pack layout `format`.
fn add(file: &ServerFile, path: &Path, format: &str, source: &str) -> serde_json::Value {
    let (code, body) = send_json(
        file,
        "POST",
        "/add",
        &serde_json::json!({
            "path": path, "format": format, "source": source,
            "me": ["sam@example.invalid"],
        }),
    );
    assert_eq!(code, 200, "{body}");
    body
}

fn ledger(db: &Db) -> Ledger {
    Ledger::read(db, Time::LATEST).unwrap()
}

fn observed(db: &Db) -> Vec<Event> {
    db.read(
        LogId::Observed,
        &Cut {
            recorded_at: Time::LATEST,
        },
    )
    .unwrap()
    .rows
    .into_iter()
    .filter_map(|r| match r {
        Row::Event(e) => Some(e),
        _ => None,
    })
    .collect()
}

fn of_kind<'e>(events: &'e [Event], kind: &str) -> &'e Event {
    events
        .iter()
        .find(|e| e.kind.as_str() == kind)
        .unwrap_or_else(|| panic!("no {kind} in the observed log"))
}

fn p_yes(d: &Distribution) -> f64 {
    match d {
        Distribution::Outcomes(p) => p["yes"],
        other => panic!("not named outcomes: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// The pack

fn sources_point(pack: &Pack, _: &Fixtures) -> Vec<String> {
    match sources::files::table::pack_mappings(pack) {
        Ok(_) => Vec::new(),
        Err(reasons) => reasons,
    }
}

#[test]
fn the_plan_pack_is_valid_and_replays_its_fixtures() {
    let dir = fixture("packs/plan");
    let report = check_pack(
        &dir,
        &[],
        &forms::all(),
        &[PointCheck {
            point: "source",
            check: &sources_point,
        }],
    );
    assert_eq!(report.reasons, Vec::<String>::new());
    assert_eq!(report.tier, Tier::Runs);
}

#[test]
#[ignore = "writes fixtures/expected-run.json; run it only when the pack's run is meant to change"]
fn write_the_expected_run() {
    let dir = fixture("packs/plan");
    let pack = load_pack(&dir, &[]).unwrap();
    let fixtures = kernel::schema::fixtures::load_fixtures(&pack).unwrap();
    let run = fixtures.run.as_ref().unwrap();
    let runs = kernel::engine::run_set(
        &fixtures.world,
        &forms::all(),
        &fixtures.history(&run.frame),
        &run.frame,
        &run.choice,
        run.runs,
        1,
    )
    .unwrap();
    fs::write(
        dir.join("fixtures/expected-run.json"),
        kernel::engine::log_bytes(&runs),
    )
    .unwrap();
}

// ---------------------------------------------------------------------------
// Acceptance 1: a dated event opens exactly one question, once.

#[test]
fn a_milestone_imported_through_the_production_registry_opens_one_question_once() {
    let root = plan_folder("plan-opens", true);
    let clock = clock();
    let running = plan_server(&root, &clock);
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();

    let first = add(
        &file,
        &fixture("plan/milestones.csv"),
        "plan/milestones",
        "tracker",
    );
    assert_eq!(first["counts"]["added"], 1, "{first}");

    let l = ledger(&db);
    assert_eq!(l.forecasts().len(), 1, "{:#?}", l.forecasts());
    let f = &l.forecasts()[0];
    assert_eq!(f.question.template.as_str(), "plan/lands_within-v1");
    assert_eq!(f.question.subject.as_str(), "atlas", "the project it names");
    assert_eq!(f.question.opened, t("2026-11-30T10:00:00Z"));
    assert_eq!(f.question.due, t("2026-12-14T10:00:00Z"), "its two weeks");
    assert_eq!(f.origin, Origin::Shadow, "live: its window is open");
    let milestone = of_kind(&observed(&db), "plan/milestone").clone();
    assert_eq!(f.question.stimulus.as_ref(), Some(&milestone.id));

    // The same import again: its cursor is past the file, so nothing is read again.
    let again = add(
        &file,
        &fixture("plan/milestones.csv"),
        "plan/milestones",
        "tracker",
    );
    assert_eq!(again["counts"]["added"], 0, "{again}");
    // The same rows by a second route: one record seen two ways, and no new forecast.
    let copy = add(
        &file,
        &fixture("plan/milestones.csv"),
        "plan/milestones",
        "tracker-copy",
    );
    assert_eq!(copy["counts"]["added"], 0, "{copy}");
    assert_eq!(copy["counts"]["linked"], 1, "{copy}");
    assert_eq!(observed(&db).len(), 1);
    assert_eq!(ledger(&db).forecasts(), l.forecasts());
    running.stop();
}

// ---------------------------------------------------------------------------
// Acceptance 2: relations and handles.

/// The forecast one milestone on Atlas opens, in a folder with or without the relations.
fn milestone_forecast(name: &str, related: bool) -> f64 {
    let root = plan_folder(name, related);
    let clock = clock();
    let running = plan_server(&root, &clock);
    add(
        running.info(),
        &fixture("plan/milestones.csv"),
        "plan/milestones",
        "tracker",
    );
    running.stop();
    let l = ledger(&Db::open(&root).unwrap());
    assert_eq!(l.forecasts().len(), 1);
    p_yes(&l.forecasts()[0].distribution)
}

#[test]
fn the_engine_plays_a_forecast_over_the_relations_the_store_holds() {
    // Maya hears of the milestone only through `plan/owns`, and Atlas of her commitment
    // only through `plan/owned_by`: 0.8 × 0.7 of the runs land, give or take the draw.
    let with = milestone_forecast("plan-related", true);
    assert!((0.3..0.8).contains(&with), "p(yes) = {with}");
    // With no relation stored, nothing reaches Maya and no run lands.
    let without = milestone_forecast("plan-unrelated", false);
    assert_eq!(without, 0.0);
}

#[test]
fn an_entity_sees_only_what_a_stored_relation_carries_to_it() {
    let root = plan_folder("plan-views", true);
    let clock = clock();
    let running = plan_server(&root, &clock);
    for (csv, layout) in [
        ("milestones", "plan/milestones"),
        ("slips", "plan/slips"),
        ("notes", "plan/notes"),
    ] {
        add(
            running.info(),
            &fixture(&format!("plan/{csv}.csv")),
            layout,
            csv,
        );
    }
    running.stop();

    let db = Db::open(&root).unwrap();
    let found = wire::Loop::read(&db).unwrap();
    let world = &found.world;
    assert_eq!(world.relations.len(), 3, "{:#?}", world.relations);
    let events = observed(&db);
    let milestone = of_kind(&events, "plan/milestone");
    let slip = of_kind(&events, "plan/slipped");
    let note = of_kind(&events, "plan/note");
    let ids =
        |names: &[&str]| -> Vec<EntityId> { names.iter().map(|n| EntityId::new(*n)).collect() };

    // Where the engine routes each one: Atlas, and whoever a relation carries it to.
    assert_eq!(world.route(milestone), ids(&["atlas", "maya"]));
    assert_eq!(world.route(slip), ids(&["atlas", "beacon"]));
    assert_eq!(world.route(note), ids(&["atlas"]));

    // What each sees, as the engine builds a view for every reaction.
    let sees = |who: &str| -> Vec<String> {
        view_of(world, &EntityId::new(who), Time::LATEST, &events, &[])
            .unwrap()
            .events
            .iter()
            .map(|e| e.kind.to_string())
            .collect()
    };
    assert_eq!(sees("maya"), vec!["plan/milestone"]);
    assert_eq!(sees("beacon"), vec!["plan/slipped"]);
    assert_eq!(
        sees("atlas"),
        vec!["plan/milestone", "plan/slipped", "plan/note"]
    );
}

/// One message from you to `to`, sent on Monday 30 November 2026 at `hour`:00, as an
/// mbox file of its own.
fn message(n: usize, hour: u32, to: &str) -> PathBuf {
    let dir = scratch("plan-mail");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("sent-{n}.mbox"));
    fs::write(
        &path,
        format!(
            "From sam@example.invalid Mon Nov 30 {hour:02}:00:00 2026\n\
             Message-ID: <s{n}.sam@example.invalid>\n\
             Date: Mon, 30 Nov 2026 {hour:02}:00:00 +0000\n\
             From: Sam Ode <sam@example.invalid>\nTo: {to}\n\
             Subject: Atlas date, note {n}\n\nCan you confirm the Atlas date?\n\n"
        ),
    )
    .unwrap();
    path
}

/// Who the production loop says the alias is now, and the subject of the forecast that
/// a new message to it, sent at `hour`:00, opens.
fn resolves(root: &Path, running: &Running, n: usize, hour: u32) -> (String, String) {
    const ALIAS: &str = "maya.alt@example.invalid";
    let db = Db::open(root).unwrap();
    let owner = wire::Loop::read(&db)
        .unwrap()
        .scoring()
        .handles()
        .owner(ALIAS)
        .map(ToString::to_string)
        .unwrap_or_default();
    let before = ledger(&db).forecasts().len();
    add(running.info(), &message(n, hour, ALIAS), "mbox", "mail");
    let l = ledger(&db);
    assert_eq!(l.forecasts().len(), before + 1, "message {n} opens one");
    let newest = l
        .forecasts()
        .iter()
        .max_by_key(|f| f.question.opened)
        .unwrap();
    (owner, newest.question.subject.to_string())
}

#[test]
fn a_handle_follows_a_confirmed_merge_its_undoing_and_a_restart() {
    let root = plan_folder("plan-handles", true);
    let db = Db::open(&root).unwrap();
    // Maya again, under an address only another entity's key names.
    db.put_entity(
        &entity("m-hale", "plan/person", "email", "maya.alt@example.invalid"),
        t(STATED),
    )
    .unwrap();
    let ids = Identities::open(&db).unwrap();
    ids.link(
        "maya@example.invalid",
        &EntityId::new("maya"),
        &["key"],
        t(STATED),
    )
    .unwrap();
    ids.link(
        "maya.alt@example.invalid",
        &EntityId::new("m-hale"),
        &["key"],
        t(STATED),
    )
    .unwrap();
    let clock = clock();

    let running = plan_server(&root, &clock);
    let seen = resolves(&root, &running, 1, 10);
    assert_eq!(seen, ("m-hale".into(), "m-hale".into()), "before the merge");

    // Your yes: two different matching signals.
    let merge = ids
        .merge(
            &EntityId::new("m-hale"),
            &EntityId::new("maya"),
            &["same display name", "same people in the thread"],
            t("2026-11-30T10:30:00Z"),
        )
        .unwrap();
    let seen = resolves(&root, &running, 2, 11);
    assert_eq!(seen, ("maya".into(), "maya".into()), "after the merge");
    running.stop();

    let running = plan_server(&root, &clock);
    let seen = resolves(&root, &running, 3, 12);
    assert_eq!(
        seen,
        ("maya".into(), "maya".into()),
        "merged, after a restart"
    );

    ids.unmerge(&merge, t("2026-11-30T12:30:00Z")).unwrap();
    let seen = resolves(&root, &running, 4, 13);
    assert_eq!(
        seen,
        ("m-hale".into(), "m-hale".into()),
        "after the undoing"
    );
    running.stop();

    let running = plan_server(&root, &clock);
    let seen = resolves(&root, &running, 5, 14);
    assert_eq!(
        seen,
        ("m-hale".into(), "m-hale".into()),
        "undone, after a restart"
    );
    running.stop();
}

// ---------------------------------------------------------------------------
// Acceptance 3: an archived pack opens nothing new, and what it opened still settles
// and replays.

#[test]
fn an_archived_pack_opens_nothing_new_and_its_open_forecast_settles_and_replays() {
    let root = plan_folder("plan-archived", true);
    let clock = clock();
    let running = plan_server(&root, &clock);
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();

    add(
        &file,
        &fixture("plan/milestones.csv"),
        "plan/milestones",
        "tracker",
    );
    let opened = ledger(&db).forecasts().to_vec();
    assert_eq!(opened.len(), 1, "{opened:#?}");
    let f = opened[0].clone();

    // Use the same archive route as the command, on a pre-existing pack folder.
    clock.advance(Span(3_600));
    let (status, body) = send_json(
        &file,
        "POST",
        "/pack/remove",
        &serde_json::json!({"pack":"plan"}),
    );
    assert_eq!(status, 200, "{body}");

    // A second milestone on Atlas is stored, and opens nothing.
    let later = add(
        &file,
        &fixture("plan/milestones-later.csv"),
        "plan/milestones",
        "tracker-later",
    );
    assert_eq!(later["counts"]["added"], 1, "{later}");
    assert_eq!(
        ledger(&db).forecasts(),
        &opened[..],
        "an archived pack opens nothing"
    );

    // Atlas lands inside its two weeks: the forecast that was open settles, yes.
    clock.set(t("2026-12-03T09:00:00Z"));
    let landed = add(
        &file,
        &fixture("plan/landings.csv"),
        "plan/landings",
        "landings",
    );
    assert_eq!(landed["counts"]["added"], 1, "{landed}");
    let l = ledger(&db);
    let settled = l.current(&f.id).expect("the open forecast settles");
    assert_eq!(settled.found, Resolved::Value(Value::Text("yes".into())));
    running.stop();

    // Its frame played again over the world as the loop reads it now gives what it gave.
    let found = wire::Loop::read(&db).unwrap();
    let events = observed(&db);
    let stimulus = events
        .iter()
        .find(|e| Some(&e.id) == f.question.stimulus.as_ref())
        .expect("its stimulus is stored");
    let history = kernel::engine::history(&events, f.frame.as_of, f.frame.recorded_at);
    let view = view_of(
        &found.world,
        &f.question.subject,
        f.frame.as_of,
        &history,
        &[],
    )
    .unwrap();
    let forms = forms::all();
    let scoring = found.scoring();
    let observers = scoring.observers();
    let engine = scoring::Engine {
        world: &found.world,
        forms: &forms,
        observers: &*observers,
        runs: wire::RUNS,
        threads: 1,
    };
    let seen = Seen {
        stimulus,
        history: &history,
        view: &view,
    };
    let again = engine.predict(&f.question, &f.frame, &seen).unwrap();
    assert_eq!(again, Some(f.distribution), "the forecast replays");
}
