//! Driven by web/e2e/money.live.spec.ts (package 5.2, issue 30). A data folder with the
//! money pack and an invented account: the January statement and the bank's warning of
//! 20 January are added, and the trigger pass raises "running low". The harness prints
//! `ready <url> <token> <situation>`; the line `statement` adds the bank's later
//! statement and balances, and it prints `ready` again.
#[path = "support/money.rs"]
mod money_data;
mod support;

use std::sync::Arc;

use money_data::{add, money_folder, statement};
use schedule::{Clock, ManualClock};
use server::context_items::ContextItems;
use store::Db;
use support::t;

#[test]
#[ignore = "started and stopped by Playwright"]
fn money_server() {
    let root = money_folder("money-browser");
    let clock = Arc::new(ManualClock::new(t("2026-02-02T09:00:00Z")));
    let running = support::start(support::options(&root, &clock).routes(vec![
        server::core_routes(),
        server::screens::routes::<server::wire::Scored>(),
        server::ingest_routes::routes::<server::wire::Scored>(),
        server::situations::routes::<server::wire::Scored>(),
        server::decision::routes::<server::rehearse::Unwired>(),
        server::judge_routes::routes(),
        server::money::routes(),
        server::intake_routes::routes(ContextItems::Absent),
    ]));
    let file = running.info().clone();
    let db = Db::open(&root).unwrap();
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
    clock.set(t("2026-02-04T11:00:00Z"));
    let job = server::situations::jobs().jobs.remove(0);
    (job.run)(&schedule::JobContext::new(&db, clock.now())).unwrap();
    let world = server::wire::world(&db).unwrap();
    let raised = advisor::situations::Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .situations()
        .unwrap();
    assert_eq!(raised.len(), 1, "{raised:#?}");
    let situation = raised[0].id.clone();
    loop {
        println!("ready {} {} {situation}", file.url, file.token);
        let mut command = String::new();
        if std::io::stdin().read_line(&mut command).unwrap() == 0 {
            break;
        }
        if command.trim() == "stale" {
            clock.set(t("2026-02-10T09:00:00Z"));
        }
        if command.trim() == "statement" {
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
        }
    }
    running.stop();
}
