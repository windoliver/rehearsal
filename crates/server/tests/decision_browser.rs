//! Driven by web/e2e/decision.live.spec.ts. Run the same stored gateway and
//! invented holdout as #26, with the real page and a restartable server.
#[path = "../../learn/tests/fidelity_support/mod.rs"]
mod fidelity_support;
#[path = "support/judged.rs"]
mod judged;
#[path = "../../advisor/tests/rehearse_support/mod.rs"]
mod rehearse_support;
mod support;
use advisor::rehearse::{Voice, Wire};
use fidelity_support::{ann, cal, days, dee, prompts};

// Keep the invented conversation and its holdout on the demo timeline.
fn t0() -> kernel::nouns::Time {
    fidelity_support::t("2026-12-14T19:00:00Z")
}
use kernel::api::{Call, ModelError, ModelPort, Reply};
use learn::fidelity::Fidelity;
use rehearse_support::{LOCAL, Wired, fixture, served_at};
use schedule::{Clock, ManualClock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use store::Db;

// Retain the shared fixture's seed, stance and call accounting. The browser
// can detect any leaked reply by the same unique word in all five samples.
struct LaunchReplies(rehearse_support::Stored);
static PAUSE: AtomicBool = AtomicBool::new(false);
impl ModelPort for LaunchReplies {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        // Hold the second call so the browser has to show the first one live.
        if self.0.0.calls() == 1 {
            let start = std::time::Instant::now();
            while PAUSE.load(Ordering::Acquire) && start.elapsed().as_secs() < 45 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let mut reply = self.0.call(call)?;
        let mut body: serde_json::Value = serde_json::from_str(&reply.text).unwrap();
        let follow_up =
            call.prompt.contains("ann replied:") && call.prompt.contains("I can do Monday.");
        body["says"] = match (follow_up, body["stance"].as_u64().unwrap()) {
            (true, 1) => "Monday won’t work. Let’s keep Friday.",
            (true, 2) => "I can’t do Monday unless we move the Friday deadline.",
            (true, 3) => "Do you mean Monday for the draft or Friday for the review?",
            (true, 4) => "Monday works for the draft if we keep Friday for review.",
            (true, 5) => "Monday works. I’ll review it before Friday.",
            (false, 1) => "Friday is fixed. I can’t move the launch.",
            (false, 2) => "I doubt we can move it unless the team agrees by Friday.",
            (false, 3) => "Which Friday did you have in mind?",
            (false, 4) => "Two weeks works for me if we keep the review on Friday.",
            (false, 5) => "Yes, I’ll move the launch to the later Friday.",
            _ => unreachable!(),
        }
        .into();
        reply.text = body.to_string();
        Ok(reply)
    }
}

struct Voiced;
static WIRED: OnceLock<Wired> = OnceLock::new();
fn voice() -> &'static Wired {
    WIRED.get().unwrap()
}
impl Wire for Voiced {
    fn voice(_: &Db) -> Option<Box<dyn Voice + '_>> {
        Some(Box::new(voice()))
    }
    // First drafts (#132) replay stored drafts, apart from the persona replies' count.
    fn writer(db: &Db) -> Option<gateway::Gateway> {
        Some(rehearse_support::writer(db, &Arc::default()))
    }
}

#[test]
#[ignore = "started and stopped by Playwright"]
fn decision_server() {
    let root = served_at("decision-browser", LOCAL, t0());
    let replies = Arc::new(rehearse_support::Replies::default());
    let mut registry = gateway::Registry::default();
    advisor::rehearse::register(&mut registry).unwrap();
    let stored = gateway::Port(LaunchReplies(rehearse_support::Stored(replies.clone())));
    let gateway = gateway::Gateway::with_endpoints(
        Arc::new(Db::open(&root).unwrap()),
        fidelity_support::settings(),
        registry,
        [(
            "main".into(),
            Arc::new(stored) as Arc<dyn gateway::Endpoint>,
        )]
        .into(),
    )
    .unwrap();
    assert!(
        WIRED
            .set(Wired {
                gateway,
                fixture: Arc::new(fixture("A")),
                replies
            })
            .is_ok()
    );
    let clock = Arc::new(ManualClock::new(t0().plus(kernel::nouns::Span(3600))));
    judged::judged_folder(&root);
    rehearse_support::remember_ann(&Db::open(&root).unwrap(), clock.now());
    let start = || {
        support::start(support::options(&root, &clock).routes(vec![
            server::core_routes(),
            server::screens::routes::<ingest::Unwired>(),
            server::ingest_routes::routes::<ingest::Unwired>(),
            server::situations::routes::<ingest::Unwired>(),
            server::rehearse::routes::<ingest::Unwired, Voiced>(),
            server::confirmed_draft::routes(),
            server::delivery::routes(),
            server::commitments_routes::routes(),
            server::judge_routes::routes(),
            server::intake_routes::routes(server::context_items::ContextItems::Absent),
            server::decision::routes::<Voiced>(),
            server::guesses::routes(),
            server::futures::routes::<Voiced>(),
            server::rounds::routes::<Voiced>(),
            server::agent::routes(),
        ]))
    };
    let mut running = start();
    loop {
        println!(
            "ready {} {} {}",
            running.info().url,
            running.info().token,
            voice().replies.calls()
        );
        let mut command = String::new();
        if std::io::stdin().read_line(&mut command).unwrap() == 0 {
            break;
        }
        let db = Db::open(&root).unwrap();
        match command.trim() {
            "legacy claim" => {
                use intake::methods::{Library, Origin, Source};
                use kernel::api::{LogId, Row, Store};
                use kernel::nouns::{Event, Value};
                let now = clock.now();
                let lib = Library::new(&db, now);
                let rows = lib
                    .draft(Source {
                        name: "Earlier guide".into(),
                        origin: Origin::Given,
                        text: "Claim: Brief reminders help.".into(),
                    })
                    .unwrap();
                // The old log stored an in-use belief with no tie field.
                let accepted = lib.accept(&rows[0].id, &Default::default(), None).unwrap();
                let mut old = serde_json::to_value(accepted).unwrap();
                old["state"] = "in_use".into();
                old.as_object_mut().unwrap().remove("tie");
                let entry = serde_json::json!({"Statement":old});
                let mut event = Event::draft(
                    "methods/entry",
                    now,
                    vec![],
                    [("entry".into(), Value::Text(entry.to_string()))].into(),
                );
                event.recorded_at = now;
                db.append(LogId::Proposed, now, &[Row::Event(event)], None)
                    .unwrap();
            }
            "count" => (),
            // Ann's ask by mail has waited three days, for #232.
            "ask" => {
                use kernel::api::{Cursor, LogId, Row, Store};
                use kernel::nouns::{Event, SourceId, Span, Value};
                let now = clock.now();
                let text = |s: &str| Value::Text(s.to_owned());
                let mut ask = Event::draft(
                    "message",
                    now.plus(Span(-3 * 86_400)),
                    vec![],
                    [
                        ("sender_id", text("ann")),
                        ("recipients", text(r#"{"to":["sam"],"cc":[]}"#)),
                        ("thread_id", text("launch-dates")),
                        ("subject", text("Launch dates")),
                        ("body_text", text("Could you send me the launch dates?")),
                        ("is_from_self", Value::Bool(false)),
                        (
                            "seen_via",
                            text(r#"[{"source":"mail","account_id":"sam","native_id":"ask-1"}]"#),
                        ),
                    ]
                    .map(|(k, v)| (k.to_owned(), v))
                    .into(),
                );
                ask.id = "ask-1".into();
                ask.recorded_at = now;
                let read = Cursor {
                    source: SourceId::new("mail"),
                    position: "1".into(),
                    watermark: now,
                };
                db.append(LogId::Observed, now, &[Row::Event(ask)], Some(&read))
                    .unwrap();
                std::fs::write(root.join("settings.toml"), rehearse_support::HOSTED).unwrap();
                let pass = server::situations::jobs().jobs.remove(0);
                (pass.run)(&schedule::JobContext::new(&db, now)).unwrap();
            }
            // A minute passes, as between reading a comparison and taking a choice (#272).
            "a minute" => clock.set(clock.now().plus(kernel::nouns::Span(60))),
            "pause" => PAUSE.store(true, Ordering::Release),
            "resume" => PAUSE.store(false, Ordering::Release),
            "check-history" => {
                let prompts = voice().replies.prompts.lock().unwrap();
                let last = prompts.last().unwrap();
                assert!(last.contains("Could we move the review?"));
                assert!(last.contains("ann replied:") && last.contains("Friday"));
                assert!(last.contains("I can do Monday."));
            }
            "line" | "second speaker" => {
                let said = |name: &str| {
                    serde_json::json!({
                        "entity":name, "trigger":"people/message", "at":clock.now(),
                        "does":"nothing","event_at":null,"key":"cached-line",
                        "prompt":"forms/voice-1@1","model":"small-model","cached":true,"cites":["ann-1"]
                    })
                };
                let mut lines = vec![said("ann")];
                if command.trim() == "second speaker" {
                    lines.push(said("dee"));
                }
                db.write_sql(|tx| {
                    tx.execute(
                        r#"INSERT OR IGNORE INTO gateway_cache VALUES
                         ('cached-line','forms/voice-1@1','small-model',0,
                          '{"says":"The later date works.","does":"nothing"}','end_turn',?)"#,
                        [clock.now().0],
                    )?;
                    tx.execute(
                        "UPDATE advisor_runs SET said=? WHERE seed=0",
                        [serde_json::to_string(&lines).unwrap()],
                    )
                })
                .unwrap();
            }
            // Two of the people get a name on their card that is not their identifier (issue
            // 329): a new version of the card, which is where a reviewed name is kept.
            "names" => {
                for (id, name) in [("ann", "Ann Okafor"), ("dee", "Dee Marsh")] {
                    let changed = db
                        .write_sql(|tx| {
                            tx.execute(
                                "INSERT INTO intake_versions(object,file,body,recorded_at)
                                 SELECT object,file,json_set(body,'$.name',?2),?3
                                 FROM intake_versions WHERE object='entity:'||?1
                                 ORDER BY seq DESC LIMIT 1",
                                (id, name, clock.now().0),
                            )
                        })
                        .unwrap();
                    assert_eq!(changed, 1, "{id} has a card");
                }
            }
            // Ann passes and speaks for herself. Another of the choices asks Dee, who has not
            // passed and says nothing in the runs: only the advisor's own gate holds it back.
            "candidate" => {
                let changed = db
                    .write_sql(|tx| {
                        tx.execute(
                            "UPDATE advisor_run_sets SET plan = json_set(plan,
                                 '$.frame.setup.behaviours[0].form', 'voice',
                                 '$.choices[1].subject', 'dee')
                             WHERE json_type(plan, '$.frame.setup.behaviours[0].form') = 'text'
                               AND json_type(plan, '$.choices[1].subject') = 'text'",
                            [],
                        )?;
                        tx.execute(
                            "UPDATE advisor_situations SET body = json_set(body, '$.verdict',
                                 json_object('shown', 'no_pick', 'why',
                                 'behavioural predictions may not be shown: dee: not tested yet'))",
                            [],
                        )
                    })
                    .unwrap();
                assert_eq!(changed, 1);
            }
            "restart" => {
                running.stop();
                running = start();
            }
            "pass" => {
                voice().fixture.import(&[ann(440), cal(340), dee(299)]);
                clock.set(t0().plus(days(31)));
                Fidelity::open(&db)
                    .unwrap()
                    .tick(&*voice().fixture, clock.now())
                    .unwrap();
            }
            p => {
                if p == "before" {
                    clock.set(t0().plus(days(30)).plus(kernel::nouns::Span(-1)));
                } else {
                    voice().set(prompts(p));
                    clock.set(clock.now().plus(days(1)));
                }
                Fidelity::open(&db)
                    .unwrap()
                    .decide(
                        &fidelity_support::e("ann"),
                        Some(&voice().fixture.current()),
                        clock.now(),
                    )
                    .unwrap();
            }
        }
    }
    running.stop();
}
