//! Issue #58, as the Ledger shows it. The ledger is stored in a real data folder; the
//! screen's view model is the server's `/view/ledger` document; `rehearsal ledger`
//! prints that same document as a table, so the terminal and the browser agree.
//!
//! The ledger holds a yes-or-no reply, a question with three outcomes and two numbers in
//! unlike units, one corrected row, and one score stored under the first Brier
//! convention. The Brier score's tile, "How close the forecasts were" (#272), pools only
//! the forecasts with named outcomes, says how many, and puts the best baseline over
//! those same forecasts beside it, in words when the score is worse.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::api::{Cut, LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{
    Correction, Forecast, Loss, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey,
    score,
};
use kernel::nouns::{EntityId, QuestionTemplateId, Span, Time, Value};
use kernel::questions::{AnswerShape, Controller, Distribution, Quantile, Question, VoidReason};
use serde_json::Value as Json;
use server::views::ledger;
use store::Db;

const NAMES: [&str; 3] = ["global_base_rate", "past_frequency", "last_outcome"];

fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

fn folder(name: &str) -> Db {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    Db::create(&root).expect("a new data folder")
}

fn outcomes(names: &[&str]) -> AnswerShape {
    AnswerShape::Outcomes(names.iter().map(|n| n.to_string()).collect())
}

fn said(p: &[(&str, f64)]) -> Distribution {
    Distribution::Outcomes(p.iter().map(|(n, v)| (n.to_string(), *v)).collect())
}

fn yes(p: f64) -> Distribution {
    said(&[("yes", p), ("no", 1.0 - p)])
}

fn range(unit: &str, [lo, mid, hi]: [f64; 3]) -> Distribution {
    Distribution::Quantiles {
        unit: unit.into(),
        points: [(0.1, lo), (0.5, mid), (0.9, hi)]
            .into_iter()
            .map(|(level, value)| Quantile { level, value })
            .collect(),
    }
}

fn text(v: &str) -> Value {
    Value::Text(v.into())
}

/// Ledger rows, appended to the store in the order they are recorded.
struct Ledger<'d> {
    db: &'d Db,
}

impl Ledger<'_> {
    fn append(&self, rows: Vec<Row>) {
        let at = rows[0].recorded_at();
        self.db.append(LogId::Ledger, at, &rows, None).unwrap();
    }

    fn forecast(
        &self,
        template: &str,
        subject: &str,
        answer: AnswerShape,
        d: Distribution,
        opened: Time,
    ) -> Forecast {
        let q = Question {
            template: QuestionTemplateId::new(template),
            subject: EntityId::new(subject),
            opened,
            due: opened.plus(Span(86_400)),
            answer,
            settle: None,
            observer: None,
            void_if: Vec::new(),
            controlled_by: Controller::Others,
            grace: Span(7 * 86_400),
            carriers: Vec::new(),
            stimulus: None,
            conversation: Vec::new(),
        };
        let frame = Frame {
            as_of: opened,
            recorded_at: opened,
            horizon: q.due,
            seed: 1,
            setup: SetupKey {
                template: q.template.clone(),
                observer: None,
                behaviours: Vec::new(),
                model: Some("fixed".into()),
                prompts: None,
            },
        };
        let f = Forecast::new(q, frame, d, Origin::Shadow, opened);
        self.append(vec![Row::Forecast(f.clone())]);
        f
    }

    fn found(f: &Forecast, found: Resolved, at: Time, replaces: Option<&str>) -> (String, Row) {
        let id = format!(
            "row-{}-{}-{}",
            f.question.template, f.question.subject, at.0
        );
        let row = match replaces {
            None => Row::Resolution(Resolution {
                id: id.clone(),
                forecast: f.id.clone(),
                found,
                by: SettledBy::Rule,
                cites: Vec::new(),
                as_of: at,
                recorded_at: at,
            }),
            Some(before) => Row::Correction(Correction {
                id: id.clone(),
                forecast: f.id.clone(),
                replaces: before.into(),
                found,
                by: SettledBy::Rule,
                cites: Vec::new(),
                as_of: at,
                recorded_at: at,
            }),
        };
        (id, row)
    }

    fn scored(f: &Forecast, of: &str, at: Time, rule: Rule, value: Loss, b: [Loss; 3]) -> Row {
        Row::Score(Score {
            id: format!("score-{of}"),
            forecast: f.id.clone(),
            of: of.into(),
            rule,
            value,
            baselines: NAMES.iter().map(|n| n.to_string()).zip(b).collect(),
            setup: f.frame.setup.digest(),
            recorded_at: at,
        })
    }

    /// A resolution, or a correction of `replaces`, scored by the kernel beside three
    /// baselines.
    fn settle(
        &self,
        f: &Forecast,
        found: Value,
        at: Time,
        replaces: Option<&str>,
        baselines: [Distribution; 3],
    ) -> String {
        let (id, row) = Self::found(f, Resolved::Value(found.clone()), at, replaces);
        let (rule, value) = score(&f.distribution, &found).unwrap();
        let b = baselines.map(|d| score(&d, &found).unwrap().1);
        self.append(vec![row, Self::scored(f, &id, at, rule, value, b)]);
        id
    }
}

fn mixed(db: &Db) -> Time {
    let l = Ledger { db };
    let sent = t("2026-12-07T10:30:00Z");
    let asked = t("2026-12-08T09:00:00Z");
    let reply = l.forecast(
        "fx/replies-v1",
        "maya",
        outcomes(&["yes", "no"]),
        yes(0.62),
        sent,
    );
    let legacy = l.forecast(
        "fx/replies-v1",
        "dan",
        outcomes(&["yes", "no"]),
        yes(0.27),
        sent,
    );
    let stance = l.forecast(
        "fx/stance-v1",
        "dan",
        outcomes(&["agree", "ask", "refuse"]),
        said(&[("agree", 0.5), ("ask", 0.3), ("refuse", 0.2)]),
        asked,
    );
    let delay = l.forecast(
        "fx/delay-v1",
        "maya",
        AnswerShape::Number {
            unit: "days".into(),
        },
        range("days", [1.0, 3.0, 6.0]),
        asked,
    );
    let offer = l.forecast(
        "fx/offer-v1",
        "dan",
        AnswerShape::Number { unit: "USD".into() },
        range("USD", [900.0, 1000.0, 1200.0]),
        asked,
    );

    // First read: no reply from Maya. Dan's silence is scored as the first convention
    // stored it: (0.27 − 0)² + (0.73 − 1)² = 0.1458, its even baselines at 0.5.
    let first = t("2026-12-08T10:30:00Z");
    let (wrong, maya_row) = Ledger::found(&reply, Resolved::Value(text("no")), first, None);
    let (of, dan_row) = Ledger::found(&legacy, Resolved::Value(text("no")), first, None);
    l.append(vec![
        maya_row,
        Ledger::scored(
            &reply,
            &wrong,
            first,
            Rule::Brier,
            Loss::Number(0.3844),
            [0.25; 3].map(Loss::Number),
        ),
        dan_row,
        Ledger::scored(
            &legacy,
            &of,
            first,
            Rule::BrierSummed,
            Loss::Number(0.1458),
            [0.5; 3].map(Loss::Number),
        ),
    ]);

    // Late evidence: Maya did reply.
    l.settle(
        &reply,
        text("yes"),
        t("2026-12-09T09:00:00Z"),
        Some(&wrong),
        [yes(0.5), yes(0.6), yes(0.0)],
    );

    let later = t("2026-12-09T10:00:00Z");
    let third = 1.0 / 3.0;
    let (stance_of, stance_row) = Ledger::found(&stance, Resolved::Value(text("ask")), later, None);
    let (delay_of, delay_row) =
        Ledger::found(&delay, Resolved::Value(Value::Number(4.0)), later, None);
    let (offer_of, offer_row) =
        Ledger::found(&offer, Resolved::Value(Value::Number(1500.0)), later, None);
    let on = |f: &Forecast, found: &Value, of: &str, baselines: [Distribution; 3]| {
        let (rule, value) = score(&f.distribution, found).unwrap();
        let b = baselines.map(|d| score(&d, found).unwrap().1);
        Ledger::scored(f, of, later, rule, value, b)
    };
    l.append(vec![
        on(
            &stance,
            &text("ask"),
            &stance_of,
            [
                said(&[("agree", third), ("ask", third), ("refuse", third)]),
                said(&[("agree", 0.25), ("ask", 0.5), ("refuse", 0.25)]),
                said(&[("agree", 1.0), ("ask", 0.0), ("refuse", 0.0)]),
            ],
        ),
        stance_row,
        on(
            &delay,
            &Value::Number(4.0),
            &delay_of,
            [
                range("days", [2.0; 3]),
                range("days", [2.0; 3]),
                range("days", [5.0; 3]),
            ],
        ),
        delay_row,
        on(
            &offer,
            &Value::Number(1500.0),
            &offer_of,
            [
                range("USD", [1000.0; 3]),
                range("USD", [1000.0; 3]),
                range("USD", [1400.0; 3]),
            ],
        ),
        offer_row,
    ]);
    t("2026-12-10T12:00:00Z")
}

fn tiles(view: &Json) -> Vec<Json> {
    view["panels"]["tiles"]["data"]["tiles"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn tile<'v>(view: &'v Json, label: &str) -> &'v Json {
    view["panels"]["tiles"]["data"]["tiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["label"] == label)
        .unwrap_or_else(|| panic!("no tile {label} in {view:#}"))
}

fn rows(view: &Json) -> Vec<Json> {
    view["panels"]["forecasts"]["data"]["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The screen's view model and the terminal's table of it.
fn screen_and_terminal(db: &Db, now: Time) -> (Json, String) {
    let view = serde_json::to_value(ledger::view(db, now, &[]).unwrap()).unwrap();
    let table = cli::ledger::table(&view);
    (view, table)
}

/// Every tile prints in the terminal as a line of its label, value and note.
fn terminal_shows_every_tile(view: &Json, table: &str) {
    for t in tiles(view) {
        let (label, value, note) = (
            t["label"].as_str().unwrap(),
            t["value"].as_str().unwrap(),
            // The only time in a tile's note is when the next forecast is due.
            t["note"].as_str().unwrap_or("next due "),
        );
        let line = table
            .lines()
            .find(|l| l.starts_with(label))
            .unwrap_or_else(|| panic!("no line for {label} in\n{table}"));
        let rest = line[label.len()..].trim_start();
        let after = rest
            .strip_prefix(value)
            .unwrap_or_else(|| panic!("{label} is not {value} in: {line}"));
        if t["note"].is_array() {
            assert!(t["note"][1]["at"].is_string(), "{t}");
            assert!(after.trim().starts_with(note), "{line}");
            assert!(!after.contains('Z'), "the time is written out: {line}");
        } else {
            assert_eq!(after.trim(), note, "{line}");
        }
    }
}

#[test]
fn the_brier_tile_pools_named_outcomes_only_and_the_terminal_shows_the_same() {
    let db = folder("pooled");
    let now = mixed(&db);
    let (view, table) = screen_and_terminal(&db, now);

    assert_eq!(tile(&view, "Scored, last 30 days")["value"], "5");
    // (0.1444 + 0.39 + 0.0729) / 3 = 0.2024; past frequency (0.16 + 0.1875 + 0.25) / 3.
    // #272: in plain words, and a score worse than the simple estimate says so.
    let brier = tile(&view, "How close the forecasts were");
    assert_eq!(brier["value"], "0.202", "{view:#}");
    assert_eq!(
        brier["note"],
        "Worse than the simple estimate: past frequency scored 0.199 · Brier score over 3 forecasts with named outcomes, lower is better"
    );
    // The calibration error and the reliability diagram: the two yes-or-no replies.
    assert_eq!(
        tile(&view, "How honest the percentages were")["note"],
        "Calibration error over the 2 scored forecasts with two outcomes, lower is better"
    );
    let reliability = &view["panels"]["reliability"]["data"];
    let n: u64 = reliability["bins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["n"].as_u64().unwrap())
        .sum();
    assert_eq!(n, 2, "{reliability:#}");
    assert!(
        reliability["note"]
            .as_str()
            .unwrap()
            .starts_with("2 forecasts"),
        "{reliability:#}"
    );

    // Each row's score, in its own terms. Dan's reply was stored as 0.1458 and reads
    // 0.0729, its even baselines 0.25.
    let shown: Vec<(String, String)> = rows(&view)
        .iter()
        .map(|r| {
            (
                r["text"].as_str().unwrap().to_owned(),
                format!(
                    "{} · {}",
                    r["score"].as_str().unwrap_or("—"),
                    r["baseline"].as_str().unwrap_or("—")
                ),
            )
        })
        .collect();
    let expect = [
        (
            "Dan: fx/offer-v1",
            "193.33 · best baseline 50.00 (last outcome)",
        ),
        (
            "Maya: fx/delay-v1",
            "0.33 · best baseline 0.50 (last outcome)",
        ),
        (
            "Dan: fx/stance-v1",
            "0.39 · best baseline 0.19 (past frequency)",
        ),
        (
            "Dan: fx/replies-v1",
            "0.07 · best baseline 0.25 (global base rate)",
        ),
        (
            "Maya: fx/replies-v1",
            "0.14 · best baseline 0.16 (past frequency)",
        ),
        (
            "Maya: fx/replies-v1",
            "0.38 · best baseline 0.25 (global base rate)",
        ),
    ];
    assert_eq!(
        shown,
        expect
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect::<Vec<_>>(),
        "{view:#}"
    );

    // The terminal prints the same tiles and the same scores.
    terminal_shows_every_tile(&view, &table);
    for (who, score) in expect {
        assert!(
            table
                .lines()
                .any(|l| l.starts_with(who) && l.contains(score)),
            "no {who} row with {score} in\n{table}"
        );
    }

    // The export carries the score as read, unrounded; the stored row is as written.
    let csv = ledger::csv(&db, now).unwrap();
    let dan = csv
        .lines()
        .find(|l| l.contains(",dan,fx/replies-v1,"))
        .unwrap();
    assert!(dan.contains(",0.0729,global base rate,0.25,"), "{dan}");
    let stored = db
        .read(LogId::Ledger, &Cut { recorded_at: now })
        .unwrap()
        .rows
        .into_iter()
        .find_map(|r| match r {
            Row::Score(s) if s.rule == Rule::BrierSummed => Some(s),
            _ => None,
        })
        .expect("the first convention's row is kept");
    assert_eq!(
        (
            stored.value.as_number().unwrap(),
            stored.baselines["global_base_rate"].as_number().unwrap()
        ),
        (0.1458, 0.5)
    );
}

#[test]
fn with_nothing_scored_the_tiles_say_so_and_the_terminal_shows_the_same() {
    let db = folder("unscored");
    let l = Ledger { db: &db };
    let sent = t("2026-12-07T10:30:00Z");
    l.forecast(
        "fx/replies-v1",
        "maya",
        outcomes(&["yes", "no"]),
        yes(0.62),
        sent,
    );
    let gone = l.forecast(
        "fx/replies-v1",
        "dan",
        outcomes(&["yes", "no"]),
        yes(0.27),
        sent,
    );
    let (_, void) = Ledger::found(
        &gone,
        Resolved::Void(VoidReason::NotObservable),
        t("2026-12-08T10:30:00Z"),
        None,
    );
    l.append(vec![void]);
    let now = t("2026-12-08T11:00:00Z");
    let (view, table) = screen_and_terminal(&db, now);

    assert_eq!(tile(&view, "Open forecasts")["value"], "1");
    assert_eq!(tile(&view, "Scored, last 30 days")["value"], "0");
    let brier = tile(&view, "How close the forecasts were");
    assert_eq!(
        (&brier["value"], &brier["note"]),
        (
            &Json::from("none yet"),
            &Json::from("Brier score · nothing scored in the last 30 days")
        )
    );
    let calibration = tile(&view, "How honest the percentages were");
    assert_eq!(
        (&calibration["value"], &calibration["note"]),
        (
            &Json::from("none yet"),
            &Json::from("Calibration error · needs scored forecasts with two outcomes")
        )
    );
    assert_eq!(
        view["panels"]["reliability"]["data"]["bins"],
        Json::Array(Vec::new())
    );
    terminal_shows_every_tile(&view, &table);
}

#[test]
fn with_only_numbers_scored_there_is_no_brier_score_to_show() {
    let db = folder("numbers");
    let l = Ledger { db: &db };
    let asked = t("2026-12-08T09:00:00Z");
    let delay = l.forecast(
        "fx/delay-v1",
        "maya",
        AnswerShape::Number {
            unit: "days".into(),
        },
        range("days", [1.0, 3.0, 6.0]),
        asked,
    );
    l.settle(
        &delay,
        Value::Number(4.0),
        t("2026-12-09T10:00:00Z"),
        None,
        [
            range("days", [2.0; 3]),
            range("days", [2.0; 3]),
            range("days", [5.0; 3]),
        ],
    );
    let (view, table) = screen_and_terminal(&db, t("2026-12-10T12:00:00Z"));
    assert_eq!(tile(&view, "Scored, last 30 days")["value"], "1");
    let brier = tile(&view, "How close the forecasts were");
    assert_eq!(
        (&brier["value"], &brier["note"]),
        (
            &Json::from("none yet"),
            &Json::from("Brier score · no forecast with named outcomes scored in the last 30 days")
        )
    );
    terminal_shows_every_tile(&view, &table);
}

/// #203. The screen writes money in its currency's format, so a row carries each amount
/// exact, the best baseline's too. The terminal prints them as they are.
#[test]
fn a_money_row_carries_its_exact_amounts_and_the_terminal_prints_them() {
    let db = folder("money");
    let l = Ledger { db: &db };
    let usd = |amount: &str| -> Distribution {
        serde_json::from_value(serde_json::json!({
            "decimal": {"unit": "USD", "points": ([amount; 5])}
        }))
        .unwrap()
    };
    let f = l.forecast(
        "fx/balance-v1",
        "everyday",
        AnswerShape::Number {
            unit: "decimal:USD".into(),
        },
        usd("6845.30"),
        t("2026-12-08T09:00:00Z"),
    );
    let found = serde_json::json!({"unit": "USD", "amount": "6535.15"});
    l.settle(
        &f,
        serde_json::from_value(found).unwrap(),
        t("2026-12-09T10:00:00Z"),
        None,
        [usd("6000"), usd("6500"), usd("6845.30")],
    );

    let (view, table) = screen_and_terminal(&db, t("2026-12-10T12:00:00Z"));
    assert_eq!(
        rows(&view)[0]["money"],
        serde_json::json!({
            "unit": "USD", "outcome": "6535.15", "score": "155.075",
            "best": {"name": "past frequency", "score": "17.575"},
        })
    );
    assert!(
        table.contains("155.075 USD · best baseline 17.575 USD (past frequency)"),
        "{table}"
    );
}
