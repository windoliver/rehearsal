//! Done when 3: every form gives the same output for the same seed, and fails validation
//! if it reads something it did not declare. With them, what each form computes, and the
//! declarations it checks: what it emits, what a choice may set, its grounding.

use std::collections::BTreeMap;

use forms::assumed::measure;
use forms::fitted::{regression_params, timing_params};
use kernel::api::Behaviour;
use kernel::engine::{Attr, Rng, View};
use kernel::nouns::{EntityId, Event, EventType, Input, Time, Value};
use kernel::schema::{AssumedRange, BehaviourDef, Grounding, Target};
use stats::logistic::{Logistic, sigmoid};
use stats::survival::{Timing, Wait};

fn t(s: &str) -> Time {
    Time::parse(s).unwrap()
}

/// A Monday.
const AT: &str = "2026-03-02T09:00:00Z";

fn def(
    form: &str,
    grounding: Grounding,
    governs: Target,
    reads: &[&str],
    emits: &[&str],
    params: &[(&str, Value)],
) -> BehaviourDef {
    BehaviourDef {
        behaviour: format!("_t/{form}-v1").as_str().into(),
        kind: "_t/thing".into(),
        about: String::new(),
        governs,
        form: form.into(),
        form_version: "1".into(),
        grounding,
        on: vec!["_t/ask".into()],
        resumes: false,
        reads: reads.iter().map(|r| (*r).to_owned()).collect(),
        emits: emits.iter().map(|e| EventType::new(*e)).collect(),
        settable: Vec::new(),
        params: params
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        assumed: None,
        backtest: (grounding == Grounding::Fitted).then(|| "fixtures".into()),
        active: true,
    }
}

fn n(v: f64) -> Value {
    Value::Number(v)
}

fn s(v: &str) -> Value {
    Value::Text(v.into())
}

fn event(e: &str) -> Target {
    Target::Event(EventType::new(e))
}

fn view(attributes: &[(&str, f64)]) -> View {
    View {
        entity: EntityId::new("thing-1"),
        kind: "_t/thing".into(),
        as_of: t(AT),
        events: Vec::new(),
        attributes: attributes
            .iter()
            .map(|(k, v)| {
                let attr = Attr {
                    value: Some(Value::Number(*v)),
                    grounding: Grounding::Assumed,
                };
                ((*k).to_owned(), attr)
            })
            .collect(),
        related: BTreeMap::new(),
        beliefs: Vec::new(),
    }
}

fn trigger(fields: &[(&str, f64)]) -> Event {
    let fields = fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), n(*v)))
        .collect();
    Event::draft("_t/ask", t(AT), vec![EntityId::new("thing-1")], fields)
}

/// One case per form: a definition that reads `reads_one` and a view where it is known.
struct Case {
    def: BehaviourDef,
    view: View,
    trigger: Event,
    reads_one: &'static str,
}

fn cases() -> Vec<Case> {
    let mut stated = def(
        "stated_range",
        Grounding::Assumed,
        event("_t/done"),
        &["typical_days"],
        &["_t/done"],
        &[
            ("chance", n(0.9)),
            ("delay", s("typical_days")),
            ("unit", s("days")),
        ],
    );
    stated.assumed = Some(AssumedRange {
        param: "delay".into(),
        low: 1.0,
        best: 3.0,
        high: 8.0,
        sure: 0.8,
    });
    let attrs = view(&[
        ("level", 30.0),
        ("capacity", 60.0),
        ("notice_days", 10.0),
        ("use_per_day", 4.0),
        ("rate", 0.4),
        ("reply", 0.6),
        ("load", 2.0),
        ("typical_days", 3.0),
    ]);
    let case = |def, reads_one| Case {
        def,
        view: attrs.clone(),
        trigger: trigger(&[("litres", 50.0), ("units", 100.0)]),
        reads_one,
    };
    vec![
        case(
            def(
                "arithmetic",
                Grounding::Rule,
                Target::Variable("level".into()),
                &["level", "capacity"],
                &["_t/level"],
                &[
                    ("op", s("add")),
                    ("amount", s("trigger.litres")),
                    ("cap", s("capacity")),
                    ("emit", s("_t/level")),
                    ("field", s("litres")),
                ],
            ),
            "capacity",
        ),
        case(
            def(
                "schedule",
                Grounding::Rule,
                event("_t/due"),
                &["notice_days"],
                &["_t/due"],
                &[("after", s("notice_days")), ("unit", s("days"))],
            ),
            "notice_days",
        ),
        case(
            def(
                "stock_flow",
                Grounding::Rule,
                event("_t/empty"),
                &["use_per_day"],
                &["_t/empty"],
                &[
                    ("stock", s("trigger.units")),
                    ("outflow", s("use_per_day")),
                    ("unit", s("days")),
                ],
            ),
            "use_per_day",
        ),
        case(
            def(
                "base_rate",
                Grounding::Fitted,
                event("_t/ack"),
                &["rate"],
                &["_t/ack"],
                &[("rate", s("rate"))],
            ),
            "rate",
        ),
        case(
            def(
                "timing",
                Grounding::Fitted,
                event("_t/reply"),
                &["reply"],
                &["_t/reply"],
                &[
                    ("reply", s("reply")),
                    ("q0", n(0.5)),
                    ("q10", n(1.0)),
                    ("q25", n(2.0)),
                    ("q50", n(4.0)),
                    ("q75", n(9.0)),
                    ("q90", n(20.0)),
                    ("q100", n(46.0)),
                    ("unit", s("hours")),
                ],
            ),
            "reply",
        ),
        case(
            def(
                "regression",
                Grounding::Fitted,
                event("_t/yes"),
                &["load"],
                &["_t/yes"],
                &[("intercept", n(0.3)), ("coef.load", n(-0.5))],
            ),
            "load",
        ),
        case(stated, "typical_days"),
        case(
            def(
                "amount",
                Grounding::Fitted,
                event("_t/billed"),
                &["load"],
                &["_t/billed"],
                &[
                    ("q0", n(-40.0)),
                    ("q10", n(-20.0)),
                    ("q25", n(-5.0)),
                    ("q50", n(10.0)),
                    ("q75", n(30.0)),
                    ("q90", n(55.0)),
                    ("q100", n(90.0)),
                    ("currency", s("USD")),
                    ("shift", s("load")),
                ],
            ),
            "load",
        ),
    ]
}

fn build(def: &BehaviourDef) -> Result<Box<dyn Behaviour>, String> {
    forms::all().build(def, &def.params)
}

fn refused(def: &BehaviourDef) -> String {
    match build(def) {
        Ok(_) => panic!("{} built", def.form),
        Err(e) => e,
    }
}

fn react(b: &dyn Behaviour, case: &Case, seed: u64) -> Vec<Event> {
    b.react(&case.view, &case.trigger, &mut Rng::new(seed, 0))
}

#[test]
fn there_is_one_case_for_every_shipped_form() {
    let mut forms: Vec<String> = cases().into_iter().map(|c| c.def.form).collect();
    forms.sort();
    let mut shipped: Vec<&str> = forms::shipped().iter().map(|(s, _)| s.form).collect();
    shipped.sort();
    assert_eq!(forms, shipped);
}

#[test]
fn every_form_gives_the_same_output_for_the_same_seed() {
    for case in cases() {
        let a = build(&case.def).unwrap();
        let b = build(&case.def).unwrap();
        let outputs: Vec<Vec<Event>> = (0..300)
            .map(|seed| react(a.as_ref(), &case, seed))
            .collect();
        for (seed, out) in outputs.iter().enumerate() {
            assert_eq!(
                *out,
                react(b.as_ref(), &case, seed as u64),
                "{} at seed {seed}",
                case.def.form
            );
            assert_eq!(
                *out,
                react(a.as_ref(), &case, seed as u64),
                "{} again at seed {seed}",
                case.def.form
            );
        }
        assert!(
            outputs.iter().any(|o| !o.is_empty()),
            "{} never acted",
            case.def.form
        );
        // Rules are exact; the others draw from the seed, so seeds differ.
        let mut seen: Vec<&Vec<Event>> = Vec::new();
        for o in &outputs {
            if !seen.contains(&o) {
                seen.push(o);
            }
        }
        let distinct = seen.len();
        if case.def.grounding == Grounding::Rule {
            assert_eq!(
                distinct, 1,
                "{} is a rule and should not vary",
                case.def.form
            );
        } else {
            assert!(distinct >= 2, "{} does not use the seed", case.def.form);
        }
    }
}

#[test]
fn every_form_fails_validation_if_it_reads_what_it_did_not_declare() {
    for case in cases() {
        assert!(
            build(&case.def).is_ok(),
            "{} builds as declared",
            case.def.form
        );
        let mut undeclared = case.def.clone();
        undeclared.reads.retain(|r| r != case.reads_one);
        let err = refused(&undeclared);
        assert!(
            err.contains(&format!("reads `{}`", case.reads_one)),
            "{}: {err}",
            case.def.form
        );
    }
}

#[test]
fn a_form_reads_only_its_own_kind() {
    let mut d = cases().remove(3).def; // base rate
    d.params.insert("rate".into(), s("other/kind.rate"));
    d.reads.push("other/kind.rate".into());
    assert!(refused(&d).contains("own kind"));
}

#[test]
fn every_form_refuses_an_event_it_does_not_declare_it_emits() {
    for case in cases() {
        let mut d = case.def.clone();
        d.emits.clear();
        let err = refused(&d);
        assert!(err.contains("not in its `emits`"), "{}: {err}", d.form);
    }
}

#[test]
fn every_form_refuses_an_input_a_choice_may_not_set() {
    for case in cases() {
        let spec = forms::shipped()
            .into_iter()
            .find(|(s, _)| s.form == case.def.form)
            .unwrap()
            .0;
        let allowed: Vec<&str> = spec.settable().collect();
        let not_allowed = case
            .def
            .params
            .keys()
            .find(|k| !allowed.contains(&k.as_str()))
            .unwrap();
        let mut d = case.def.clone();
        d.settable = vec![Input::new(not_allowed.as_str())];
        let err = refused(&d);
        assert!(err.contains("a choice may not set"), "{}: {err}", d.form);
        if let Some(ok) = allowed.iter().find(|a| case.def.params.contains_key(**a)) {
            d.settable = vec![Input::new(*ok)];
            assert!(build(&d).is_ok(), "{} lets a choice set {ok}", d.form);
        }
    }
    // Fitted numbers come from the record: a choice sets none of them.
    for (spec, _) in forms::shipped()
        .iter()
        .filter(|(s, _)| s.grounding == Grounding::Fitted)
    {
        assert_eq!(spec.settable().count(), 0, "{}", spec.form);
    }
}

#[test]
fn every_form_refuses_another_grounding_version_or_parameter() {
    for case in cases() {
        let mut d = case.def.clone();
        d.grounding = if d.grounding == Grounding::Rule {
            Grounding::Fitted
        } else {
            Grounding::Rule
        };
        assert!(refused(&d).contains("grounded as"), "{}", d.form);

        let mut d = case.def.clone();
        d.form_version = "2".into();
        assert!(
            refused(&d).contains("version 2 is not available"),
            "{}",
            d.form
        );

        let mut d = case.def.clone();
        d.params.insert("colour".into(), s("blue"));
        assert!(
            refused(&d).contains("`colour` is not a parameter"),
            "{}",
            d.form
        );
    }
}

#[test]
fn a_declaration_says_what_a_form_reads_emits_and_lets_a_choice_set() {
    let mut d = cases().remove(0).def;
    d.settable = vec![Input::new("amount")];
    let decl = forms::declaration(&d, &d.params).unwrap();
    assert_eq!(
        decl.reads.iter().map(String::as_str).collect::<Vec<_>>(),
        ["capacity", "level"]
    );
    assert_eq!(
        decl.emits.iter().map(EventType::as_str).collect::<Vec<_>>(),
        ["_t/level"]
    );
    assert_eq!(
        decl.settable.iter().map(Input::as_str).collect::<Vec<_>>(),
        ["amount"]
    );
}

// ---------------------------------------------------------------------------
// What each form computes

fn only(events: Vec<Event>) -> Event {
    assert_eq!(events.len(), 1, "{events:?}");
    events.into_iter().next().unwrap()
}

#[test]
fn arithmetic_adds_up_to_the_cap_and_is_silent_on_an_unknown_input() {
    let case = cases().remove(0);
    let b = build(&case.def).unwrap();
    let out = only(react(b.as_ref(), &case, 0));
    assert_eq!(
        (out.kind.as_str(), out.at, out.number("litres")),
        ("_t/level", t(AT), Some(60.0))
    );

    let mut d = case.def.clone();
    d.params.insert("op".into(), s("subtract"));
    d.params.insert("floor".into(), n(0.0));
    assert_eq!(
        only(react(build(&d).unwrap().as_ref(), &case, 0)).number("litres"),
        Some(0.0)
    );

    let unknown = Case {
        view: view(&[("capacity", 60.0)]),
        ..case
    };
    assert!(
        react(b.as_ref(), &unknown, 0).is_empty(),
        "the level is unknown"
    );
}

#[test]
fn schedule_counts_plain_days_or_working_days() {
    let case = cases().remove(1);
    let out = only(react(build(&case.def).unwrap().as_ref(), &case, 0));
    assert_eq!(out.at, t("2026-03-12T09:00:00Z"));

    let mut d = case.def.clone();
    d.params.insert("working".into(), Value::Bool(true));
    let friday = Case {
        trigger: Event {
            at: t("2026-03-06T09:00:00Z"),
            ..case.trigger.clone()
        },
        ..case
    };
    // Ten working days after a Friday is the Friday two weeks on.
    assert_eq!(
        only(react(build(&d).unwrap().as_ref(), &friday, 0)).at,
        t("2026-03-20T09:00:00Z")
    );
    assert_eq!(
        forms::rule::working_days_after(t("2026-03-06T09:00:00Z"), 1),
        t("2026-03-09T09:00:00Z")
    );

    d.params.insert("unit".into(), s("hours"));
    assert!(refused(&d).contains("working time is counted in days"));
}

#[test]
fn stock_and_flow_finds_when_the_stock_reaches_its_threshold() {
    let case = cases().remove(2);
    let b = build(&case.def).unwrap();
    // 100 units at 4 a day run out in 25 days.
    assert_eq!(
        only(react(b.as_ref(), &case, 0)).at,
        t("2026-03-27T09:00:00Z")
    );

    let mut d = case.def.clone();
    d.params.insert("inflow".into(), n(5.0));
    assert!(
        react(build(&d).unwrap().as_ref(), &case, 0).is_empty(),
        "a growing stock never runs out"
    );

    let at_zero = Case {
        trigger: trigger(&[("units", 0.0)]),
        ..case
    };
    assert_eq!(
        only(react(b.as_ref(), &at_zero, 0)).at,
        t(AT),
        "an empty stock is empty now"
    );
}

fn share_acting(b: &dyn Behaviour, case: &Case, seeds: u64) -> f64 {
    (0..seeds)
        .filter(|s| !react(b, case, *s).is_empty())
        .count() as f64
        / seeds as f64
}

#[test]
fn base_rate_acts_at_its_rate() {
    let case = cases().remove(3);
    let share = share_acting(build(&case.def).unwrap().as_ref(), &case, 4_000);
    assert!((share - 0.4).abs() < 0.025, "{share}");
}

#[test]
fn timing_replies_at_its_rate_with_delays_from_its_fit() {
    // A fit from waits: half reply, at 1 to 10 hours; the rest are silent to 48 hours.
    let waits: Vec<Wait> = (0..200)
        .map(|i| match i % 2 {
            0 => Wait {
                duration: 1.0 + (i / 2) as f64 * 9.0 / 99.0,
                observed: true,
            },
            _ => Wait {
                duration: 48.0,
                observed: false,
            },
        })
        .collect();
    let fit = Timing::fit(&waits, 24.0).unwrap();
    let mut d = cases().remove(4).def;
    d.params = timing_params(&fit, "hours");
    d.reads.clear();
    let case = Case {
        def: d,
        view: view(&[]),
        trigger: trigger(&[]),
        reads_one: "",
    };
    let b = build(&case.def).unwrap();
    let mut delays: Vec<f64> = (0..4_000)
        .filter_map(|s| {
            react(b.as_ref(), &case, s)
                .first()
                .map(|e| e.at.since(t(AT)).0 as f64 / 3_600.0)
        })
        .collect();
    let share = delays.len() as f64 / 4_000.0;
    assert!(
        (share - fit.reply).abs() < 0.025,
        "{share} against {}",
        fit.reply
    );
    delays.sort_by(f64::total_cmp);
    for (level, knot) in [
        (0.25, fit.knots[2]),
        (0.5, fit.knots[3]),
        (0.75, fit.knots[4]),
    ] {
        let got = kernel::questions::quantile(&delays, level);
        assert!(
            (got - knot).abs() < 0.3,
            "delay at {level}: {got} against {knot}"
        );
    }
    assert!(delays.first().unwrap() >= &fit.knots[0] && delays.last().unwrap() <= &fit.knots[6]);
}

#[test]
fn regression_acts_at_the_fitted_probability() {
    let fit = Logistic {
        intercept: 0.3,
        coefs: vec![-0.5],
    };
    let mut d = cases().remove(5).def;
    d.params = regression_params(&fit, &["load"]);
    let case = Case {
        def: d,
        view: view(&[("load", 2.0)]),
        trigger: trigger(&[]),
        reads_one: "load",
    };
    let share = share_acting(build(&case.def).unwrap().as_ref(), &case, 4_000);
    let want = sigmoid(0.3 - 0.5 * 2.0);
    assert_eq!(want, fit.probability(&[2.0]));
    assert!((share - want).abs() < 0.025, "{share} against {want}");
    let unknown = Case {
        view: view(&[]),
        ..case
    };
    assert!(react(build(&unknown.def).unwrap().as_ref(), &unknown, 0).is_empty());
}

#[test]
fn a_stated_range_is_held_wider_than_stated() {
    let case = cases().remove(6);
    let b = build(&case.def).unwrap();
    let mut delays: Vec<f64> = (0..8_000)
        .filter_map(|s| {
            react(b.as_ref(), &case, s)
                .first()
                .map(|e| e.at.since(t(AT)).0 as f64 / 86_400.0)
        })
        .collect();
    let acted = delays.len() as f64 / 8_000.0;
    assert!(
        (acted - 0.9).abs() < 0.02,
        "it happens at its chance: {acted}"
    );
    let inside =
        delays.iter().filter(|d| (1.0..=8.0).contains(*d)).count() as f64 / delays.len() as f64;
    // Stated 80% sure; held as 68.1% (§04 "From assumed to scored").
    assert!((inside - 0.681).abs() < 0.02, "{inside}");
    delays.sort_by(f64::total_cmp);
    let median = kernel::questions::quantile(&delays, 0.5);
    assert!(
        (median - 3.0).abs() < 0.1,
        "the best guess is the median: {median}"
    );

    // A choice that sets the delay moves the centre, and keeps the spread.
    let mut set = case.def.clone();
    set.params.insert("delay".into(), n(6.0));
    let moved = build(&set).unwrap();
    let mut later: Vec<f64> = (0..8_000)
        .filter_map(|s| {
            react(moved.as_ref(), &case, s)
                .first()
                .map(|e| e.at.since(t(AT)).0 as f64 / 86_400.0)
        })
        .collect();
    later.sort_by(f64::total_cmp);
    assert!((kernel::questions::quantile(&later, 0.5) - 6.0).abs() < 0.1);
}

#[test]
fn a_stated_range_needs_its_range() {
    let mut d = cases().remove(6).def;
    d.assumed = None;
    assert!(refused(&d).contains("`assumed`"));
    let mut d = cases().remove(6).def;
    d.assumed.as_mut().unwrap().param = "colour".into();
    assert!(refused(&d).contains("chance, delay or value"));
}

/// Issue #202: one estimate has one name, and it is never an id.
#[test]
fn a_stated_range_is_named_by_you_then_by_its_pack() {
    let yours = AssumedRange {
        param: "Hours per upload".into(),
        low: 1.0,
        best: 3.0,
        high: 8.0,
        sure: 0.8,
    };
    let mut d = cases().remove(6).def;
    assert_eq!(measure(&d, None), "Stated estimate");
    d.params.insert("measure".into(), s("Days to finish"));
    build(&d).unwrap();
    assert_eq!(measure(&d, None), "Days to finish");
    // Your description is of the `estimate` on the card. This delay reads another.
    assert_eq!(measure(&d, Some(&yours)), "Days to finish");
    d.params.insert("delay".into(), s("estimate"));
    assert_eq!(measure(&d, Some(&yours)), "Hours per upload");
    assert_eq!(measure(&d, None), "Days to finish");

    for not_a_name in [s(" "), n(3.0)] {
        let mut d = cases().remove(6).def;
        d.params.insert("measure".into(), not_a_name);
        assert!(refused(&d).contains("`measure`"));
    }
}

#[test]
fn every_shipped_stated_range_is_named() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut named = 0;
    for pack in [
        "packs/people",
        "packs/delivery",
        "integrations/examples/fieldsite",
    ] {
        let pack = kernel::schema::load_pack(&root.join(pack), &[]).unwrap();
        for d in pack.schema.behaviours.values() {
            if d.form == "stated_range" {
                assert_ne!(measure(d, None), "Stated estimate", "{}", d.behaviour);
                named += 1;
            }
        }
    }
    assert_eq!(named, 6);
}

// ---------------------------------------------------------------------------
// Money: amounts written as decimal strings, never as floats

/// A view whose attributes hold these values, as the kernel reads them from events.
fn view_of(attributes: &[(&str, Value)]) -> View {
    let mut v = view(&[]);
    for (k, value) in attributes {
        let attr = Attr {
            value: Some(value.clone()),
            grounding: Grounding::Observed,
        };
        v.attributes.insert((*k).to_owned(), attr);
    }
    v
}

fn trigger_with(fields: &[(&str, Value)]) -> Event {
    let fields = fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    Event::draft("_t/ask", t(AT), vec![EntityId::new("thing-1")], fields)
}

/// An amount as whole hundredths, read from its string without a float.
fn cents(amount: &str) -> i128 {
    let (sign, digits) = match amount.strip_prefix('-') {
        Some(d) => (-1, d),
        None => (1, amount),
    };
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    assert!(frac.len() <= 2, "{amount} has more than two places");
    sign * (whole.parse::<i128>().unwrap() * 100 + format!("{frac:0<2}").parse::<i128>().unwrap())
}

fn text_field<'a>(e: &'a Event, name: &str) -> &'a str {
    e.fields
        .get(name)
        .and_then(Value::as_text)
        .unwrap_or_else(|| panic!("{name} is not text in {e:?}"))
}

/// A balance plus the month's flow, in a currency: exact, and written as a string.
fn balance_rule() -> BehaviourDef {
    def(
        "arithmetic",
        Grounding::Rule,
        Target::Variable("balance".into()),
        &["balance", "currency"],
        &["_t/balance"],
        &[
            ("op", s("add")),
            ("amount", s("trigger.amount")),
            ("currency", s("currency")),
            ("emit", s("_t/balance")),
            ("field", s("amount")),
            ("after", n(1.0)),
            ("unit", s("months")),
        ],
    )
}

#[test]
fn arithmetic_in_a_currency_adds_amounts_exactly_and_writes_them_as_strings() {
    let b = build(&balance_rule()).unwrap();
    let react_on = |balance: &str, flow: Value| {
        let case = Case {
            def: balance_rule(),
            view: view_of(&[("balance", s(balance)), ("currency", s("USD"))]),
            trigger: trigger_with(&[("amount", flow)]),
            reads_one: "balance",
        };
        only(react(b.as_ref(), &case, 0))
    };
    let out = react_on("-12.5000", s("0.10"));
    assert_eq!(text_field(&out, "amount"), "-12.4000");
    assert_eq!(text_field(&out, "currency"), "USD");
    // A month is a twelfth of a 365-day year: 2,628,000 seconds.
    assert_eq!(out.at, t(AT).plus(kernel::nouns::Span(2_628_000)));
    // Past what a binary64 float holds to the cent.
    assert_eq!(
        text_field(&react_on("90071992547409931.01", s("0.01")), "amount"),
        "90071992547409931.02"
    );
    // 0.1 + 0.2 is 0.3, not 0.30000000000000004.
    assert_eq!(text_field(&react_on("0.1", n(0.2)), "amount"), "0.3");
    assert_eq!(
        text_field(&react_on("100.00", s("-100.00")), "amount"),
        "0.00"
    );

    // Multiplying keeps every place; a floor in the currency binds exactly.
    let mut d = balance_rule();
    d.params.insert("op".into(), s("multiply"));
    d.params.insert("amount".into(), s("1.05"));
    let case = Case {
        def: d.clone(),
        view: view_of(&[("balance", s("1234.56")), ("currency", s("USD"))]),
        trigger: trigger_with(&[]),
        reads_one: "balance",
    };
    let out = only(react(build(&d).unwrap().as_ref(), &case, 0));
    assert_eq!(text_field(&out, "amount"), "1296.2880");
    d.params.insert("op".into(), s("subtract"));
    d.params.insert("amount".into(), s("trigger.amount"));
    d.params.insert("floor".into(), s("0.00"));
    let case = Case {
        trigger: trigger_with(&[("amount", s("2000.00"))]),
        ..case
    };
    let out = only(react(build(&d).unwrap().as_ref(), &case, 0));
    assert_eq!(text_field(&out, "amount"), "0.00");

    // An amount that is not a plain decimal, or an unknown currency, leaves it silent.
    let unknown = Case {
        def: balance_rule(),
        view: view_of(&[("balance", s("1,234.56")), ("currency", s("USD"))]),
        trigger: trigger_with(&[("amount", s("1.00"))]),
        reads_one: "balance",
    };
    assert!(react(b.as_ref(), &unknown, 0).is_empty());
    let unknown = Case {
        view: view_of(&[("balance", s("1.00"))]),
        ..unknown
    };
    assert!(react(b.as_ref(), &unknown, 0).is_empty());

    let mut d = balance_rule();
    d.params.insert("currency".into(), n(840.0));
    assert!(refused(&d).contains("`currency` is"), "{}", refused(&d));
}

#[test]
fn amount_draws_from_its_knots_in_whole_cents_and_its_currency() {
    let mut d = cases().remove(7).def;
    d.params.remove("shift");
    d.reads.clear();
    let case = Case {
        def: d.clone(),
        view: view(&[]),
        trigger: trigger(&[]),
        reads_one: "",
    };
    let b = build(&d).unwrap();
    let draws: Vec<Event> = (0..4_000)
        .map(|s| only(react(b.as_ref(), &case, s)))
        .collect();
    let mut amounts: Vec<i128> = draws
        .iter()
        .map(|e| {
            assert_eq!(text_field(e, "currency"), "USD");
            assert_eq!(e.kind.as_str(), "_t/billed");
            assert_eq!(e.at, t(AT));
            let a = text_field(e, "amount");
            assert!(
                a.split_once('.').is_some_and(|(_, f)| f.len() == 2),
                "{a} is written to the cent"
            );
            cents(a)
        })
        .collect();
    amounts.sort();
    assert!(amounts[0] >= -4_000 && amounts[amounts.len() - 1] <= 9_000);
    let at = |level: f64| amounts[((amounts.len() - 1) as f64 * level).round() as usize];
    for (level, knot) in [
        (0.1, -2_000),
        (0.25, -500),
        (0.5, 1_000),
        (0.75, 3_000),
        (0.9, 5_500),
    ] {
        assert!(
            (at(level) - knot).abs() < 300,
            "at {level}: {} against {knot}",
            at(level)
        );
    }

    // A shift is added exactly to the same draw; an unknown shift adds nothing.
    let mut shifted = d.clone();
    shifted.params.insert("shift".into(), s("trigger.cut"));
    let sb = build(&shifted).unwrap();
    let cut = Case {
        trigger: trigger_with(&[("cut", s("250.10"))]),
        ..case
    };
    for seed in 0..200 {
        let plain = cents(text_field(&only(react(b.as_ref(), &cut, seed)), "amount"));
        let moved = cents(text_field(&only(react(sb.as_ref(), &cut, seed)), "amount"));
        assert_eq!(moved, plain + 25_010, "seed {seed}");
    }
    let no_cut = Case {
        trigger: trigger(&[]),
        ..cut
    };
    assert_eq!(
        react(sb.as_ref(), &no_cut, 7),
        react(b.as_ref(), &no_cut, 7),
        "nothing to add"
    );

    // Whole units with places: 0; the currency of an attribute; none known, silent.
    let mut whole = d.clone();
    whole.params.insert("places".into(), n(0.0));
    whole.params.insert("currency".into(), s("currency"));
    whole.reads = vec!["currency".into()];
    let in_eur = Case {
        def: whole.clone(),
        view: view_of(&[("currency", s("EUR"))]),
        trigger: trigger(&[]),
        reads_one: "currency",
    };
    let out = only(react(build(&whole).unwrap().as_ref(), &in_eur, 3));
    assert!(!text_field(&out, "amount").contains('.'));
    assert_eq!(text_field(&out, "currency"), "EUR");
    let none = Case {
        view: view(&[]),
        ..in_eur
    };
    assert!(react(build(&whole).unwrap().as_ref(), &none, 3).is_empty());

    let mut falling = d.clone();
    falling.params.insert("q50".into(), n(-30.0));
    assert!(refused(&falling).contains("never fall"));
    falling.params.insert("q50".into(), s("-30.00"));
    assert!(
        refused(&falling).contains("never fall"),
        "written as an amount"
    );
    let mut fine = d;
    fine.params.insert("places".into(), n(2.5));
    assert!(refused(&fine).contains("`places`"));
}

#[test]
fn stock_and_flow_within_a_window_leaves_out_a_later_crossing() {
    // 2,000.00 in the account, a floor of 1,500.00, and 300.00 a month going out: the
    // floor comes in 1.67 months, so not within the month.
    let d = def(
        "stock_flow",
        Grounding::Rule,
        event("_t/below"),
        &["balance", "floor"],
        &["_t/below"],
        &[
            ("stock", s("balance")),
            ("inflow", s("trigger.amount")),
            ("threshold", s("floor")),
            ("within", n(1.0)),
            ("unit", s("months")),
        ],
    );
    let b = build(&d).unwrap();
    let month = |balance: &str, flow: &str| Case {
        def: d.clone(),
        view: view_of(&[("balance", s(balance)), ("floor", s("1500.00"))]),
        trigger: trigger_with(&[("amount", s(flow))]),
        reads_one: "floor",
    };
    assert!(react(b.as_ref(), &month("2000.00", "-300.00"), 0).is_empty());
    // 1,700.00 less 400.00 a month reaches the floor at half a month.
    assert_eq!(
        only(react(b.as_ref(), &month("1700.00", "-400.00"), 0)).at,
        t(AT).plus(kernel::nouns::Span(1_314_000))
    );
    let mut open = d.clone();
    open.params.remove("within");
    let b = build(&open).unwrap();
    assert_eq!(
        only(react(b.as_ref(), &month("2000.00", "-300.00"), 0)).at,
        t(AT).plus(kernel::nouns::Span(4_380_000)),
        "with no window, the crossing at 5/3 of a month"
    );
}

/// #119. A range that reaches below zero used to stamp those replies at the trigger's
/// own instant, where a question opened by the same choice does not read them.
#[test]
fn a_stated_delay_is_never_at_the_triggers_instant() {
    let mut case = cases().remove(6);
    case.def.params.insert("delay".into(), n(1.0));
    case.def.params.insert("unit".into(), s("hours"));
    case.def.assumed = Some(AssumedRange {
        param: "delay".into(),
        low: 0.25,
        best: 1.0,
        high: 24.0,
        sure: 0.8,
    });
    let b = build(&case.def).unwrap();
    let waits: Vec<i64> = (0..4_000)
        .filter_map(|seed| {
            react(b.as_ref(), &case, seed)
                .first()
                .map(|e| e.at.since(t(AT)).0)
        })
        .collect();
    let acted = waits.len() as f64 / 4_000.0;
    assert!(
        (acted - 0.9).abs() < 0.02,
        "it still happens at its chance: {acted}"
    );
    let at_once = waits.iter().filter(|w| **w <= 0).count();
    assert_eq!(
        at_once,
        0,
        "{at_once} of {} at the trigger's instant",
        waits.len()
    );
}

/// #267. What a stated range gives one trigger, worked out rather than drawn, is what its
/// draws come to: the share of triggers it follows at all, the share of those inside a
/// question's window, and how long those take. Each case puts the draws where the working matters: a delay's
/// tail past the window, a chance held at 0 or 1, a window that opens late or ends early.
#[test]
fn a_stated_range_worked_out_is_what_its_draws_come_to() {
    use forms::assumed::worked_out;
    use kernel::nouns::Span;
    let hours = |h: i64| t(AT).plus(Span(h * 3_600));
    let range = |param: &str, low: f64, best: f64, high: f64, sure: f64| AssumedRange {
        param: param.into(),
        low,
        best,
        high,
        sure,
    };
    // (uncertain range, chance, delay in hours, window opens, window closes)
    let cases = [
        // The people pack's reply: 2% of replies come after two days.
        (
            range("delay", 0.25, 1.0, 24.0, 0.8),
            0.5,
            1.0,
            hours(0),
            hours(48),
        ),
        // The same range at its slow end.
        (
            range("delay", 0.25, 1.0, 24.0, 0.8),
            0.5,
            24.0,
            hours(0),
            hours(48),
        ),
        // A trigger ten hours into the window, and one before a window that opens late.
        (
            range("delay", 0.25, 1.0, 24.0, 0.8),
            0.5,
            1.0,
            hours(-10),
            hours(38),
        ),
        (
            range("delay", 0.25, 1.0, 24.0, 0.8),
            0.5,
            1.0,
            hours(2),
            hours(48),
        ),
        // A drawn chance held at 0 near the bottom of its range, and at 1 near the top.
        (
            range("chance", 0.2, 0.5, 0.8, 0.6),
            0.2,
            168.0,
            hours(0),
            hours(336),
        ),
        (
            range("chance", 0.6, 0.9, 1.0, 0.8),
            0.9,
            2.0,
            hours(0),
            hours(48),
        ),
        // A fixed delay past the window: it follows, never in time.
        (
            range("value", 1.0, 2.0, 3.0, 0.8),
            0.7,
            30.0,
            hours(0),
            hours(24),
        ),
    ];
    const DRAWS: u64 = 100_000;
    for (assumed, chance, delay, opened, due) in cases {
        let mut case = cases_of_stated();
        case.def.assumed = Some(assumed.clone());
        case.def.params.insert("chance".into(), n(chance));
        case.def.params.insert("delay".into(), n(delay));
        case.def.params.insert("unit".into(), s("hours"));
        if assumed.param == "value" {
            case.def.params.insert("value".into(), n(2.0));
            case.def.params.insert("field".into(), s("amount"));
        }
        let worked = worked_out(&case.def, &case.def.params, t(AT), opened, due)
            .unwrap_or_else(|| panic!("{assumed:?} is worked out"));
        let b = build(&case.def).unwrap();
        let (mut follows, mut inside) = (0u64, 0u64);
        let mut waits = Vec::new();
        for seed in 0..DRAWS {
            if let Some(e) = react(b.as_ref(), &case, seed).first() {
                follows += 1;
                if opened < e.at && e.at <= due {
                    inside += 1;
                    waits.push(e.at.since(t(AT)).0 as f64);
                }
            }
        }
        // Within a wait worked out for a share, that share of the drawn ones have landed.
        assert_eq!(worked.wait.is_some(), inside > 0, "{assumed:?}");
        for (share, wait) in [0.1, 0.5, 0.9].iter().zip(worked.wait.unwrap_or_default()) {
            let below = waits.iter().filter(|w| **w < wait).count() as f64;
            let upto = waits.iter().filter(|w| **w <= wait).count() as f64;
            let (n, error) = (waits.len().max(1) as f64, 0.01);
            assert!(
                inside == 0 || (below / n <= share + error && share - error <= upto / n),
                "{assumed:?} at {delay} h: {share} within {wait} s, drawn {} to {}",
                below / n,
                upto / n
            );
        }
        let close = |worked: f64, drawn: u64, of: u64| {
            let share = drawn as f64 / of as f64;
            let error = (worked * (1.0 - worked) / of as f64).sqrt();
            assert!(
                (share - worked).abs() <= 4.0 * error + 1e-9,
                "{assumed:?} at {chance}, {delay} h: worked out {worked}, drawn {share}"
            );
        };
        close(worked.follows, follows, DRAWS);
        close(worked.follows * worked.inside, inside, DRAWS);
    }
}

/// #267. A number read when it reacts is not worked out: it can differ run to run.
#[test]
fn a_stated_range_reading_an_attribute_is_not_worked_out() {
    let case = cases_of_stated();
    assert_eq!(case.def.params["delay"], s("typical_days"));
    let due = t(AT).plus(kernel::nouns::Span(86_400 * 14));
    assert_eq!(
        forms::assumed::worked_out(&case.def, &case.def.params, t(AT), t(AT), due),
        None
    );
}

fn cases_of_stated() -> Case {
    let case = cases().remove(6);
    assert_eq!(case.def.form, "stated_range");
    case
}
