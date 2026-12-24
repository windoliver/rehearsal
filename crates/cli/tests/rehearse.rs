//! Package 4.3 end to end with the real `rehearsal` binary (Done 4). The fidelity test of
//! package 3.5 ran first on invented people: Dee has 299 replies and is not tested, Cal
//! failed and Ann passed. Their persona replies are stored and replayed, through a server
//! started in this process with a clock that moves only when told, which the binary finds
//! through the data folder's `server.json`, as it finds any running server. Only Ann gets
//! a simulated reply. That turn is saved; the prompt set changes A → B → C → A within 30
//! days, and the server restarts. After each change and the restart, the raw responses,
//! the command's output, the old link, forks and re-runs hold no prediction from an
//! earlier activation, and practice still works with no persona call.
//!
//! Through the same server, "I'm taking this" and the if-then offered after the last turn
//! are handed to package 4.2's routes (Builds 5 and 6).
//!
//! Then the shipped binary on its own server: for a person limited to a local model the
//! command prints the link and no text, for a rehearsal and for "Ask about" alike; with a
//! hosted endpoint it gives practice, since no model is wired for persona replies yet,
//! and "Ask about" answers from Ann's card with the records it used (Build 8). That test
//! stops the server it started, through `rehearsal down`, even when it fails.

#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;
#[path = "../../advisor/tests/rehearse_support/mod.rs"]
mod rehearse_support;

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use advisor::rehearse::{SAMPLES, Voice, Wire};
use advisor::situations::Advisor;
use fidelity_support::{days, prompts, t0};
use kernel::nouns::{EntityId, SourceId, Span, Time};
use kernel::schema::load_pack;
use rehearse_support::{HOSTED, LATER, LOCAL, Wired, fixture, leaks, remember_ann, served};
use schedule::ManualClock;
use serde_json::{Value, json};
use server::{Bind, Options};
use store::Db;

const DRAFT: &str = "Can we move the launch soon? It needs about two weeks more.";

static WIRED: OnceLock<Wired> = OnceLock::new();

fn wired() -> &'static Wired {
    WIRED.get_or_init(|| Wired::new(Arc::new(fixture("A"))))
}

/// Persona replies from the stored ones, as the app would wire its model.
struct Voiced;

impl Wire for Voiced {
    fn voice(_: &Db) -> Option<Box<dyn Voice + '_>> {
        Some(Box::new(wired()))
    }
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    let options = Options::new(root, "0.1.0-test")
        .clock(clock.clone())
        .tick(Duration::from_millis(20))
        .routes(vec![
            server::core_routes(),
            server::situations::routes::<ingest::Unwired>(),
            server::rehearse::routes::<ingest::Unwired, Voiced>(),
        ]);
    match server::bind(options).expect("the server starts") {
        Bind::Bound(bound) => bound.publish().expect("the server publishes"),
        Bind::Held => panic!("the folder lock is held"),
    }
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

fn rehearsal(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs")
}

fn both(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", both(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A `GET` to the server running on this folder. Returns the status and the raw body.
fn raw_get(root: &Path, path: &str) -> (u16, String) {
    let file = server::client::running_server(root).expect("a server runs");
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n\
         Connection: close\r\n\r\n",
        file.port, file.token
    )
    .unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").expect("an HTTP reply");
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, body.to_owned())
}

/// No simulated reply, stance, sample count or spread, in words or in JSON.
fn no_prediction(what: &str, out: &str) {
    assert!(leaks(out).is_empty(), "{what}: {:?} in {out}", leaks(out));
    for word in ["Simulated reply", "Spread of", "Re-run 20 samples:"] {
        assert!(!out.contains(word), "{what}: {word} in {out}");
    }
}

#[test]
fn done_4_dee_cal_and_ann_through_the_command_then_a_rollback_and_a_restart() {
    let root = served("cli-rehearse", HOSTED);
    let clock = Arc::new(ManualClock::new(t0().plus(Span(3_600))));
    synced_at(&root, t0().plus(Span(3_600)));
    let running = serve(&root, &clock);
    let wired = wired();

    // Dee (299 replies) and Cal (failed): practice, with no persona call.
    for (person, why) in [("dee", "not tested yet"), ("cal", "failed")] {
        let out = ok(rehearsal(&root, &["rehearse", person, DRAFT]));
        assert!(out.contains("practice") && out.contains(why), "{out}");
        assert!(out.contains("Note: Give a date range"), "{out}");
        assert!(
            out.contains("Timing: ")
                && out.contains("% of cases, your starting estimate")
                && !out.contains("silence is more likely"),
            "{out}"
        );
        no_prediction(person, &out);
        let raw = ok(rehearsal(&root, &["rehearse", person, DRAFT, "--json"]));
        no_prediction(person, &raw);
    }
    assert_eq!(wired.replies.calls(), 0, "no persona call for Dee or Cal");

    // Ann (passed): one simulated reply and the spread of twenty, on recorded seeds.
    let raw = ok(rehearsal(&root, &["rehearse", "ann", DRAFT, "--json"]));
    let shown: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(shown["mode"], "simulated", "{shown}");
    let id = shown["rehearsal"].as_str().unwrap().to_owned();
    let seeds = &shown["turns"][0]["reply"]["predictions"]["seeds"];
    assert_eq!(seeds.as_array().unwrap().len(), SAMPLES, "{shown}");
    assert_eq!(wired.replies.calls(), SAMPLES);
    let out = ok(rehearsal(&root, &["rehearse", "--show", &id]));
    assert!(
        out.contains("Simulated reply, 1 of 20: \"Stored reply"),
        "{out}"
    );
    assert!(out.contains("Spread of 20 by stance"), "{out}");
    assert!(out.contains("Re-run 20 samples:"), "{out}");
    // The saved turn's direct link shows it while the gate is open.
    let link = format!("/rehearse/{id}/turns/1");
    let (code, body) = raw_get(&root, &link);
    assert_eq!(code, 200, "{body}");
    assert!(body.contains("Stored reply"), "{body}");
    let calls = wired.replies.calls();

    let check = |step: &str| {
        for path in [format!("/rehearse/{id}"), link.clone()] {
            let (code, body) = raw_get(&root, &path);
            assert_eq!(code, 200, "{step} {path}: {body}");
            no_prediction(&format!("{step} {path}"), &body);
        }
        for args in [
            &["rehearse", "--show", &id][..],
            &["rehearse", "--show", &id, "--json"],
            &["rehearse", "--show", &id, "--turn", "1"],
            &["rehearse", "--show", &id, "--turn", "1", "--json"],
            &["rehearse", "--fork", &id, "--from", "1", "--json"],
            &[
                "rehearse",
                "--fork",
                &id,
                "--from",
                "1",
                "Could we cut the scope?",
            ],
            &["rehearse", "--vary", &id, "date_range"],
        ] {
            let out = ok(rehearsal(&root, args));
            no_prediction(&format!("{step} {args:?}"), &out);
        }
        let refused = rehearsal(&root, &["rehearse", "--resample", &id]);
        assert!(!refused.status.success(), "{step}: {}", both(&refused));
        let said = both(&refused);
        assert!(said.contains("needs a current pass"), "{step}: {said}");
        no_prediction(step, &said);
        // Practice still works, without a persona call or a hidden prediction.
        let out = ok(rehearsal(&root, &["rehearse", "ann", DRAFT]));
        assert!(out.contains("practice"), "{step}: {out}");
        assert!(out.contains("Note: Give a date range"), "{step}: {out}");
        no_prediction(step, &out);
        assert_eq!(wired.replies.calls(), calls, "{step}: no persona call");
    };
    for (day, step) in [(1, "B"), (2, "C"), (3, "A")] {
        clock.set(t0().plus(days(day)));
        wired.set(prompts(step));
        check(step);
    }
    running.stop();
    clock.set(t0().plus(days(4)));
    let running = serve(&root, &clock);
    check("after the restart");
    running.stop();
}

#[test]
fn builds_5_and_6_taking_the_choice_and_keeping_the_plan_go_through_4_2() {
    let root = served("cli-rehearse-take", HOSTED);
    let now = t0().plus(Span(3_600));
    // A situation about Cal, from your own words, as `recommend "<words>"` opens one.
    let s = {
        let db = Db::open(&root).unwrap();
        let world = rehearse_support::world();
        let pack = load_pack(&rehearse_support::pack_dir(), &[]).unwrap();
        let (templates, _) = advisor::triggers::load(&[pack]);
        Advisor::new(&db, &world, templates)
            .unwrap()
            .describe(
                "Cal wants the launch dates in writing",
                Some(&EntityId::new("cal")),
                now,
            )
            .unwrap()
    };
    let choice = s.choices[0].choice.as_str().to_owned();
    synced_at(&root, now);
    let clock = Arc::new(ManualClock::new(now));
    let running = serve(&root, &clock);

    let args = [
        "rehearse",
        "cal",
        DRAFT,
        "--situation",
        &s.id,
        "--choice",
        &choice,
    ];
    let out = ok(rehearsal(&root, &args));
    assert!(out.contains("If-then: If "), "{out}");
    assert!(out.contains("Its forecasts: open."), "{out}");
    let id = out
        .lines()
        .find_map(|l| l.strip_prefix("Next turn: rehearsal rehearse --continue "))
        .and_then(|l| l.split(' ').next())
        .expect("the rehearsal's id")
        .to_owned();
    // A plan is kept with a choice you took: not yet.
    let early = rehearsal(&root, &["rehearse", "--plan", &id]);
    assert!(!early.status.success(), "{}", both(&early));
    assert!(
        both(&early).contains(&format!("--take {id}")),
        "{}",
        both(&early)
    );

    let taken = ok(rehearsal(&root, &["rehearse", "--take", &id]));
    assert!(
        taken.contains(&format!("Taken: {choice}, for {}.", s.id)),
        "{taken}"
    );
    let out = ok(rehearsal(&root, &["rehearse", "--show", &id]));
    assert!(out.contains("Its forecasts: committed."), "{out}");
    assert!(!out.contains("I'm taking this"), "{out}");
    let kept = ok(rehearsal(&root, &["rehearse", "--plan", &id]));
    // Its question comes from the timing layer: a reply expected, or silence.
    assert!(
        kept.starts_with(&format!("Plan kept with {}: ", s.id)),
        "{kept}"
    );
    assert!(kept.contains("cal"), "{kept}");
    running.stop();

    let db = Db::open(&root).unwrap();
    let world = rehearse_support::world();
    let plans = Advisor::new(&db, &world, Vec::new())
        .unwrap()
        .plans()
        .unwrap();
    assert_eq!(plans.len(), 1, "{plans:?}");
    assert_eq!(
        (plans[0].situation.as_str(), plans[0].choice.as_str()),
        (s.id.as_str(), choice.as_str())
    );
}

/// Stops the server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"]);
    }
}

#[test]
fn build_10_the_shipped_command_prints_only_a_link_for_a_local_only_person() {
    let root = served("cli-rehearse-local", LOCAL);
    let folder = Folder(root.clone());
    // Ann's card, written before the shipped server reads the folder on its own clock.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    remember_ann(&Db::open(&root).unwrap(), Time(now as i64));
    let question = "How does ann take it when a date slips?";
    let out = ok(rehearsal(&root, &["rehearse", "ann", DRAFT]));
    let port = server::client::running_server(&root)
        .expect("the command started the server")
        .port;
    let link = format!("http://127.0.0.1:{port}/chat/ann");
    assert_eq!(out, format!("{link}\n"), "the link, and no text");
    let raw = ok(rehearsal(&root, &["rehearse", "ann", DRAFT, "--json"]));
    let reply: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(reply, json!({ "local_only": true, "link": link }));
    let out = ok(rehearsal(&root, &["rehearse", "ann", "--ask", question]));
    assert_eq!(out, format!("{link}\n"), "Ask about: the link, and no text");

    // With a hosted endpoint the text comes back: practice, as nothing is wired yet.
    fs::write(root.join("settings.toml"), HOSTED).unwrap();
    let out = ok(rehearsal(&root, &["rehearse", "ann", DRAFT]));
    assert!(
        out.contains("practice") && out.contains("no model is wired"),
        "{out}"
    );
    assert!(out.contains("Note: Give a date range"), "{out}");
    no_prediction("the shipped binary", &out);

    // "Ask about" answers from the card, with the row it used and the records behind it.
    let out = ok(rehearsal(&root, &["rehearse", "ann", "--ask", question]));
    assert!(out.starts_with("From your records about ann"), "{out}");
    assert!(
        out.contains("  When a date slips: asks for a range of dates. 3 records for, 0 against"),
        "{out}"
    );
    for words in [
        "Which week, at the latest? Give me a range.",
        "A range please: the earliest and the latest day.",
        "Send me the range of dates before we talk.",
    ] {
        assert!(out.contains(&format!(" · mail · ann: “{words}”")), "{out}");
    }
    assert!(!out.contains("escalates") && !out.contains(LATER), "{out}");
    assert!(out.contains("No model was asked."), "{out}");
    no_prediction("Ask about", &out);
    drop(folder);
}
