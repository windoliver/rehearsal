//! The money pack (package 5.2, issue 30): accounts and contracts, the third field.
//!
//! - Done when 1: the pack reaches tier 2 on its own fixtures, with the trigger, intake,
//!   source and reference points checked beside the kernel's (Builds 1, 4, 5 and 6).
//! - Build 2: an account's cash flow is a stock and its monthly flows: the next balance is
//!   the last plus the month's net flow, to the cent, and the stock-and-flow form marks
//!   when the balance goes under your floor. The flows and the rises at renewal are fitted
//!   on the fixtures.
//! - Build 3: the rule table and the reference rate carry their origin, date, population
//!   and licence, and are grounded as assumed and pinned by version.
//! - Done when 2 and 3: a balance question opens from an OFX statement and settles from
//!   the bank's later balances, and every amount stays a decimal string from the file to
//!   the score. A contract's charge after renewal settles the same way from a payment
//!   history.

#[path = "support/money.rs"]
mod money_data;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use advisor::situations::choices::{self, Role};
use advisor::triggers;
use kernel::api::{Cut, LogId, Row, Store};
use kernel::engine::{Run, log_bytes, run_set};
use kernel::ledger::{Forecast, Loss, Resolved, Rule};
use kernel::nouns::{Change, EntityId, Event, KindId, Time, Value};
use kernel::questions::{AnswerShape, Distribution, quantile};
use kernel::schema::checks::{PointCheck, Tier, check_pack};
use kernel::schema::fixtures::{Fixtures, load_fixtures};
use kernel::schema::{BehaviourDef, Grounding, Pack, ValueType, load_pack};
use learn::Learn;
use learn::reference::Reference;
use money_data::{add, dir, money_folder, statement};
use schedule::ManualClock;
use scoring::ledger::Ledger;
use serde::Deserialize;
use server::wire::{self, Scored};
use server::{Running, ServerFile};
use store::Db;
use support::*;

fn money() -> Pack {
    load_pack(&dir(), &[]).expect("the money pack loads")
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

/// An amount in whole cents, read from its string without a float.
fn cents(amount: &str) -> i128 {
    let (sign, digits) = match amount.strip_prefix('-') {
        Some(d) => (-1, d),
        None => (1, amount),
    };
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    assert!(frac.len() <= 2, "{amount} has more than two places");
    sign * (whole.parse::<i128>().unwrap() * 100 + format!("{frac:0<2}").parse::<i128>().unwrap())
}

fn text<'e>(e: &'e Event, field: &str) -> &'e str {
    e.fields
        .get(field)
        .and_then(Value::as_text)
        .unwrap_or_else(|| panic!("{field} of {e:?} is not text"))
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
/// licence, each given; each rate between 0 and 1. A rate is keyed by a question of this
/// pack with named outcomes, whose first outcome it is the chance of; a rule table's
/// shares are keyed `<place>.<rule>`, such as `CA.most`.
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
            let rule = key.split_once('.').is_some_and(|(place, rule)| {
                !place.is_empty() && !rule.is_empty() && !key.contains('/')
            });
            if !named && !rule {
                out.push(format!(
                    "{file}: rate {key} is neither a question of this pack with named outcomes nor a rule"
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

fn seeded_run() -> Vec<Run> {
    let pack = money();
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
fn the_money_pack_reaches_tier_2_on_its_own_fixtures() {
    let report = check_pack(&dir(), &[], &forms::all(), &points());
    assert_eq!(report.reasons, Vec::<String>::new());
    assert_eq!(report.tier, Tier::Runs);
}

/// The pack adds two kinds, the account and the contract. Every amount an event of
/// theirs carries is text, a decimal string, and every amount attribute is text too.
#[test]
fn an_account_and_a_contract_are_its_kinds_and_their_amounts_are_text() {
    let pack = money();
    let kinds: Vec<&str> = pack.schema.kinds.keys().map(|k| k.as_str()).collect();
    assert_eq!(kinds, ["money/account", "money/contract"]);
    let mut amounts = 0;
    for (id, e) in &pack.schema.event_types {
        if let Some(f) = e.fields.get("amount") {
            assert_eq!(
                f.value_type,
                ValueType::Text,
                "{id}: an amount is a decimal string"
            );
            assert_eq!(
                e.fields.get("currency").map(|c| c.value_type),
                Some(ValueType::Text),
                "{id} carries its currency"
            );
            amounts += 1;
        }
    }
    assert_eq!(amounts, 6, "balance, flow, moved, cut, charged and rise");
    for kind in pack.schema.kinds.values() {
        for name in ["balance", "floor", "cut", "payment", "ceiling"] {
            if let Some(a) = kind.attributes.get(name) {
                assert_eq!(a.value_type, ValueType::Text, "{} {name}", kind.kind);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Build 2: the cash flow on the stock-and-flow form.

/// In every run of the seeded run the everyday account cuts back from now. Each balance
/// is the one before plus the month's flow, exactly, a month on; the first starts from
/// February's statement. The floor is reached in a month exactly when that month's flow
/// carries the balance across it, and inside that month; the first time in a run, it
/// goes under.
#[test]
fn a_balance_is_the_last_plus_the_months_flow_and_the_cash_flow_marks_the_floor() {
    let pack = money();
    let cash = behaviour(&pack, "money/cash_flow-v1");
    assert_eq!(
        (cash.form.as_str(), cash.grounding),
        ("stock_flow", Grounding::Rule)
    );
    let next = behaviour(&pack, "money/next_balance-v1");
    assert_eq!(
        (next.form.as_str(), next.grounding),
        ("arithmetic", Grounding::Rule)
    );
    const MONTH: i64 = 2_628_000;
    let floor = cents("6000.00");
    let runs = seeded_run();
    let (mut crossed, mut months) = (0, 0);
    for run in &runs {
        let of = |kind: &str| -> Vec<&Event> {
            run.events
                .iter()
                .filter(|e| e.kind.as_str() == kind)
                .collect()
        };
        let flows = of("money/flow");
        let balances: Vec<&Event> = of("money/balance")
            .into_iter()
            .filter(|e| e.fields.contains_key("amount"))
            .collect();
        assert!(flows.len() >= 3, "run {} plays months", run.run);
        let mut last = cents("6535.15");
        let mut crossed_in_run = 0;
        for (flow, balance) in flows.iter().zip(&balances) {
            assert_eq!(text(flow, "currency"), "USD");
            assert_eq!(text(balance, "currency"), "USD");
            assert_eq!(balance.at.0 - flow.at.0, MONTH, "a month on");
            let now = cents(text(balance, "amount"));
            assert_eq!(now, last + cents(text(flow, "amount")), "run {}", run.run);
            let under: Vec<&Event> = of("money/below_floor")
                .into_iter()
                .filter(|b| b.at >= flow.at && b.at <= balance.at)
                .collect();
            let carries = (last > floor && now <= floor) || (last < floor && now >= floor);
            assert_eq!(
                under.len(),
                usize::from(carries),
                "run {} at {}",
                run.run,
                flow.at
            );
            if crossed_in_run == 0 && carries {
                assert!(last > floor, "run {}: first reached from above", run.run);
            }
            crossed_in_run += under.len();
            crossed += under.len();
            months += 1;
            last = now;
        }
    }
    assert!(months >= 36, "{months} months played");
    assert!(
        (1..months).contains(&crossed),
        "{crossed} crossings in {months} months"
    );
}

/// The cut is added to every month's flow: the same seeds with no cut give flows exactly
/// 250.00 lower.
#[test]
fn cutting_back_adds_the_cut_to_each_months_flow_exactly() {
    let pack = money();
    let fixtures = load_fixtures(&pack).unwrap();
    let run = fixtures.run.as_ref().unwrap();
    let history = fixtures.history(&run.frame);
    let play = |template: &str| -> Vec<Run> {
        let mut choice = run.choice.clone();
        choice.template = template.into();
        choice.change = fixtures.world.schema.choices[&choice.template]
            .change
            .clone();
        run_set(
            &fixtures.world,
            &forms::all(),
            &history,
            &run.frame,
            &choice,
            12,
            1,
        )
        .unwrap()
    };
    let first_flow = |r: &Run| -> i128 {
        cents(text(
            r.events
                .iter()
                .find(|e| e.kind.as_str() == "money/flow")
                .unwrap(),
            "amount",
        ))
    };
    let cut = play("money/cut_back");
    let asked = play("money/ask_first");
    for (c, a) in cut.iter().zip(&asked) {
        assert_eq!(first_flow(c), first_flow(a) + 25_000, "run {}", c.run);
    }
}

/// When a contract renews, it charges its price plus a fitted rise, never above its
/// ceiling, to the cent. The lease charges 2000.00; under a ceiling of 2030.00 a rise of
/// more than 30.00 is cut to the ceiling, and a smaller one is charged in full.
#[test]
fn a_renewal_charges_the_price_plus_the_rise_and_no_more_than_the_ceiling() {
    let pack = money();
    let fixtures = load_fixtures(&pack).unwrap();
    let run = fixtures.run.as_ref().unwrap();
    let history = fixtures.history(&run.frame);
    let mut world = fixtures.world.clone();
    let lease = EntityId::new("lease");
    world
        .entities
        .get_mut(&lease)
        .unwrap()
        .stated
        .insert("ceiling".into(), Value::Text("2030.00".into()));
    let renew = kernel::nouns::ChoiceTemplateId::new("money/let_renew");
    let choice = kernel::nouns::Choice {
        change: world.schema.choices[&renew].change.clone(),
        template: renew,
        subject: lease.clone(),
    };
    let runs = run_set(&world, &forms::all(), &history, &run.frame, &choice, 200, 1).unwrap();
    let (mut capped, mut full) = (0, 0);
    for r in &runs {
        let one = |kind: &str| -> &Event {
            let found: Vec<&Event> = r
                .events
                .iter()
                .filter(|e| e.kind.as_str() == kind)
                .collect();
            assert_eq!(found.len(), 1, "run {}: {kind}", r.run);
            found[0]
        };
        let (rise, charged) = (one("money/rise"), one("money/charged"));
        assert_eq!(charged.entities, [lease.clone()]);
        assert_eq!(text(charged, "currency"), "USD");
        let want = (cents("2000.00") + cents(text(rise, "amount"))).min(cents("2030.00"));
        assert_eq!(cents(text(charged, "amount")), want, "run {}", r.run);
        if want == cents("2030.00") {
            capped += 1
        } else {
            full += 1
        }
    }
    assert!(capped > 0 && full > 0, "{capped} capped, {full} in full");
}

fn knots_of(xs: &mut [f64]) -> [f64; 7] {
    xs.sort_by(f64::total_cmp);
    stats::survival::KNOT_LEVELS.map(|l| quantile(xs, l))
}

fn knots_given(b: &BehaviourDef) -> [f64; 7] {
    forms::fitted::KNOTS.map(|k| match &b.params[k] {
        Value::Text(t) => t.parse::<f64>().unwrap(),
        other => panic!("{k} is {other:?}, not an amount"),
    })
}

/// A month's net flow is drawn from the flows between the fixtures' month-end balances,
/// and a rise at renewal from the fixtures' renewals: each the amount form's knots at the
/// shares of KNOT_LEVELS, fitted, not stated.
#[test]
fn flows_and_rises_are_fitted_on_the_fixtures() {
    let pack = money();
    let fixtures = load_fixtures(&pack).unwrap();
    let mut by_entity: BTreeMap<(&EntityId, &str), Vec<&Event>> = BTreeMap::new();
    for e in &fixtures.events {
        for who in &e.entities {
            by_entity.entry((who, e.kind.as_str())).or_default().push(e);
        }
    }
    let amount = |e: &Event| text(e, "amount").parse::<f64>().unwrap();
    let mut flows: Vec<f64> = Vec::new();
    for ((_, kind), events) in &by_entity {
        if *kind == "money/balance" {
            flows.extend(events.windows(2).map(|w| amount(w[1]) - amount(w[0])));
        }
    }
    let mut rises: Vec<f64> = Vec::new();
    for ((who, kind), renewals) in &by_entity {
        if *kind != "money/renewal" {
            continue;
        }
        let charged = &by_entity[&(*who, "money/charged")];
        for r in renewals {
            let before = charged.iter().filter(|c| c.at < r.at).last().unwrap();
            let after = charged.iter().find(|c| c.at > r.at).unwrap();
            rises.push(amount(after) - amount(before));
        }
    }
    assert_eq!((flows.len(), rises.len()), (11, 11));
    for (id, mut seen) in [("money/net_flow-v1", flows), ("money/rise-v1", rises)] {
        let b = behaviour(&pack, id);
        assert_eq!(
            (b.form.as_str(), b.grounding, b.active),
            ("amount", Grounding::Fitted, true)
        );
        let fitted = knots_of(&mut seen);
        for (given, want) in knots_given(b).iter().zip(fitted) {
            assert!((given - want).abs() < 1e-9, "{id}: {given} against {want}");
        }
    }
}

// ---------------------------------------------------------------------------
// Build 3: rule tables and reference rates.

/// Each table is grounded as assumed and pinned by its content hash: a later version is
/// kept beside it and is not used until re-pinned.
#[test]
fn rule_tables_and_reference_rates_are_grounded_as_assumed_and_pinned_by_version() {
    let pack = money();
    let root = folder("money-reference");
    let db = Db::open(&root).unwrap();
    let learn = Learn::open(&db).unwrap();
    let now = t("2026-03-02T09:00:00Z");
    let tables: Vec<Reference> = yaml_files(&pack, "reference")
        .iter()
        .map(|(_, text)| serde_saphyr::from_str(text).unwrap())
        .collect();
    assert_eq!(tables.len(), 2);
    for table in &tables {
        let hash = learn.ground("money", table, now).unwrap();
        assert_eq!(
            learn.pinned("money", &table.name).unwrap().as_ref(),
            Some(table)
        );
        let key = table.rates.keys().next().unwrap();
        let held = learn
            .in_force("money", &table.name, key, now)
            .unwrap()
            .unwrap();
        assert_eq!(
            (held.rate, held.grounding, held.hash.as_str()),
            (table.rates[key], Grounding::Assumed, hash.as_str())
        );
        // A later version is kept, unpinned.
        let mut later = table.clone();
        later.date.push_str("; revised");
        *later.rates.values_mut().next().unwrap() = 0.5;
        let later_hash = learn.ground("money", &later, now).unwrap();
        assert_ne!(later_hash, hash);
        let still = learn
            .in_force("money", &table.name, key, now)
            .unwrap()
            .unwrap();
        assert_eq!(still.hash, hash, "the first version stays pinned");
    }
    let caps = tables.iter().find(|t| t.name == "money/rent_caps").unwrap();
    assert_eq!(caps.rates["CA.most"], 0.10);
    let savings = tables
        .iter()
        .find(|t| t.name == "money/emergency_savings")
        .unwrap();
    assert_eq!(savings.rates["money/under_floor_by-v1"], 0.45);
}

// ---------------------------------------------------------------------------
// The trigger.

/// Over the fixtures' log, running low fires for the everyday account after each
/// warning that a day did not carry under the floor: not after the warning of 21
/// December, which the floor alert followed the next morning. It drafts a situation with
/// "do nothing" and "ask first" among its choices.
#[test]
fn running_low_fires_while_the_account_is_above_its_floor_and_drafts_a_situation() {
    let pack = money();
    let fixtures = load_fixtures(&pack).unwrap();
    let (found, problems) = triggers::load(std::slice::from_ref(&pack));
    assert_eq!(problems, Vec::<String>::new());
    let low = &found[0];
    assert_eq!(low.trigger, "money/running_low-v1");
    let now = t("2026-03-02T09:00:00Z");
    let fired = triggers::fire(low, &fixtures.world, &fixtures.events, now, now);
    let when: Vec<(&str, String)> = fired
        .iter()
        .map(|f| (f.subject.as_str(), f.raised_by.at.to_string()))
        .collect();
    assert_eq!(
        when,
        [
            ("everyday", "2025-09-24T14:10:00Z".to_owned()),
            ("everyday", "2025-11-18T09:40:00Z".to_owned()),
            ("everyday", "2026-02-26T11:20:00Z".to_owned()),
        ]
    );
    let last = fired.last().unwrap();
    let drafted = choices::draft(
        &fixtures.world,
        &low.trigger,
        &low.opens.choices,
        &last.subject,
        &low.weights,
        last.at,
        &[],
    )
    .expect("its choices draft");
    let roles: Vec<Role> = drafted.iter().map(|d| d.role).collect();
    assert_eq!(roles, [Role::Move, Role::AskFirst, Role::DoNothing]);
}

/// The pack is data: no code file anywhere in it, and its ODD beside the manifest.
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
    assert!(files.contains(&dir().join("ODD.md")));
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
// Done when 2 and 3: a number question settles from a statement, in decimal strings.

fn money_server(root: &Path, clock: &Arc<ManualClock>) -> Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Scored>(),
    ]))
}

fn ledger(db: &Db) -> Ledger {
    Ledger::read(db, Time::LATEST).unwrap()
}

fn observed(db: &Db, kind: &str) -> Vec<Event> {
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
        Row::Event(e) if e.kind.as_str() == kind => Some(e),
        _ => None,
    })
    .collect()
}

fn forecast(l: &Ledger, template: &str, subject: &str, opened: &str) -> Forecast {
    let found: Vec<_> = l
        .forecasts()
        .iter()
        .filter(|f| {
            f.question.template.as_str() == template
                && f.question.subject.as_str() == subject
                && f.question.opened == t(opened)
        })
        .collect();
    assert_eq!(
        found.len(),
        1,
        "{template} of {subject} at {opened}: {:#?}",
        l.forecasts()
    );
    found[0].clone()
}

/// An exact amount, in units of 10^-places: the written digits with the point dropped.
fn units(amount: &str, places: usize) -> i128 {
    let (whole, frac) = amount.split_once('.').unwrap_or((amount, ""));
    assert!(
        frac.len() <= places,
        "{amount} has more than {places} places"
    );
    let sign = if amount.starts_with('-') { -1 } else { 1 };
    let whole: i128 = whole.trim_start_matches('-').parse().unwrap();
    sign * (whole * 10_i128.pow(places as u32)
        + format!("{frac:0<places$}").parse::<i128>().unwrap())
}

/// The mean pinball loss at the 10th, 25th, 50th, 75th and 90th percentiles, worked in
/// whole units of 10^-7: the points carry at most four places, and dividing by 500 adds
/// at most three.
fn pinball(points: &[String; 5], actual: &str) -> i128 {
    let y = units(actual, 4);
    let sum: i128 = points
        .iter()
        .zip([10, 25, 50, 75, 90])
        .map(|(p, level)| {
            let p = units(p, 4);
            if y >= p {
                (y - p) * level
            } else {
                (p - y) * (100 - level)
            }
        })
        .sum();
    assert_eq!(sum * 1_000 % 500, 0, "exact in seven places");
    sum * 1_000 / 500
}

/// The January statement, in OFX, opens "its balance 35 days on" and "under the floor in
/// 90 days" for the account it names, at its ledger balance's date; its lines are linked
/// to the account. The forecast is five exact amounts. The bank's balance history reaches
/// past the due date, but the statement lines are read only to January, so the question
/// waits; the next CSV statement reads them past it, and the question settles on
/// February's balance, 6535.15 as the file writes it. The score is the exact pinball
/// loss, a decimal string.
#[test]
fn a_balance_question_opens_from_an_ofx_statement_and_settles_from_the_banks_later_balances() {
    let root = money_folder("money-statements");
    let clock = clock();
    let running = money_server(&root, &clock);
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();

    // Each file is added a few days after the period it covers.
    clock.set(t("2026-02-02T09:00:00Z"));
    let lines = add(
        &file,
        &statement("statement-2026-01.ofx"),
        "money/ofx_statement",
        "bank-lines",
    );
    assert_eq!(lines["counts"]["added"], 4, "{lines}");
    let moved = observed(&db, "money/moved");
    assert!(
        moved
            .iter()
            .all(|e| e.entities == [EntityId::new("00004217")])
    );
    let rent = moved
        .iter()
        .find(|e| text(e, "payee") == "JUNIPER LETTINGS")
        .unwrap();
    assert_eq!(
        (text(rent, "amount"), rent.at),
        ("-2000.00", t("2026-01-05T17:00:00Z"))
    );
    assert!(ledger(&db).forecasts().is_empty(), "a line opens nothing");

    let balance = add(
        &file,
        &statement("statement-2026-01.ofx"),
        "money/ofx_balance",
        "bank-balances",
    );
    assert_eq!(balance["counts"]["added"], 1, "{balance}");
    let l = ledger(&db);
    let opened = "2026-01-31T00:00:00Z";
    let on = forecast(&l, "money/balance_on-v1", "00004217", opened);
    let under = forecast(&l, "money/under_floor_by-v1", "00004217", opened);
    assert_eq!(on.question.due, t("2026-03-07T00:00:00Z"));
    let Distribution::Decimal { unit, points } = &on.distribution else {
        panic!("not exact amounts: {:?}", on.distribution)
    };
    assert_eq!(unit, "USD");
    let points: [String; 5] = points.clone().map(|p| p.to_string());
    for w in points.windows(2) {
        assert!(units(&w[0], 4) <= units(&w[1], 4), "{points:?}");
    }
    // A month on from 6845.30: within the fitted flows, which run -1250.35 to 623.90.
    assert!(
        units(&points[0], 4) >= units("5594.95", 4) && units(&points[4], 4) <= units("7469.20", 4)
    );
    // It is the account's first balance, and still a month plays from it: the runs spread,
    // and some cross the floor (#203).
    assert!(units(&points[0], 4) < units(&points[4], 4), "{points:?}");
    let Distribution::Outcomes(p) = &under.distribution else {
        panic!("not named outcomes")
    };
    assert!(p["yes"] > 0.0 && p["yes"] < 1.0, "{p:?}");
    assert!(
        l.current(&on.id).is_none(),
        "nothing read past its due date yet: {:?}",
        l.current(&on.id)
    );

    clock.set(t("2026-04-02T09:00:00Z"));
    let later = add(
        &file,
        &statement("balances-2026-03.csv"),
        "money/csv_balances",
        "bank-balances",
    );
    assert_eq!(later["counts"]["added"], 2, "{later}");
    assert!(
        ledger(&db).current(&on.id).is_none(),
        "the statement lines are read only to 29 January"
    );
    let next = add(
        &file,
        &statement("statement-2026-03.csv"),
        "money/csv_statement",
        "bank-lines",
    );
    assert_eq!(next["counts"]["added"], 6, "{next}");
    let l = ledger(&db);
    let found = &l.current(&on.id).expect("it settled").found;
    let Resolved::Value(Value::Decimal(actual)) = found else {
        panic!("not an exact amount: {found:?}")
    };
    assert_eq!(
        (actual.unit.as_str(), actual.amount.to_string().as_str()),
        ("USD", "6535.15")
    );
    let stored: Vec<Value> = observed(&db, "money/balance")
        .iter()
        .map(|e| e.fields["amount"].clone())
        .collect();
    assert_eq!(
        stored,
        ["6845.30", "6535.15", "6290.40"].map(|s| Value::Text(s.into()))
    );

    let rows = l.settlements(&on.id);
    assert_eq!(rows.len(), 1);
    let score = l.score_of(&rows[0].id).expect("it is scored");
    assert_eq!(score.rule, Rule::Pinball);
    let Loss::Decimal(loss) = &score.value else {
        panic!("not an exact loss: {:?}", score.value)
    };
    assert_eq!(loss.unit, "USD");
    let want = pinball(&points, "6535.15");
    assert_eq!(units(&loss.amount.to_string(), 7), want, "{loss}");

    // #203. The Ledger names the account as the other screens do, not by its number.
    let view = server::views::ledger::view(&db, t("2026-04-02T09:00:00Z"), &[]).unwrap();
    let server::views::Panel::Ready { data, .. } = view.panels.forecasts;
    let named = "Everyday account: ";
    assert!(
        !data.rows.is_empty() && data.rows.iter().all(|r| r.text.starts_with(named)),
        "{:#?}",
        data.rows
    );
    assert!(
        l.current(&under.id).is_none(),
        "its floor question runs to 1 May"
    );
}

/// A renewal notice opens "what does it charge after it renews?" for the power contract,
/// from its price in the payment history; the history's next download settles it on
/// the first charge of the new term.
#[test]
fn a_contracts_charge_after_renewal_settles_from_its_payment_history() {
    let root = money_folder("money-contract");
    let clock = clock();
    let running = money_server(&root, &clock);
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();

    clock.set(t("2026-03-06T09:00:00Z"));
    add(
        &file,
        &statement("payments-2026-03.csv"),
        "money/csv_payments",
        "provider",
    );
    assert!(ledger(&db).forecasts().is_empty());
    clock.set(t("2026-04-02T09:00:00Z"));
    add(
        &file,
        &statement("renewals.csv"),
        "money/csv_renewals",
        "provider",
    );
    let l = ledger(&db);
    let charge = forecast(
        &l,
        "money/charge_after-v1",
        "INV-POWER-7",
        "2026-04-01T00:00:00Z",
    );
    let Distribution::Decimal { unit, points } = &charge.distribution else {
        panic!("not exact amounts: {:?}", charge.distribution)
    };
    assert_eq!(unit, "USD");
    // 90.20 plus a rise from -2.30 to 60.00.
    assert!(points.iter().all(|p| {
        let c = units(&p.to_string(), 4);
        (units("87.90", 4)..=units("150.20", 4)).contains(&c)
    }));
    assert!(ledger(&db).current(&charge.id).is_none());
    clock.set(t("2026-06-06T09:00:00Z"));
    add(
        &file,
        &statement("payments-2026-06.csv"),
        "money/csv_payments",
        "provider",
    );
    let l = ledger(&db);
    assert_eq!(
        l.settlements(&charge.id).len(),
        1,
        "settled once, on the charge"
    );
    let found = &l.current(&charge.id).expect("it settled").found;
    let Resolved::Value(Value::Decimal(actual)) = found else {
        panic!("not an exact amount: {found:?}")
    };
    assert_eq!(actual.amount.to_string(), "94.35");
}

// ---------------------------------------------------------------------------
// Done when 5 and Build 7: the money view on Compare.

fn read(file: &ServerFile, path: &str) -> (u16, serde_json::Value) {
    let (code, body) = get(file, path);
    (
        code,
        serde_json::from_str(&body).unwrap_or_else(|_| panic!("{path}: {body}")),
    )
}

fn amounts(v: &serde_json::Value) -> Vec<i128> {
    v.as_array()
        .unwrap_or_else(|| panic!("{v} is not a list"))
        .iter()
        .map(|a| {
            units(
                a.as_str().unwrap_or_else(|| panic!("{a} is not a string")),
                4,
            )
        })
        .collect()
}

/// The bank's low-balance warning, with no floor alert in the day after it, raises a
/// situation for the account. The money view plays each of its drafted choices from the
/// latest balance, 500 paths of twelve months each from the same seed: every month's
/// figures are exact decimal strings. Cutting back and asking first put as many events on
/// the clock, so their first months draw alike, and cutting back lifts every quantile of
/// month 1 by exactly 250.00; a crossing of the floor puts one more event on the clock, so
/// later months draw apart, and month 12's median is about 3000.00 higher. Doing nothing
/// lands near asking first, which nothing here models. The chance of going under the
/// floor falls when you cut back. The same situation reads the same twice; one that does
/// not exist reads as outcomes, and Compare's own read says it is missing. A later
/// statement settles the balance question the January statement opened.
#[test]
fn a_money_situation_opens_compare_in_the_money_view_and_its_number_question_settles() {
    let root = money_folder("money-view");
    let clock = clock();
    let running = start(options(&root, &clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Scored>(),
        server::money::routes(),
    ]));
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();

    // The bank's lines and alerts come in under one source, so the alerts are read as far
    // as the lines are: to 29 January, past the day after the warning of 20 January.
    clock.set(t("2026-02-02T09:00:00Z"));
    add(
        &file,
        &statement("statement-2026-01.ofx"),
        "money/ofx_statement",
        "bank",
    );
    add(
        &file,
        &statement("statement-2026-01.ofx"),
        "money/ofx_balance",
        "bank-balances",
    );
    add(
        &file,
        &statement("alerts-2026-01.csv"),
        "money/alerts_low",
        "bank",
    );
    let now = t("2026-02-04T11:00:00Z");
    clock.set(now);
    let job = server::situations::jobs().jobs.remove(0);
    (job.run)(&schedule::JobContext::new(&db, now)).unwrap();
    let world = wire::world(&db).unwrap();
    let all = advisor::situations::Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .situations()
        .unwrap();
    assert_eq!(all.len(), 1, "{all:#?}");
    let situation = &all[0];
    assert_eq!(
        (situation.trigger.as_str(), situation.subject.as_str()),
        ("money/running_low-v1", "00004217")
    );

    let (code, view) = read(&file, &format!("/view/compare/{}/money", situation.id));
    assert_eq!(code, 200, "{view}");
    assert_eq!(view["decision"], "paths", "{view}");
    assert_eq!(
        (
            view["unit"].as_str(),
            view["months"].as_i64(),
            view["paths"].as_i64()
        ),
        (Some("USD"), Some(12), Some(500))
    );
    assert_eq!(view["floor"], "6000.00");
    assert_eq!(view["balance"]["amount"], "6845.30");
    let choices = view["choices"].as_array().unwrap();
    let ids: Vec<&str> = choices
        .iter()
        .map(|c| c["choice"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["money/cut_back", "money/ask_first", "money/wait"]);
    let of = |id: &str| choices.iter().find(|c| c["choice"] == id).unwrap();
    let (cut, ask, wait) = (
        of("money/cut_back"),
        of("money/ask_first"),
        of("money/wait"),
    );
    for c in [cut, ask, wait] {
        for band in ["low", "median", "high"] {
            let a = amounts(&c[band]);
            assert_eq!(a.len(), 13, "{band} of {}", c["choice"]);
            assert_eq!(a[0], units("6845.30", 4), "month 0 is the balance now");
        }
        let (lo, mid, hi) = (
            amounts(&c["low"]),
            amounts(&c["median"]),
            amounts(&c["high"]),
        );
        assert!((0..13).all(|k| lo[k] <= mid[k] && mid[k] <= hi[k]), "{c}");
        assert!(hi[12] - lo[12] > hi[1] - lo[1], "the spread widens");
    }
    for band in ["low", "median", "high"] {
        let (c, a, w) = (
            amounts(&cut[band]),
            amounts(&ask[band]),
            amounts(&wait[band]),
        );
        assert_eq!((c[0] - a[0], c[1] - a[1]), (0, 2_500_000), "{band}");
        let twelve = c[12] - a[12] - units("3000.00", 4);
        assert!(
            twelve.abs() < units("600.00", 4),
            "{band} at month 12: {twelve}"
        );
        assert_eq!(a, w, "a question alone cannot change the {band} cash path");
    }
    let share = |c: &serde_json::Value| c["under_floor"].as_f64().unwrap();
    assert!(share(wait) > 0.05 && share(wait) < 0.95, "{}", share(wait));
    assert!(
        share(cut) < share(ask),
        "{} against {}",
        share(cut),
        share(ask)
    );
    assert_eq!(share(ask), share(wait));
    let (_, again) = read(&file, &format!("/view/compare/{}/money", situation.id));
    assert_eq!(again, view, "seeded: the same situation reads the same");
    let (code, missing) = read(&file, "/view/compare/sit-none/money");
    assert_eq!(
        (code, missing),
        (200, serde_json::json!({ "decision": "outcomes" }))
    );

    // The number question the statement opened settles from the bank's next statement.
    let l = ledger(&db);
    let on = forecast(
        &l,
        "money/balance_on-v1",
        "00004217",
        "2026-01-31T00:00:00Z",
    );
    clock.set(t("2026-04-02T09:00:00Z"));
    add(
        &file,
        &statement("balances-2026-03.csv"),
        "money/csv_balances",
        "bank-balances",
    );
    add(
        &file,
        &statement("statement-2026-03.csv"),
        "money/csv_statement",
        "bank",
    );
    let l = ledger(&db);
    let settlement = l.current(&on.id).expect("it settled");
    let found = &settlement.found;
    let Resolved::Value(Value::Decimal(actual)) = found else {
        panic!("not an exact amount: {found:?}")
    };
    assert_eq!(actual.amount.to_string(), "6535.15");

    let as_of = t("2026-04-02T09:00:00Z");
    let ledger_view = server::views::ledger::view(&db, as_of, &[]).unwrap();
    let server::views::Panel::Ready { data, .. } = ledger_view.panels.forecasts;
    let balance = data.rows.iter().find(|r| r.result == "value").unwrap();
    assert_eq!(
        (balance.text.as_str(), cut["about"].as_str()),
        (
            "Everyday account: What will the balance be in 35 days?",
            Some("spend $250 less per month, starting this month")
        )
    );
    // Compare with the actual pinball loss. The first monthly draw now
    // uses the pack currency even before a prior balance is available.
    let Loss::Decimal(loss) = &l.score_of(&settlement.id).expect("scored balance").value else {
        panic!("expected an exact balance loss")
    };
    let exact = loss.amount.to_string();
    assert_eq!(balance.money.as_ref().unwrap().score.as_ref(), Some(&exact));
    let csv = server::views::ledger::csv(&db, as_of).unwrap();
    assert!(
        csv.contains(&format!("6535.15 USD,{exact},")),
        "CSV retains exact loss {exact}"
    );

    // Bank downloads do not always include a user-friendly account name.
    let mut unnamed = world.entities[&situation.subject].clone();
    unnamed.keys.remove("name");
    db.put_entity(&unnamed, as_of).unwrap();
    let unnamed_view = server::views::ledger::view(&db, as_of, &[]).unwrap();
    let server::views::Panel::Ready { data, .. } = unnamed_view.panels.forecasts;
    assert!(data.rows.iter().all(|r| !r.text.contains("00004217")));
    assert!(
        data.rows
            .iter()
            .any(|r| r.text.starts_with("Account ending in 4217"))
    );
}
