//! The work pack (package 5.1, issue 29): projects and their dates, the second field.
//!
//! - Done when 1: the pack reaches tier 2 on its own fixtures, with the people pack it
//!   uses, and the trigger, intake, source and reference points checked beside the
//!   kernel's (Builds 1, 3, 4 and 5).
//! - Build 2: a project's date comes by rule, in working days from its start; whether it
//!   misses that date, and by how many days, are fitted on the finished projects in its
//!   own fixtures.
//! - Build 3: the date at risk fires for a project whose date moved and that has not
//!   landed, and drafts its choices as a situation.
//! - Done when 2: a date question opens from a tracker export and settles from the next
//!   export, through the production registry and the app's own model.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use advisor::runs::{self, Lead, Plan, Runs};
use advisor::situations::choices::{self, Role};
use advisor::triggers;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::engine::{log_bytes, run_set};
use kernel::ledger::{Forecast, Resolved};
use kernel::nouns::{Change, Entity, EntityId, Event, KindId, QuestionTemplateId, Time, Value};
use kernel::questions::{AnswerShape, Distribution};
use kernel::schema::checks::{PointCheck, Tier, check_pack};
use kernel::schema::fixtures::{Fixtures, load_fixtures};
use kernel::schema::{BehaviourDef, Grounding, Pack, load_pack};
use learn::reference::Reference;
use schedule::ManualClock;
use scoring::ledger::Ledger;
use serde::Deserialize;
use server::wire::{self, Scored};
use server::{Running, ServerFile};
use stats::survival::{Timing, Wait};
use store::Db;
use support::*;

const DAY: f64 = 86_400.0;

fn packs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

fn dir() -> PathBuf {
    packs().join("work")
}

fn people() -> Pack {
    load_pack(&packs().join("people"), &[]).expect("the people pack loads")
}

fn work() -> Pack {
    load_pack(&dir(), &[&people()]).expect("the work pack loads")
}

fn yaml_files(pack: &Pack, sub: &str) -> Vec<(String, String)> {
    let mut files: Vec<PathBuf> = fs::read_dir(pack.dir.join(sub))
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.sort();
    files
        .into_iter()
        .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        .map(|p| {
            let name = format!("{sub}/{}", p.file_name().unwrap().to_string_lossy());
            (name, fs::read_to_string(&p).unwrap())
        })
        .collect()
}

fn listed(pack: &Pack, point: &str) -> BTreeSet<String> {
    pack.manifest
        .adds
        .as_ref()
        .and_then(|a| a.others.get(point))
        .map(|l| l.iter().cloned().collect())
        .unwrap_or_default()
}

fn declared(pack: &Pack) -> BTreeSet<&str> {
    pack.full.event_types.keys().map(|e| e.as_str()).collect()
}

fn behaviour<'p>(pack: &'p Pack, id: &str) -> &'p BehaviourDef {
    pack.schema
        .behaviours
        .iter()
        .find(|(b, _)| b.as_str() == id)
        .map(|(_, b)| b)
        .unwrap_or_else(|| panic!("the pack has no behaviour {id}"))
}

// ---------------------------------------------------------------------------
// The points a library crate owns, checked at tier 2.

/// Triggers, read by the advisor's own loader: each loads, starts on and reads events
/// some kind declares, and "do nothing" is among what it opens.
fn trigger_point(pack: &Pack, _: &Fixtures) -> Vec<String> {
    let (found, mut out) = triggers::load(std::slice::from_ref(pack));
    let events = declared(pack);
    let mut names = BTreeSet::new();
    for t in &found {
        names.insert(t.trigger.clone());
        let at = &t.trigger;
        for e in std::iter::once(&t.after).chain(t.fires_unless.reads()) {
            if !events.contains(e.as_str()) {
                out.push(format!("{at}: reads {e}, which no kind declares"));
            }
        }
        let nothing = t.opens.choices.iter().any(|c| {
            pack.full
                .choices
                .get(c)
                .is_some_and(|c| c.change == Change::Nothing)
        });
        if !nothing {
            out.push(format!("{at}: \"do nothing\" is not among its choices"));
        }
    }
    if names != listed(pack, "triggers") {
        out.push(format!(
            "adds.triggers lists {:?}, and triggers/ holds {names:?}",
            listed(pack, "triggers")
        ));
    }
    out
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intake {
    intake: String,
    #[serde(rename = "for")]
    for_kind: KindId,
    about: String,
    questions: Vec<Ask>,
    counts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    ask: String,
    answer: String,
}

/// Intake, in the people pack's format: one kind, your own account of one episode first,
/// five questions at most, and event types the app counts from records.
fn intake_point(pack: &Pack, _: &Fixtures) -> Vec<String> {
    let mut out = Vec::new();
    let mut names = BTreeSet::new();
    let events = declared(pack);
    for (file, text) in yaml_files(pack, "intake") {
        let i: Intake = match serde_saphyr::from_str(&text) {
            Ok(i) => i,
            Err(e) => {
                out.push(format!("{file}: {e}"));
                continue;
            }
        };
        names.insert(i.intake.clone());
        let at = format!("{file} ({})", i.intake);
        if !pack.schema.kinds.contains_key(&i.for_kind) || i.about.trim().is_empty() {
            out.push(format!("{at}: is not about a kind this pack adds"));
        }
        if i.questions.is_empty() || i.questions.len() > 5 {
            out.push(format!(
                "{at}: asks {} questions; one to five",
                i.questions.len()
            ));
        }
        if i.questions.first().is_none_or(|q| q.answer != "account") {
            out.push(format!(
                "{at}: does not start with your own account of one episode"
            ));
        }
        if i.questions.iter().any(|q| q.ask.trim().is_empty()) {
            out.push(format!("{at}: a question asks nothing"));
        }
        for e in &i.counts {
            if !events.contains(e.as_str()) {
                out.push(format!("{at}: counts {e}, which no kind declares"));
            }
        }
    }
    if names != listed(pack, "intake") {
        out.push(format!(
            "adds.intake lists {:?}, and intake/ holds {names:?}",
            listed(pack, "intake")
        ));
    }
    out
}

/// Sources: the column mappings, checked by the table importer against the pack.
fn source_point(pack: &Pack, _: &Fixtures) -> Vec<String> {
    match sources::files::table::pack_mappings(pack) {
        Ok(_) => Vec::new(),
        Err(reasons) => reasons,
    }
}

/// Reference data, in the format `learn` grounds: an origin, a date, a population and a
/// licence, each given; each rate between 0 and 1, keyed by a question of this pack with
/// named outcomes, whose first outcome it is the chance of.
fn reference_point(pack: &Pack, _: &Fixtures) -> Vec<String> {
    let mut out = Vec::new();
    let mut names = BTreeSet::new();
    for (file, text) in yaml_files(pack, "reference") {
        let r: Reference = match serde_saphyr::from_str(&text) {
            Ok(r) => r,
            Err(e) => {
                out.push(format!("{file}: {e}"));
                continue;
            }
        };
        names.insert(r.name.clone());
        for (what, v) in [
            ("origin", &r.origin),
            ("date", &r.date),
            ("population", &r.population),
            ("licence", &r.licence),
        ] {
            if v.trim().is_empty() {
                out.push(format!("{file}: gives no {what}"));
            }
        }
        if r.rates.is_empty() {
            out.push(format!("{file}: has no rates"));
        }
        for (key, rate) in &r.rates {
            if !(0.0..=1.0).contains(rate) {
                out.push(format!("{file}: rate {key} is {rate}, not between 0 and 1"));
            }
            let named =
                pack.schema.questions.iter().any(|(q, t)| {
                    q.as_str() == key && matches!(t.answer, AnswerShape::Outcomes(_))
                });
            if !named {
                out.push(format!(
                    "{file}: rate {key} is not a question of this pack with named outcomes"
                ));
            }
        }
    }
    if names.is_empty() || names != listed(pack, "reference") {
        out.push(format!(
            "adds.reference lists {:?}, and reference/ holds {names:?}",
            listed(pack, "reference")
        ));
    }
    out
}

fn points() -> [PointCheck<'static>; 4] {
    [
        PointCheck {
            point: "trigger",
            check: &trigger_point,
        },
        PointCheck {
            point: "intake",
            check: &intake_point,
        },
        PointCheck {
            point: "source",
            check: &source_point,
        },
        PointCheck {
            point: "reference",
            check: &reference_point,
        },
    ]
}

fn seeded_run() -> Vec<kernel::engine::Run> {
    let pack = work();
    let fixtures = load_fixtures(&pack).expect("its fixtures load");
    let run = fixtures.run.as_ref().expect("it has a seeded run");
    run_set(
        &fixtures.world,
        &forms::all(),
        &fixtures.history(&run.frame),
        &run.frame,
        &run.choice,
        run.runs,
        1,
    )
    .expect("the run plays")
}

// ---------------------------------------------------------------------------
// Done when 1, and Build 1.

#[test]
fn the_work_pack_reaches_tier_2_on_its_own_fixtures() {
    let people = people();
    let report = check_pack(&dir(), &[&people], &forms::all(), &points());
    assert_eq!(report.reasons, Vec::<String>::new());
    assert_eq!(report.tier, Tier::Runs);
}

/// The pack adds three kinds: the project, the change put up for review (#131) and the
/// document (#184). Its team, its review meeting and a change's reviewer are the people pack's kinds, reached
/// through relations or named by events, not redefined here.
#[test]
fn a_project_is_its_own_kind_and_team_and_meeting_come_from_the_people_pack() {
    let pack = work();
    assert_eq!(pack.manifest.uses, vec!["people".to_owned()]);
    let kinds: Vec<&str> = pack.schema.kinds.keys().map(|k| k.as_str()).collect();
    assert_eq!(kinds, vec!["work/change", "work/document", "work/project"]);
    let reaches: BTreeSet<&str> = pack
        .schema
        .relation_types
        .values()
        .map(|r| r.to.as_str())
        .collect();
    for kind in ["people/team", "people/meeting", "people/person"] {
        assert!(
            reaches.contains(kind),
            "no relation reaches {kind}: {reaches:?}"
        );
        assert!(!pack.schema.kinds.contains_key(&KindId::new(kind)));
    }
}

// ---------------------------------------------------------------------------
// Build 2: dates by rule, slip fitted.

/// In every run of the seeded run, Atlas starts on Monday 2 March and its date comes
/// thirty working days later, on Monday 13 April, the time of day kept: six weeks, not
/// thirty days on the calendar. It lands only after its date has passed without it.
#[test]
fn a_projects_date_comes_by_rule_in_working_days_and_it_lands_only_after_a_miss() {
    let pack = work();
    let rule = behaviour(&pack, "work/date_by_plan-v1");
    assert_eq!(
        (rule.form.as_str(), rule.grounding),
        ("schedule", Grounding::Rule)
    );
    let runs = seeded_run();
    let (mut missed, mut landed) = (0, 0);
    for run in &runs {
        let at = |kind: &str| -> Vec<Time> {
            run.events
                .iter()
                .filter(|e| e.kind.as_str() == kind)
                .map(|e| e.at)
                .collect()
        };
        assert_eq!(
            at("work/started"),
            vec![t("2026-03-02T09:00:00Z")],
            "run {}",
            run.run
        );
        assert_eq!(
            at("work/due"),
            vec![t("2026-04-13T09:00:00Z")],
            "run {}",
            run.run
        );
        let miss = at("work/missed");
        let land = at("work/landed");
        assert!(miss.is_empty() || miss == at("work/due"), "run {}", run.run);
        assert!(
            land.iter().all(|l| miss.first().is_some_and(|m| m < l)),
            "run {} lands without a miss before it",
            run.run
        );
        missed += miss.len();
        landed += land.len();
    }
    assert!((1..12).contains(&missed), "{missed} of 12 runs missed");
    assert_eq!(landed, missed, "every miss lands inside the horizon");
}

/// The earliest event of one type for each project it names.
fn first_of(events: &[Event], kind: &str) -> BTreeMap<EntityId, Time> {
    let mut out: BTreeMap<EntityId, Time> = BTreeMap::new();
    for e in events.iter().filter(|e| e.kind.as_str() == kind) {
        for who in &e.entities {
            let t = out.entry(who.clone()).or_insert(e.at);
            *t = (*t).min(e.at);
        }
    }
    out
}

/// The chance of missing the date is the share of the fixtures' finished projects that
/// missed theirs, and the slip is the timing fit on how long each of those took to land
/// after its date, over the days-of-slip question's window. Both are fitted, not stated.
#[test]
fn slip_is_fitted_on_the_finished_projects_in_its_fixtures() {
    let pack = work();
    let fixtures = load_fixtures(&pack).unwrap();
    let landed = first_of(&fixtures.events, "work/landed");
    let missed = first_of(&fixtures.events, "work/missed");
    let slips: Vec<f64> = landed
        .iter()
        .filter_map(|(p, l)| {
            missed
                .get(p)
                .filter(|m| *m < l)
                .map(|m| l.since(*m).0 as f64 / DAY)
        })
        .collect();
    assert!(
        landed.len() >= 8,
        "fitted on {} finished projects",
        landed.len()
    );
    assert!(!slips.is_empty() && slips.len() < landed.len());

    let misses = behaviour(&pack, "work/misses-v1");
    assert_eq!(
        (misses.form.as_str(), misses.grounding, misses.active),
        ("base_rate", Grounding::Fitted, true)
    );
    let share = slips.len() as f64 / landed.len() as f64;
    assert_eq!(misses.params.get("rate"), Some(&Value::Number(share)));

    let slip = behaviour(&pack, "work/slip-v1");
    assert_eq!(
        (slip.form.as_str(), slip.grounding, slip.active),
        ("timing", Grounding::Fitted, true)
    );
    let window = pack
        .schema
        .questions
        .iter()
        .find(|(q, _)| q.as_str() == "work/slip_days-v1")
        .map(|(_, q)| q.horizon.0 as f64 / DAY)
        .expect("the days-of-slip question");
    let waits: Vec<Wait> = slips
        .iter()
        .map(|&duration| Wait {
            duration,
            observed: true,
        })
        .collect();
    let fit = Timing::fit(&waits, window).unwrap();
    assert_eq!(slip.params, forms::fitted::timing_params(&fit, "days"));
}

/// When the review fixtures are read: the end of the record the review timing is fitted
/// on, where a request still waiting is censored.
const REVIEWS_READ_TO: &str = "2026-03-30T09:00:00Z";

const HOUR: f64 = 3_600.0;

/// The review timing is the timing fit on every review request in the fixtures, asked of
/// you or waiting on a reviewer (#131): the hours from each to its change's first review
/// after it, censored where the change was merged first or where the fixtures end, over
/// the two-day window of "is it reviewed within two days?".
#[test]
fn reviews_are_fitted_on_the_review_requests_in_its_fixtures() {
    let pack = work();
    let fixtures = load_fixtures(&pack).unwrap();
    let end = t(REVIEWS_READ_TO);
    let changes: BTreeSet<&EntityId> = fixtures
        .world
        .entities
        .values()
        .filter(|e| e.kind.as_str() == "work/change")
        .map(|e| &e.id)
        .collect();
    let first_after = |kind: &str, change: &EntityId, after: Time| {
        fixtures
            .events
            .iter()
            .filter(|e| e.kind.as_str() == kind && e.touches(change) && e.at > after)
            .map(|e| e.at)
            .min()
    };
    let mut waits = Vec::new();
    for r in fixtures
        .events
        .iter()
        .filter(|e| matches!(e.kind.as_str(), "work/review_asked" | "work/review_waiting"))
    {
        let change = r
            .entities
            .iter()
            .find(|id| changes.contains(id))
            .expect("a request names its change");
        let reviewed = first_after("work/reviewed", change, r.at);
        let merged = first_after("work/merged", change, r.at);
        let hours = |at: Time| at.since(r.at).0 as f64 / HOUR;
        waits.push(match (reviewed, merged) {
            (Some(a), m) if m.is_none_or(|m| a <= m) => Wait {
                duration: hours(a),
                observed: true,
            },
            (_, Some(m)) => Wait {
                duration: hours(m),
                observed: false,
            },
            _ => Wait {
                duration: hours(end),
                observed: false,
            },
        });
    }
    assert_eq!(waits.len(), 18, "{waits:?}");

    let reviews = behaviour(&pack, "work/reviews-v1");
    assert_eq!(
        (
            reviews.form.as_str(),
            reviews.grounding,
            reviews.active,
            reviews.resumes
        ),
        ("timing", Grounding::Fitted, true, true)
    );
    let window = pack
        .schema
        .questions
        .iter()
        .find(|(q, _)| q.as_str() == "work/reviewed_within-v1")
        .map(|(_, q)| q.horizon.0 as f64 / HOUR)
        .expect("the reviewed-within question");
    let fit = Timing::fit(&waits, window).unwrap();
    assert_eq!(reviews.params, forms::fitted::timing_params(&fit, "hours"));
}

// ---------------------------------------------------------------------------
// Build 3: the date at risk.

/// Over the fixtures' log, the date at risk fires for Ember, whose date the tracker
/// moved and which did not land the next day, and not for Harbor, which did. What it
/// opens drafts as a situation: "do nothing" and "ask first" are both among the choices.
#[test]
fn the_date_at_risk_fires_for_a_project_whose_date_moved_and_drafts_a_situation() {
    let pack = work();
    let fixtures = load_fixtures(&pack).unwrap();
    let (found, problems) = triggers::load(std::slice::from_ref(&pack));
    assert_eq!(problems, Vec::<String>::new());
    let risk = found
        .iter()
        .find(|t| t.trigger == "work/date_at_risk-v1")
        .expect("a date-at-risk trigger");
    let now = t("2026-03-02T09:00:00Z");
    let fired = triggers::fire(risk, &fixtures.world, &fixtures.events, now, now);
    let subjects: Vec<&str> = fired.iter().map(|f| f.subject.as_str()).collect();
    assert_eq!(subjects, vec!["ember"], "{fired:#?}");

    let drafted = choices::draft(
        &fixtures.world,
        &risk.trigger,
        &risk.opens.choices,
        &fired[0].subject,
        &risk.weights,
        fired[0].at,
        &[],
    )
    .expect("its choices draft");
    let roles: Vec<Role> = drafted.iter().map(|d| d.role).collect();
    assert!(roles.contains(&Role::DoNothing), "{roles:?}");
    assert!(roles.contains(&Role::AskFirst), "{roles:?}");
}

/// Over the fixtures' log as of Friday 27 March at noon (#131): a review asked of you
/// that is not done within a day raises the overdue trigger, and a change of yours that
/// has had no review within two days raises the stalled one. Tomas's changes stall and
/// Dan's never do. Each drafts a situation with "do nothing" and "ask first" among its
/// choices, and every choice opens "is it reviewed within two days?", the one outcome a
/// run set ranks them on (#118).
#[test]
fn a_review_not_done_in_its_window_raises_a_situation_with_one_shared_outcome() {
    let pack = work();
    let fixtures = load_fixtures(&pack).unwrap();
    let (found, problems) = triggers::load(std::slice::from_ref(&pack));
    assert_eq!(problems, Vec::<String>::new());
    let now = t("2026-03-27T12:00:00Z");
    for (name, subjects, offered) in [
        (
            "work/review_overdue-v1",
            vec!["fjord-22", "fjord-23"],
            vec![
                "work/review_now",
                "work/say_when",
                "work/hand_on",
                "work/leave_review",
            ],
        ),
        (
            "work/review_stalled-v1",
            vec!["atlas-40", "atlas-43", "atlas-44", "atlas-42"],
            vec!["work/nudge", "work/ask_other", "work/leave_review"],
        ),
    ] {
        let trigger = found
            .iter()
            .find(|t| t.trigger == name)
            .unwrap_or_else(|| panic!("a trigger {name}"));
        let fired = triggers::fire(trigger, &fixtures.world, &fixtures.events, now, now);
        let fired_for: Vec<&str> = fired.iter().map(|f| f.subject.as_str()).collect();
        assert_eq!(fired_for, subjects, "{name}");

        let last = fired.last().unwrap();
        let drafted = choices::draft(
            &fixtures.world,
            &trigger.trigger,
            &trigger.opens.choices,
            &last.subject,
            &trigger.weights,
            last.at,
            &[],
        )
        .expect("its choices draft");
        let roles: Vec<Role> = drafted.iter().map(|d| d.role).collect();
        assert!(roles.contains(&Role::DoNothing), "{name}: {roles:?}");
        assert!(roles.contains(&Role::AskFirst), "{name}: {roles:?}");
        let ids: Vec<&str> = trigger.opens.choices.iter().map(|c| c.as_str()).collect();
        assert_eq!(ids, offered, "{name}");

        let ask = runs::Ask {
            subject: last.subject.clone(),
            choices: trigger.opens.choices.clone(),
            situation: trigger.text.clone(),
            lead: None,
            weights: trigger.weights.clone(),
            as_of: last.at,
            horizon: None,
            wider: false,
            seed: 7,
            runs: Runs::default(),
            candidates: Vec::new(),
        };
        let plan = Plan::new(&fixtures.world, &ask, None, now).expect("its choices plan");
        assert_eq!(
            plan.lead,
            Lead {
                question: QuestionTemplateId::new("work/reviewed_within-v1"),
                outcome: "yes".into(),
            },
            "{name}"
        );
    }
}

// ---------------------------------------------------------------------------
// The pack's own form.

/// The pack is data only: no code file anywhere in it.
#[test]
fn the_pack_holds_data_only() {
    fn walk(p: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&dir(), &mut files);
    assert!(!files.is_empty());
    for f in files {
        let ext = f
            .extension()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        assert!(
            ["yaml", "md", "json"].contains(&ext.as_str()),
            "{} is not data",
            f.display()
        );
    }
}

#[test]
#[ignore = "writes fixtures/expected-run.json; run it only when the pack's run is meant to change"]
fn write_the_expected_run() {
    fs::write(
        dir().join("fixtures/expected-run.json"),
        log_bytes(&seeded_run()),
    )
    .unwrap();
}

// ---------------------------------------------------------------------------
// Done when 2: a date question settles from a tracker export.

/// The app's own wiring: the kernel's engine makes every forecast.
type W = Scored;

const STATED: &str = "2026-09-01T09:00:00Z";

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

fn project(key: &str, name: &str, planned_days: f64) -> Entity {
    Entity {
        id: EntityId::new(key),
        kind: KindId::new("work/project"),
        keys: BTreeMap::from([
            ("tracker_id".to_owned(), key.to_owned()),
            ("name".to_owned(), name.to_owned()),
        ]),
        stated: BTreeMap::from([("planned_days".to_owned(), Value::Number(planned_days))]),
    }
}

/// A data folder with the people and work packs in `packs/`, their kinds, and two
/// invented projects in the store, each keyed by its tracker id.
fn work_folder(name: &str) -> PathBuf {
    let root = folder(name);
    for pack in ["people", "work"] {
        copy_dir(&packs().join(pack), &root.join("packs").join(pack));
    }
    let db = Db::open(&root).unwrap();
    let loaded = wire::packs(&root).expect("the people and work packs load");
    let at = t(STATED);
    for pack in &loaded {
        for kind in pack.schema.kinds.values() {
            db.put_kind(kind, at).unwrap();
        }
    }
    for e in [
        project("ATL-7", "Atlas migration", 30.0),
        project("BCN-3", "Beacon cutover", 20.0),
    ] {
        db.put_entity(&e, at).unwrap();
    }
    root
}

fn work_server(root: &Path, clock: &Arc<ManualClock>) -> Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<W>(),
    ]))
}

/// An invented tracker's export, as one file: the same columns whatever view it is.
fn export(name: &str, rows: &[&str]) -> PathBuf {
    let dir = scratch("work-exports");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.csv"));
    let mut text = "Key,Summary,Status,Started,Due,Resolved\n".to_owned();
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    fs::write(&path, text).unwrap();
    path
}

/// `POST /add` of one export through one of the pack's column mappings.
fn add(file: &ServerFile, path: &Path, layout: &str, source: &str) -> serde_json::Value {
    let (code, body) = send_json(
        file,
        "POST",
        "/add",
        &serde_json::json!({
            "path": path, "format": layout, "source": source,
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

/// The one forecast of `template` about `subject`.
fn forecast(l: &Ledger, template: &str, subject: &str) -> Forecast {
    let found: Vec<_> = l
        .forecasts()
        .iter()
        .filter(|f| {
            f.question.template.as_str() == template && f.question.subject.as_str() == subject
        })
        .collect();
    assert_eq!(
        found.len(),
        1,
        "{template} of {subject}: {:#?}",
        l.forecasts()
    );
    found[0].clone()
}

fn found(l: &Ledger, f: &Forecast) -> Resolved {
    l.current(&f.id).expect("it settled").found.clone()
}

/// Atlas and Beacon start; the tracker's export of started work opens "does it land by
/// its date?" for each. Beacon's date passes without it: the overdue export settles its
/// question "no" and opens "how many days after its date does it land?". The export of
/// finished work settles Atlas "yes" and Beacon's slip, in days.
#[test]
fn a_date_question_opens_from_a_tracker_export_and_settles_from_the_next() {
    let root = work_folder("work-tracker");
    let clock = clock();
    let running = work_server(&root, &clock);
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();

    let started = add(
        &file,
        &export(
            "started",
            &[
                "ATL-7,Atlas migration,In progress,2026-10-05,2026-11-13,",
                "BCN-3,Beacon cutover,In progress,2026-10-12,2026-11-09,",
            ],
        ),
        "work/tracker_started",
        "tracker-started",
    );
    assert_eq!(started["counts"]["added"], 2, "{started}");
    let l = ledger(&db);
    assert_eq!(l.forecasts().len(), 2, "{:#?}", l.forecasts());
    let atlas = forecast(&l, "work/lands_by-v1", "ATL-7");
    let beacon = forecast(&l, "work/lands_by-v1", "BCN-3");
    assert_eq!(
        atlas.question.opened,
        t("2026-10-05T00:00:00Z"),
        "at its start"
    );
    assert_eq!(atlas.question.due, t("2027-10-05T00:00:00Z"), "a year on");
    // The forecast is the pack's: a date by rule, a fitted chance of missing it.
    let p_yes = match &atlas.distribution {
        Distribution::Outcomes(p) => p["yes"],
        other => panic!("not named outcomes: {other:?}"),
    };
    assert!(
        (0.1..0.9).contains(&p_yes),
        "p(lands by its date) = {p_yes}"
    );
    assert!(l.current(&atlas.id).is_none() && l.current(&beacon.id).is_none());

    let overdue = add(
        &file,
        &export(
            "overdue",
            &["BCN-3,Beacon cutover,In progress,2026-10-12,2026-11-09,"],
        ),
        "work/tracker_overdue",
        "tracker-overdue",
    );
    assert_eq!(overdue["counts"]["added"], 1, "{overdue}");
    let l = ledger(&db);
    assert_eq!(
        found(&l, &beacon),
        Resolved::Value(Value::Text("no".into()))
    );
    let slip = forecast(&l, "work/slip_days-v1", "BCN-3");
    assert_eq!(
        slip.question.opened,
        t("2026-11-09T00:00:00Z"),
        "at its date"
    );
    assert!(l.current(&atlas.id).is_none(), "Atlas is still open");

    let done = add(
        &file,
        &export(
            "done",
            &[
                "ATL-7,Atlas migration,Done,2026-10-05,2026-11-13,2026-11-12 16:00",
                "BCN-3,Beacon cutover,Done,2026-10-12,2026-11-09,2026-11-20 11:00",
            ],
        ),
        "work/tracker_done",
        "tracker-done",
    );
    assert_eq!(done["counts"]["added"], 2, "{done}");
    let l = ledger(&db);
    assert_eq!(
        found(&l, &atlas),
        Resolved::Value(Value::Text("yes".into()))
    );
    // Eleven days and eleven hours after Beacon's date.
    assert_eq!(
        found(&l, &slip),
        Resolved::Value(Value::Number(11.0 + 11.0 / 24.0))
    );
    assert_eq!(
        observed(&db)
            .iter()
            .filter(|e| e.kind.as_str().starts_with("work/"))
            .count(),
        5,
        "two starts, one miss, two landings"
    );
    running.stop();
}
