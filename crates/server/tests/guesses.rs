//! Issue #257 over real HTTP: your own guess, asked before Compare shows the shares of a
//! yes or no question.
//!
//! - Off by default: Compare asks nothing, shows the shares, and a guess is refused.
//! - The Ledger's switch turns it on. Compare then asks one question and withholds the
//!   shares until you answer or skip.
//! - The guess is saved before the shares appear and cannot be changed. A guess after the
//!   shares were shown is refused. It is never a row of the ledger.
//! - Every other route that sends a decision's shares holds them back the same way: its
//!   card (`/recommend`, `/situations`, `/situations/{id}`) and its runs' result
//!   (`/mcp/jobs/{job}` for agents, `/simulate/{job}`). Shares sent there close the
//!   question as Compare's do.
//!
//! The world is the people pack with its invented people and fortnight. Its reply
//! behaviour is assumed, so no run calls a model.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernel::api::{Cursor, Cut, LogId, Row, Store};
use kernel::nouns::{SourceId, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, ManualClock};
use serde_json::{Value, json};
use server::{ServerFile, wire};
use store::Db;
use support::*;

fn pack() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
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

/// A data folder with the people pack, its people and its fortnight of records, read to
/// `read_to`.
fn people_folder(name: &str, read_to: Time) -> PathBuf {
    let root = folder(name);
    copy_dir(&pack(), &root.join("packs/people"));
    let db = Db::open(&root).unwrap();
    let packs = wire::packs(&root).expect("the people pack loads");
    let at = t("2026-03-01T00:00:00Z");
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack(), &[]).unwrap()).unwrap();
    for entity in fixtures.world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    let mut by_time: BTreeMap<Time, Vec<Row>> = BTreeMap::new();
    for e in fixtures.events.iter().filter(|e| e.recorded_at <= read_to) {
        by_time
            .entry(e.recorded_at)
            .or_default()
            .push(Row::Event(e.clone()));
    }
    for (at, rows) in by_time {
        db.append(LogId::Observed, at, &rows, None).unwrap();
    }
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: read_to.to_string(),
        watermark: read_to,
    };
    db.append(LogId::Observed, read_to, &[], Some(&cursor))
        .unwrap();
    let ingest::job::Claim::Taken(lease) =
        ingest::job::claim(&db, &SourceId::new("mail"), read_to).unwrap()
    else {
        panic!("no other sync runs");
    };
    ingest::job::finish(&db, lease, Ok(()), read_to).unwrap();
    root
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::screens::routes::<ingest::Unwired>(),
        server::situations::routes::<ingest::Unwired>(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
        server::simulate::routes::<ingest::Unwired>(),
        server::mcp::routes::<advisor::rehearse::Unwired>(),
        server::guesses::routes(),
        server::rounds::routes::<advisor::rehearse::Unwired>(),
        server::futures::routes::<advisor::rehearse::Unwired>(),
        server::intake_routes::routes(server::context_items::ContextItems::Absent),
    ]))
}

fn post(file: &ServerFile, path: &str, body: &Value) -> (u16, Value) {
    send_json(file, "POST", path, body)
}

fn read(file: &ServerFile, path: &str) -> (u16, Value) {
    let (code, body) = get(file, path);
    (code, serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// A decision about Maya that is open, on her card and in what is attached to her, each with
/// whether it has simulated results to show.
fn pinned(file: &ServerFile) -> [(String, bool); 2] {
    let (_, card) = read(file, "/view/entity/maya");
    let (_, all) = read(file, "/view/entity/maya/attached/decisions");
    [&card["overview"]["decision"], &all["items"][0]].map(|d| {
        let id = d["id"].as_str().unwrap_or_else(|| panic!("{card} {all}"));
        (id.to_owned(), d["simulated"].as_bool().unwrap())
    })
}

/// A situation from your own words about `about`.
fn describe(file: &ServerFile, text: &str, about: &str) -> String {
    let (code, reply) = post(
        file,
        "/recommend",
        &json!({"text": text, "about": about, "wait_ms": 0}),
    );
    assert_eq!(code, 200, "{reply}");
    reply["described"].as_str().unwrap().to_owned()
}

/// Wait until the situation's runs are done, reading only the situation, never Compare.
/// With the switch off its card sends the shares, which closes the question.
fn played(file: &ServerFile, id: &str) {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let (code, card) = read(file, &format!("/situations/{id}"));
        assert_eq!(code, 200, "{card}");
        if card["situation"]["state"] == "shown" {
            return;
        }
        assert!(Instant::now() < deadline, "it was never shown: {card}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Compare's view once its runs are done.
fn compare(file: &ServerFile, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let (code, view) = read(file, &format!("/view/compare/{id}"));
        assert_eq!(code, 200, "{view}");
        if view["progress"]["state"] == "done" {
            return view;
        }
        assert!(Instant::now() < deadline, "its runs never ended: {view}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn shows_shares(view: &Value) -> bool {
    view["shown"]["choices"]
        .as_array()
        .is_some_and(|c| c.iter().any(|c| c["done"].as_u64() > Some(0)))
}

fn guess(file: &ServerFile, id: &str, answer: &str) -> (u16, Value) {
    post(
        file,
        &format!("/situations/{id}/guess"),
        &json!({"answer": answer}),
    )
}

fn ledger_rows(root: &Path) -> usize {
    Db::open(root)
        .unwrap()
        .read(
            LogId::Ledger,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap()
        .rows
        .len()
}

#[test]
fn compare_asks_for_your_guess_only_when_the_switch_is_on_and_never_after_the_shares() {
    let clock = clock();
    let root = people_folder("guesses", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let seen = describe(&file, "Maya asked me to move our Thursday call", "maya");
    played(&file, &seen);

    // Off by default: Compare asks nothing and shows the shares.
    let (code, ledger) = read(&file, "/view/ledger");
    assert_eq!(code, 200, "{ledger}");
    assert_eq!(ledger["panels"]["guesses"]["data"]["on"], false, "{ledger}");
    let view = compare(&file, &seen);
    assert!(view.get("guess").is_none(), "{view}");
    assert!(shows_shares(&view), "{view}");
    let (code, off) = guess(&file, &seen, "likely");
    assert_eq!(code, 409, "with the switch off a guess is refused: {off}");
    assert!(off["error"].as_str().unwrap().contains("off"), "{off}");

    // The Ledger's switch.
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let (_, ledger) = read(&file, "/view/ledger");
    assert_eq!(ledger["panels"]["guesses"]["data"]["on"], true, "{ledger}");
    let fresh = describe(&file, "Ask Tomas about the venue", "tomas");
    played(&file, &fresh);

    // The first comparison's shares were shown: it asks nothing, and a guess is refused.
    let view = compare(&file, &seen);
    assert!(view.get("guess").is_none(), "{view}");
    assert!(shows_shares(&view), "{view}");
    let (code, late) = guess(&file, &seen, "likely");
    assert_eq!(code, 409, "{late}");
    assert!(
        late["error"].as_str().unwrap().contains("shown"),
        "refused because the shares were shown: {late}"
    );

    // The second asks one question about its yes or no goal, and shows no share yet.
    let view = compare(&file, &fresh);
    let asked = view["guess"].clone();
    assert!(
        asked["outcome"].is_string() && asked["text"].is_string(),
        "{view}"
    );
    for withheld in [
        "shown",
        "gaps",
        "sensitivity",
        "missing",
        "basis",
        "verdict",
        "goals",
    ] {
        assert!(
            view.get(withheld).is_none(),
            "{withheld} before the guess: {view}"
        );
    }
    let (code, unknown) = guess(&file, &fresh, "certain");
    assert_eq!(code, 400, "{unknown}");

    let rows = ledger_rows(&root);
    let (code, saved) = guess(&file, &fresh, "likely");
    assert_eq!(code, 200, "{saved}");
    assert_eq!(ledger_rows(&root), rows, "a guess is never a ledger row");
    let view = compare(&file, &fresh);
    assert!(shows_shares(&view), "{view}");
    assert!(view.get("guess").is_none(), "{view}");
    assert_eq!(view["guessed"]["answer"], "likely", "{view}");
    assert_eq!(
        (&asked["question"], &asked["outcome"]),
        (
            &view["shown"]["lead"]["question"],
            &view["shown"]["lead"]["outcome"]
        ),
        "the question asked is the goal the shares are of: {view}"
    );
    let (code, again) = guess(&file, &fresh, "very_likely");
    assert_eq!(code, 409, "a saved guess cannot be changed: {again}");
    assert_eq!(compare(&file, &fresh)["guessed"]["answer"], "likely");
}

#[test]
fn a_skip_shows_the_shares_and_closes_the_question() {
    let clock = clock();
    let root = people_folder("guess-skip", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let id = describe(&file, "Maya asked me to move our Thursday call", "maya");
    played(&file, &id);

    assert!(compare(&file, &id)["guess"].is_object());
    let (code, skipped) = guess(&file, &id, "skip");
    assert_eq!(code, 200, "{skipped}");
    let view = compare(&file, &id);
    assert!(shows_shares(&view), "{view}");
    assert!(view.get("guessed").is_none(), "a skip is no guess: {view}");
    let (code, late) = guess(&file, &id, "likely");
    assert_eq!(code, 409, "{late}");
}

/// A card that holds back every share while your guess is owed, and says why.
fn holds_back(card: &Value) {
    assert!(
        card["withheld"]
            .as_str()
            .is_some_and(|w| w.contains("guess")),
        "{card}"
    );
    assert!(card["guess"]["outcome"].is_string(), "{card}");
    assert!(card["sensitivity"].is_null(), "{card}");
    assert_eq!(card["gaps"], json!([]), "{card}");
    for c in card["choices"].as_array().unwrap() {
        assert!(c["lead"].is_null(), "{card}");
        assert_eq!(c["questions"], json!({}), "{card}");
    }
}

fn card_shares(card: &Value) -> bool {
    card["choices"]
        .as_array()
        .is_some_and(|c| c.iter().any(|c| c["lead"].is_object()))
}

fn card_in<'a>(reply: &'a Value, id: &str) -> &'a Value {
    reply["situations"]
        .as_array()
        .and_then(|all| all.iter().find(|c| c["situation"]["id"] == id))
        .unwrap_or_else(|| panic!("{id} is not listed: {reply}"))
}

/// A job's result that holds back every share while your guess is owed, and says why.
fn result_holds_back(result: &Value) {
    assert_eq!(result["state"], "done", "{result}");
    assert!(
        result["withheld"]
            .as_str()
            .is_some_and(|w| w.contains("guess")),
        "{result}"
    );
    for key in [
        "choices",
        "lead",
        "leader",
        "anchor",
        "order",
        "sensitivity",
    ] {
        assert!(
            result.get(key).is_none(),
            "{key} before the guess: {result}"
        );
    }
    for line in result["words"].as_array().into_iter().flatten() {
        assert!(!line.as_str().unwrap().contains('%'), "{result}");
    }
}

fn result_shares(result: &Value) -> bool {
    result["choices"]
        .as_array()
        .is_some_and(|c| c.iter().any(|c| c["done"].as_u64() > Some(0)))
}

#[test]
fn every_door_to_the_shares_waits_for_your_guess() {
    let clock = clock();
    let root = people_folder("guess-doors", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let id = describe(&file, "Maya asked me to move our Thursday call", "maya");
    played(&file, &id);
    let view = compare(&file, &id);
    assert!(view["guess"].is_object(), "{view}");
    let job = view["job"].as_str().unwrap().to_owned();

    let (code, card) = read(&file, &format!("/situations/{id}"));
    assert_eq!(code, 200, "{card}");
    holds_back(&card);
    let (code, all) = read(&file, "/situations");
    assert_eq!(code, 200, "{all}");
    holds_back(card_in(&all, &id));
    let (code, recommended) = post(&file, "/recommend", &json!({"wait_ms": 0}));
    assert_eq!(code, 200, "{recommended}");
    holds_back(card_in(&recommended, &id));
    for door in [format!("/mcp/jobs/{job}"), format!("/simulate/{job}")] {
        let (code, result) = read(&file, &door);
        assert_eq!(code, 200, "{door}: {result}");
        result_holds_back(&result);
    }

    // None of them showed a share, so the guess is still taken; then they all send them.
    let (code, saved) = guess(&file, &id, "likely");
    assert_eq!(code, 200, "{saved}");
    let (_, card) = read(&file, &format!("/situations/{id}"));
    assert!(card_shares(&card), "{card}");
    assert!(card.get("guess").is_none(), "{card}");
    let (_, all) = read(&file, "/situations");
    assert!(card_shares(card_in(&all, &id)), "{all}");
    for door in [format!("/mcp/jobs/{job}"), format!("/simulate/{job}")] {
        let (_, result) = read(&file, &door);
        assert!(result_shares(&result), "{door}: {result}");
    }
}

#[test]
fn shares_sent_by_another_door_close_the_question() {
    let clock = clock();
    let root = people_folder("guess-seen-elsewhere", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let card = describe(&file, "Maya asked me to move our Thursday call", "maya");
    let agent = describe(&file, "Ask Tomas about the venue", "tomas");
    played(&file, &card);
    played(&file, &agent);
    assert!(compare(&file, &card)["guess"].is_object());
    let job = compare(&file, &agent)["job"].as_str().unwrap().to_owned();

    // With the switch off, the situation's card and the agent's result send the shares.
    let (code, off) = post(&file, "/ledger/guesses", &json!({"on": false}));
    assert_eq!(code, 200, "{off}");
    let (_, sent) = read(&file, &format!("/situations/{card}"));
    assert!(card_shares(&sent), "{sent}");
    let (_, sent) = read(&file, &format!("/mcp/jobs/{job}"));
    assert!(result_shares(&sent), "{sent}");

    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    for id in [&card, &agent] {
        assert!(compare(&file, id).get("guess").is_none(), "{id}");
        let (code, late) = guess(&file, id, "likely");
        assert_eq!(code, 409, "{id}: {late}");
        assert!(late["error"].as_str().unwrap().contains("shown"), "{late}");
    }
}

/// Options that the simulation plays as one choice, or not at all, cannot be told apart by
/// it. A share would read as the answer, so no route sends one, and no guess is asked about
/// it. With two of your options played apart, the shares are there as before.
#[test]
fn a_comparison_that_cannot_choose_between_your_options_sends_no_share_at_any_door() {
    let clock = clock();
    let root = people_folder("cannot-choose", clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let (code, on) = post(&file, "/ledger/guesses", &json!({"on": true}));
    assert_eq!(code, 200, "{on}");
    let one = "The simulation plays “Email Maya tonight” and “Call tomorrow” as one choice: send \
               them the message now. It cannot say which of your options is better, so no \
               percentage is shown.";
    let none = "The simulation cannot play “Cancel the launch”. It cannot say which of your options \
                is better, so no percentage is shown.";
    for (words, why) in [
        ("Should I email Maya tonight or call her tomorrow?", one),
        ("Should I email Maya tonight or cancel the launch?", none),
    ] {
        let id = describe(&file, words, "maya");
        played(&file, &id);
        let view = compare(&file, &id);
        assert_eq!(view["withheld"], why, "{view}");
        assert_eq!(view["cannotChoose"], true, "{view}");
        for left_out in [
            "shown",
            "guess",
            "gaps",
            "sensitivity",
            "missing",
            "basis",
            "verdict",
        ] {
            assert!(view.get(left_out).is_none(), "{left_out}: {view}");
        }
        // The terminal and the agent read the card, the runs, the rounds and the futures.
        let (_, card) = read(&file, &format!("/situations/{id}"));
        assert_eq!(card["withheld"], why, "{card}");
        assert_eq!(
            card["situation"]["verdict"],
            json!({"shown": "no_pick", "why": why})
        );
        for c in card["choices"].as_array().unwrap() {
            assert_eq!(
                (&c["lead"], &c["questions"]),
                (&Value::Null, &json!({})),
                "{card}"
            );
        }
        let job = view["job"].as_str().unwrap();
        for path in [
            format!("/mcp/jobs/{job}"),
            format!("/simulate/{job}"),
            format!("/view/compare/{id}/rounds"),
            format!("/situations/{id}/rounds"),
            format!("/view/compare/{id}/futures"),
        ] {
            let (code, sent) = read(&file, &path);
            assert_eq!(
                (code, &sent["withheld"]),
                (200, &json!(why)),
                "{path}: {sent}"
            );
            assert!(
                sent.get("choices").is_none() && sent.get("rounds").is_none(),
                "{path}: {sent}"
            );
        }
        // Her card and what is attached to her have no result to open.
        assert_eq!(pinned(&file), [(id.clone(), false), (id.clone(), false)]);
        // You can still take it, and its forecasts are kept for the Ledger.
        let take = json!({"choice": "people/person_send_now"});
        let (code, taken) = post(&file, &format!("/situations/{id}/take"), &take);
        assert_eq!(code, 200, "{taken}");
        assert!(
            !taken["situation"]["committed"]
                .as_array()
                .unwrap()
                .is_empty(),
            "{taken}"
        );
    }
    let (code, off) = post(&file, "/ledger/guesses", &json!({"on": false}));
    assert_eq!(code, 200, "{off}");
    for words in [
        "Should I email Maya tonight or wait?",
        "Should I email Maya tonight, call her tomorrow or wait?",
        "Should I ask Maya for the notes?",
    ] {
        let id = describe(&file, words, "maya");
        played(&file, &id);
        let view = compare(&file, &id);
        assert!(
            shows_shares(&view) && view.get("withheld").is_none(),
            "{words}: {view}"
        );
        assert_eq!(pinned(&file).map(|(_, simulated)| simulated), [true, true]);
    }
}
