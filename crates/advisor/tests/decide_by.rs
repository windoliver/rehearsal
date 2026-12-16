//! Issue 260: a decision you describe is due by the day your words name, or else after
//! the short default its pack states for decisions. The questions its choices open keep
//! their own horizons. Real components throughout: the work pack's invented projects and
//! the people pack it uses, a data folder, and the advisor. No model is called.

mod support;

use std::path::{Path, PathBuf};

use advisor::runs::Runs;
use advisor::situations::{Advisor, Situation};
use advisor::triggers::{self, Template};
use jiff::tz::TimeZone;
use kernel::engine::World;
use kernel::nouns::{EntityId, QuestionTemplateId, Span, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use store::Db;
use support::{observe, scratch, t};

const DAY: Span = Span(86_400);
/// The words of the issue, about a project, naming no day.
const NO_DAY: &str = "Should I keep its scope and let its date pass?";
const DATE_AT_RISK: &str = "work/date_at_risk-v1";
const WAIT: &str = "work/wait";
const LANDS_BY: &str = "work/lands_by-v1";

fn packs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

/// The work pack's invented world with the people pack it uses, a data folder holding
/// its observed log, and the trigger templates of both packs.
fn work(name: &str) -> (World, Db, Vec<Template>) {
    let people = load_pack(&packs().join("people"), &[]).expect("the people pack loads");
    let work = load_pack(&packs().join("work"), &[&people]).expect("the work pack loads");
    let fixtures = load_fixtures(&work).expect("its fixtures load");
    let db = Db::create(&scratch(name)).expect("a new data folder");
    observe(&db, &fixtures.events);
    let (templates, problems) = triggers::load(&[people, work]);
    assert!(problems.is_empty(), "{problems:?}");
    (fixtures.world, db, templates)
}

fn advisor<'a>(db: &'a Db, world: &'a World, templates: Vec<Template>) -> Advisor<'a> {
    Advisor::new(db, world, templates)
        .unwrap()
        .with_runs(Runs { first: 8, max: 8 })
        .with_zone(TimeZone::UTC)
}

/// Tuesday 15 December 2026, mid-morning in UTC.
fn now() -> Time {
    t("2026-12-15T10:00:00Z")
}

fn atlas() -> EntityId {
    EntityId::new("atlas")
}

/// `words` described about Atlas, in a data folder of its own.
fn about_atlas(name: &str, words: &str, zone: TimeZone) -> Situation {
    let (world, db, templates) = work(name);
    advisor(&db, &world, templates)
        .with_zone(zone)
        .describe(words, Some(&atlas()), now())
        .unwrap()
}

// ---------------------------------------------------------------------------
// Acceptance 3, and 1: a decision described about a project, with no day in its words,
// is due within the default its pack states, not in a year.

#[test]
fn a_decision_described_about_a_project_with_no_day_is_due_within_the_packs_default() {
    let (world, db, templates) = work("no-day");
    let stated = templates
        .iter()
        .find(|t| t.trigger == DATE_AT_RISK)
        .expect("the work pack's decision about a project")
        .decide_within;
    let s = advisor(&db, &world, templates)
        .describe(NO_DAY, Some(&atlas()), now())
        .unwrap();
    assert!(
        s.deadline <= now().plus(Span(7 * DAY.0)),
        "due {}, raised {}",
        s.deadline,
        now()
    );
    let stated = stated.expect("the work pack states when its decisions are due");
    assert_eq!(s.deadline, now().plus(stated));
}

// ---------------------------------------------------------------------------
// Acceptance 1: a day the words name is the deadline: the end of that day where you are.

#[test]
fn a_day_your_words_name_is_when_the_decision_is_due() {
    let cases = [
        // Later than the pack's default: your words win.
        (
            "Should I keep its scope and let its date pass? Maya needs to know by Friday.",
            "2026-12-18T23:59:59Z",
        ),
        // Sooner than the default.
        (
            "Should I keep its scope or let its date pass? I'll tell Maya by tomorrow.",
            "2026-12-16T23:59:59Z",
        ),
        // A date, in the next year.
        (
            "Should I hold its scope until 4 January?",
            "2027-01-04T23:59:59Z",
        ),
    ];
    for (n, (words, due)) in cases.iter().enumerate() {
        let s = about_atlas(&format!("named-{n}"), words, TimeZone::UTC);
        assert_eq!(s.deadline, t(due), "{words}");
    }
}

#[test]
fn the_day_is_read_where_you_are() {
    // 02:00 on Tuesday in Los Angeles: Friday ends there eight hours after it ends in UTC.
    let zone = TimeZone::get("America/Los_Angeles").unwrap();
    let s = about_atlas(
        "named-zone",
        "Should I let its date pass? Maya needs to know by Friday.",
        zone,
    );
    assert_eq!(s.deadline, t("2026-12-19T07:59:59Z"));
}

#[test]
fn a_day_already_past_is_not_a_deadline() {
    // Monday 14 December has passed, and is not next year's: the pack's default holds.
    let s = about_atlas(
        "named-past",
        "Should I let its date pass? Maya wanted to know by 14 December.",
        TimeZone::UTC,
    );
    assert!(s.deadline <= now().plus(Span(7 * DAY.0)), "{}", s.deadline);
}

// ---------------------------------------------------------------------------
// Acceptance 1: the same holds for an ask put to two to four candidates.

#[test]
fn an_ask_put_to_candidates_is_due_by_the_day_its_words_name() {
    let (world, db, templates) = work("named-candidates");
    let s = advisor(&db, &world, templates)
        .describe_candidates(
            "Who should review the Atlas cutover plan by Friday?",
            &[EntityId::new("maya"), EntityId::new("daniel")],
            now(),
        )
        .unwrap();
    assert_eq!(s.deadline, t("2026-12-18T23:59:59Z"));
}

// ---------------------------------------------------------------------------
// Acceptance 2: the project question keeps its own horizon. Waiting still asks whether
// Atlas lands within the year, though the decision is due in days.

#[test]
fn the_project_question_keeps_its_own_horizon() {
    let (world, db, templates) = work("horizon");
    let lands_by = QuestionTemplateId::new(LANDS_BY);
    let year = Span(365 * DAY.0);
    assert_eq!(world.schema.questions[&lands_by].horizon, year);
    let s = advisor(&db, &world, templates)
        .describe(NO_DAY, Some(&atlas()), now())
        .unwrap();
    let wait = s
        .choices
        .iter()
        .find(|c| c.choice.as_str() == WAIT)
        .expect("waiting is a choice");
    assert!(
        wait.opens.iter().any(|o| o.template == lands_by),
        "{:?}",
        wait.opens
    );
    assert!(s.deadline < now().plus(year), "{}", s.deadline);
}
