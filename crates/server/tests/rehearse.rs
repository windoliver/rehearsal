//! Package 4.3 over real HTTP, on a server started in this process with a clock that
//! moves only when told: `POST /rehearse` syncs first when the last sync is over 30
//! minutes old (Build 9); a request from the terminal about a person limited to a local
//! model is answered with the Rehearse screen's link alone, while the page gets the
//! rehearsal and its "Ask about" answer (Builds 10, 8); and re-running samples is refused
//! without a current pass (Build 7). The fidelity test ran first on invented people, and
//! persona replies replay stored responses: no test reaches a model.

mod support;

#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;
#[path = "../../advisor/tests/rehearse_support/mod.rs"]
mod rehearse_support;

use std::path::Path;
use std::sync::{Arc, OnceLock};

use advisor::rehearse::{Voice, Wire};
use fidelity_support::t0;
use kernel::nouns::{SourceId, Span, Time};
use rehearse_support::{
    ASSUMED, HOSTED, LOCAL, SEND_DRAFT, Wired, first_draft_log, fixture, leaks, served, writer,
};
use schedule::{Clock, ManualClock};
use serde_json::{Value, json};
use server::ServerFile;
use store::Db;
use support::{get, options, send_json, start};

static WIRED: OnceLock<Wired> = OnceLock::new();

/// Persona replies from the stored ones, as the app would wire its model.
struct Voiced;

impl Wire for Voiced {
    fn voice(_: &Db) -> Option<Box<dyn Voice + '_>> {
        Some(Box::new(
            WIRED.get_or_init(|| Wired::new(Arc::new(fixture("A")))),
        ))
    }
    fn writer(db: &Db) -> Option<gateway::Gateway> {
        Some(writer(db, &Arc::default()))
    }
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::rehearse::routes::<ingest::Unwired, Voiced>(),
    ]))
}

fn post(file: &ServerFile, path: &str, body: &Value) -> (u16, Value) {
    send_json(file, "POST", path, body)
}

/// A sync of one source that ended at `at`, as `ingest` records it.
fn synced_at(root: &Path, at: Time) {
    let db = Db::open(root).unwrap();
    let ingest::job::Claim::Taken(lease) =
        ingest::job::claim(&db, &SourceId::new("mail"), at).unwrap()
    else {
        panic!("no other sync runs");
    };
    ingest::job::finish(&db, lease, Ok(()), at).unwrap();
}

const DRAFT: &str = "Can we move the launch soon? It needs about two weeks more.";

// ---------------------------------------------------------------------------
// Build 9: `rehearse` syncs first when the last sync is over 30 minutes old.

#[test]
fn build_9_rehearse_syncs_first_when_the_last_sync_is_over_30_minutes_old() {
    let root = served("rehearse-sync", HOSTED);
    let now = t0().plus(Span(3_600));
    let clock = Arc::new(ManualClock::new(now));
    synced_at(&root, now.plus(Span(-29 * 60)));
    let running = serve(&root, &clock);
    let file = running.info().clone();

    let begin = json!({ "person": "cal", "draft": DRAFT });
    let (code, shown) = post(&file, "/rehearse", &begin);
    assert_eq!(code, 200, "{shown}");
    assert_eq!(shown["synced"], false, "the last sync was 29 minutes ago");

    clock.set(now.plus(Span(2 * 60)));
    let (code, shown) = post(&file, "/rehearse", &begin);
    assert_eq!(code, 200, "{shown}");
    assert_eq!(shown["synced"], true, "the last sync was 31 minutes ago");
    assert_eq!(shown["turns"][0]["draft"], DRAFT, "{shown}");
}

// ---------------------------------------------------------------------------
// Build 10: for a person limited to a local model, the terminal gets the link and no
// text; the page gets the rehearsal.

#[test]
fn build_10_a_local_only_person_is_answered_in_the_terminal_with_the_link_alone() {
    let root = served("rehearse-local", LOCAL);
    let clock = Arc::new(ManualClock::new(t0().plus(Span(3_600))));
    synced_at(&root, clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let link = json!({
        "local_only": true,
        "link": format!("http://127.0.0.1:{}/chat/ann", file.port),
    });

    let (code, reply) = post(
        &file,
        "/rehearse",
        &json!({ "person": "ann", "draft": DRAFT, "door": "terminal" }),
    );
    assert_eq!((code, &reply), (200, &link), "the link, and nothing else");
    assert_eq!(WIRED.get().map_or(0, |w| w.replies.calls()), 0);

    // The page gets the rehearsal: Ann passed, so a simulated reply.
    let (code, page) = post(
        &file,
        "/rehearse",
        &json!({ "person": "ann", "draft": DRAFT }),
    );
    assert_eq!(code, 200, "{page}");
    assert_eq!(page["mode"], "simulated", "{page}");
    let id = page["rehearsal"].as_str().unwrap();

    // Every route asked from the terminal about this rehearsal answers with the link.
    for (code, reply) in [
        {
            let (c, b) = get(&file, &format!("/rehearse/{id}?door=terminal"));
            (c, serde_json::from_str::<Value>(&b).unwrap())
        },
        {
            let (c, b) = get(&file, &format!("/rehearse/{id}/turns/1?door=terminal"));
            (c, serde_json::from_str::<Value>(&b).unwrap())
        },
        post(
            &file,
            &format!("/rehearse/{id}/turn"),
            &json!({ "draft": "And by Friday?", "door": "terminal" }),
        ),
        post(
            &file,
            &format!("/rehearse/{id}/fork"),
            &json!({ "from": 1, "door": "terminal" }),
        ),
        post(
            &file,
            &format!("/rehearse/{id}/vary"),
            &json!({ "variation": "email", "door": "terminal" }),
        ),
        post(
            &file,
            &format!("/rehearse/{id}/resample"),
            &json!({ "door": "terminal" }),
        ),
        post(
            &file,
            "/rehearse/ask",
            &json!({ "person": "ann", "question": "Does she give dates?", "door": "terminal" }),
        ),
    ] {
        assert_eq!((code, &reply), (200, &link));
    }
    // The page's "Ask about" tab gets its answer.
    let (code, asked) = post(
        &file,
        "/rehearse/ask",
        &json!({ "person": "ann", "question": "Does she give dates?" }),
    );
    assert_eq!(code, 200, "{asked}");
    assert_eq!(asked["person"], "ann", "{asked}");
    assert!(
        asked["answer"]
            .as_str()
            .unwrap()
            .starts_with("Nothing on ann's card"),
        "{asked}"
    );
    // Nothing was played from the terminal: the rehearsal still has its one turn.
    let (code, body) = get(&file, &format!("/rehearse/{id}"));
    assert_eq!(code, 200, "{body}");
    let page: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(page["turns"].as_array().unwrap().len(), 1, "{page}");
}

// ---------------------------------------------------------------------------
// Build 7 and Build 1: re-running samples needs a current pass; without one the route
// refuses, and its answer holds no prediction.

#[test]
fn build_7_resampling_without_a_pass_is_refused() {
    let root = served("rehearse-resample", HOSTED);
    let clock = Arc::new(ManualClock::new(t0().plus(Span(3_600))));
    synced_at(&root, clock.now());
    let running = serve(&root, &clock);
    let file = running.info().clone();

    for person in ["cal", "dee"] {
        let (code, shown) = post(
            &file,
            "/rehearse",
            &json!({ "person": person, "draft": DRAFT }),
        );
        assert_eq!(code, 200, "{shown}");
        assert_eq!(shown["mode"], "practice", "{shown}");
        assert!(leaks(&shown.to_string()).is_empty(), "{shown}");
        let id = shown["rehearsal"].as_str().unwrap();
        let (code, refused) = post(&file, &format!("/rehearse/{id}/resample"), &json!({}));
        assert_eq!(code, 409, "{refused}");
        assert!(
            refused["error"].as_str().unwrap().contains("current pass"),
            "{refused}"
        );
        assert!(leaks(&refused.to_string()).is_empty(), "{refused}");
    }
    let (code, bad) = post(
        &file,
        "/rehearse",
        &json!({ "person": "nobody", "draft": DRAFT }),
    );
    assert_eq!(code, 400, "{bad}");
    let (code, missing) = post(&file, "/rehearse/reh-0/turn", &json!({ "draft": DRAFT }));
    assert_eq!(code, 404, "{missing}");
}

// ---------------------------------------------------------------------------
// Issue #132, sentences 3 and 5: a first draft through the route. The page and the
// terminal get the same words from one model call; for a folder whose records may only
// reach a local model, the terminal gets the page's link, opened on the choice.

#[test]
fn issue_132_every_door_gets_the_same_first_draft_and_a_local_only_terminal_the_link() {
    let root = served("rehearse-first-draft", HOSTED);
    let clock = Arc::new(ManualClock::new(t0().plus(Span(3_600))));
    let s = advisor::situations::Advisor::new(
        &Db::open(&root).unwrap(),
        &rehearse_support::world(),
        Vec::new(),
    )
    .unwrap()
    .describe(
        "Ann asked for the launch dates in writing",
        Some(&kernel::nouns::EntityId::new("ann")),
        clock.now(),
    )
    .unwrap();
    let running = serve(&root, &clock);
    let file = running.info().clone();

    let ask = json!({ "situation": s.id, "choice": "people/person_send_now" });
    let (code, page) = post(&file, "/rehearse/draft", &ask);
    assert_eq!(code, 200, "{page}");
    assert_eq!(page["draft"], SEND_DRAFT, "{page}");
    assert_eq!(page["assumed"], json!(ASSUMED), "{page}");
    assert_eq!(page["basis"], "suggestion", "{page}");
    let mut terminal = ask.clone();
    terminal["door"] = json!("terminal");
    let (code, from_terminal) = post(&file, "/rehearse/draft", &terminal);
    assert_eq!(
        (code, &from_terminal),
        (200, &page),
        "the same words by every door"
    );

    std::fs::write(root.join("settings.toml"), LOCAL).unwrap();
    let (code, link) = post(&file, "/rehearse/draft", &terminal);
    let want = format!(
        "http://127.0.0.1:{}/chat/ann?situation={}&choice=people%2Fperson_send_now",
        file.port, s.id
    );
    assert_eq!(
        (code, link),
        (200, json!({ "local_only": true, "link": want })),
        "the link, and nothing else"
    );
    let (code, still) = post(&file, "/rehearse/draft", &ask);
    assert_eq!(
        (code, &still),
        (200, &page),
        "the page still gets the draft"
    );
    let db = Db::open(&root).unwrap();
    assert_eq!(
        (first_draft_log(&db, "stored"), first_draft_log(&db, "hit")),
        (1, 2),
        "one model call; the other doors read its words from the cache"
    );

    // "Do nothing" writes to no one, and an unknown situation is not found.
    let nothing = json!({ "situation": s.id, "choice": "people/person_do_nothing" });
    let (code, refused) = post(&file, "/rehearse/draft", &nothing);
    assert_eq!(code, 400, "{refused}");
    let unknown = json!({ "situation": "sit-0", "choice": "people/person_send_now" });
    let (code, missing) = post(&file, "/rehearse/draft", &unknown);
    assert_eq!(code, 404, "{missing}");
}
