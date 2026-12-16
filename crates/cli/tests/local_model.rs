//! Real CLI wiring, a loopback-only replay endpoint, no hosted service.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    process::Command,
};

struct Demo(tempfile::TempDir);
impl Demo {
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_rehearsal"));
        c.arg("--data").arg(self.0.path().join("data"));
        c
    }
}
impl Drop for Demo {
    fn drop(&mut self) {
        let _ = self.command().arg("down").output();
    }
}

#[test]
fn local_opt_in_recalls_a_method_but_never_unlocks_an_untested_person() {
    let d = Demo(tempfile::tempdir().unwrap());
    assert!(d.command().arg("up").output().unwrap().status.success());
    let root = d.0.path().join("data");
    let f = server::client::running_server(&root).unwrap();
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{}", f.port);
    let post = || {
        client
            .post(format!("{url}/methods"))
            .bearer_auth(&f.token)
            .json(&json!({"origin":"named","name":"The fictional review guide"}))
            .send()
            .unwrap()
    };
    let get = |route: &str| {
        client
            .get(format!("{url}/{route}"))
            .bearer_auth(&f.token)
            .send()
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<Value>()
            .unwrap()
    };
    assert_eq!(post().status().as_u16(), 400);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let replay = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let mut buf = BufReader::new(&conn);
        let mut size = 0;
        for line in buf.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            if let Some(len) = line.to_lowercase().strip_prefix("content-length: ") {
                size = len.parse().unwrap()
            }
        }
        let mut bytes = vec![0; size];
        buf.read_exact(&mut bytes).unwrap();
        let body = serde_json::from_slice::<Value>(&bytes).unwrap();
        assert_eq!(body["model"], "test-local");
        assert!(body.to_string().contains("fictional review guide"));
        assert!(body.get("tools").is_none());
        let answer=json!({"choices":[{"finish_reason":"stop","message":{"content":"{\"guidance\":\"Move: Offer two review times.\"}"}}]}).to_string();
        write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",answer.len()).unwrap();
    });
    let config = root.join("local-model.json");
    fs::write(
        &config,
        json!({"model":"test-local","port":port}).to_string(),
    )
    .unwrap();
    let response = post();
    assert!(
        response.status().is_success(),
        "{}",
        response.text().unwrap()
    );
    replay.join().unwrap();
    let row = &get("methods")["statements"][0];
    assert_eq!(row["state"], "draft");
    assert_eq!(row["text"], "Offer two review times.");
    assert!(row["passage"].is_null());
    assert!(get("fidelity")["activation"].is_null());
    fs::write(
        &config,
        json!({"model":"test-local","port":port,"allow_records":true,"evaluate_voice":true})
            .to_string(),
    )
    .unwrap();
    let gate = get("fidelity/maya");
    assert_eq!(gate["open"], false);
    assert_eq!(
        get("fidelity")["activation"]["setup"]["model"],
        "test-local"
    );
    fs::write(
        &config,
        json!({"model":"test-local","port":port,"url":"http://example.org"}).to_string(),
    )
    .unwrap();
    assert_eq!(post().status().as_u16(), 400);
}

#[test]
fn only_matched_direct_exchanges_enter_the_fidelity_gate_and_only_after_opt_in() {
    use learn::fidelity::{Fidelity, job::Wire};
    use server::local_model::Local;
    use std::process::Stdio;
    let d = Demo(tempfile::tempdir().unwrap());
    let root = d.0.path().join("data");
    let run = |args: &[&str], input: &str| {
        let mut c = d
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["scope", "add", "demo-mail"], "");
    run(
        &["scope", "allow", "demo-mail", "person", "maya@example.org"],
        "",
    );
    let mut handoff: Value = serde_json::from_str(include_str!(
        "../../../integrations/examples/cedar-rescheduled.json"
    ))
    .unwrap();
    let mut group = handoff["records"][0].clone();
    group["recipients"]["cc"] = json!(["somebody@example.org"]);
    group["native_id"] = json!("other-group");
    group["source_ts"] = json!("2026-12-08T09:00:00Z");
    group["body_text"] = json!("Message copied to the group.");
    handoff["records"].as_array_mut().unwrap().insert(2, group);
    run(&["ingest", "--stdin"], &handoff.to_string());
    run(
        &["intake"],
        "Maya helps review the river survey.\nperson\nMaya\nWe discussed the opening.\nThe draft is ready\nReplied that day\nmaya@example.org\ndemo-mail\nyes\n",
    );
    run(&["down"], "");
    let db = store::Db::open(&root).unwrap();
    let now = kernel::nouns::Time::parse("2090-01-01T00:00:00Z").unwrap();
    assert!(Local::inputs(&db).is_none());
    fs::write(
        root.join("local-model.json"),
        json!({"model":"replay-only","port":1,"allow_records":true,"evaluate_voice":true})
            .to_string(),
    )
    .unwrap();
    let inputs = Local::inputs(&db).unwrap();
    let dates = inputs.dates(now).unwrap();
    assert_eq!(dates.len(), 1);
    assert_eq!(dates[0].person.as_str(), "maya");
    assert!(dates[0].known_at > dates[0].at);
    assert!(inputs.dates(dates[0].at).unwrap().is_empty());
    let gate = Fidelity::open(&db).unwrap();
    gate.tick(inputs.as_ref(), now).unwrap();
    let status = gate.gate(&dates[0].person).unwrap();
    assert!(!status.open);
    assert_eq!(status.status.replies, 1);
    assert!(gate.reads().unwrap().is_empty());
    // Simulate a prior claim. The direct message has not been extracted yet.
    db.write_sql(|tx| {
        tx.execute("INSERT INTO fidelity_batches(n,activation,at) VALUES (1,1,?1)",[now.0])?;
        tx.execute("INSERT INTO fidelity_reads(person,activation,batch,seed,at,accept_from,check_from,last_stimulus,cases)
                    VALUES('maya',1,1,1,?1,0,0,0,1)",[now.0])?;
        Ok(())
    }).unwrap();
    let missing = inputs.cases(now);
    server::remember::remember(&db, None, now).unwrap();
    // No endpoint is listening on port 1, so no usable verdict is available.
    let unjudged = inputs.cases(now);
    assert!(
        matches!(&missing, Ok(c) if c.is_empty()) && matches!(&unjudged, Ok(c) if c.is_empty()),
        "missing text {:?}, missing verdict {:?}",
        missing.err(),
        unjudged.err()
    );
    assert_eq!(gate.reads().unwrap().len(), 1);
}

// Issue #132: a first draft reads a record, so the app's wiring writes one only with the
// records opt-in, and its gateway has the first-draft prompt pinned.
#[test]
fn a_first_draft_is_written_only_with_the_records_opt_in() {
    use advisor::rehearse::{FIRST, Wire};
    use server::local_model::Local;
    let d = Demo(tempfile::tempdir().unwrap());
    let root = d.0.path().join("data");
    let db = store::Db::create(&root).unwrap();
    assert!(Local::writer(&db).is_none(), "no local model");
    let config = root.join("local-model.json");
    fs::write(&config, json!({"model":"replay-only","port":1}).to_string()).unwrap();
    assert!(Local::writer(&db).is_none(), "a model for titles only");
    fs::write(
        &config,
        json!({"model":"replay-only","port":1,"allow_records":true}).to_string(),
    )
    .unwrap();
    let writer = Local::writer(&db).expect("the records opt-in");
    assert_eq!(writer.registry().pinned(FIRST).map(|p| p.version), Some(2));
}

/// A loopback stand-in for a local model server: it lists `models` at `/v1/models` and
/// answers nothing else.
fn model_list(models: &[&str]) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let list = json!({"object":"list","data":models.iter().map(|m| json!({"id":m,"object":"model"})).collect::<Vec<_>>()}).to_string();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { continue };
            let mut head = String::new();
            let mut lines = BufReader::new(&conn);
            while lines.read_line(&mut head).is_ok_and(|n| n > 2) {}
            let (status, body) = if head.starts_with("GET /v1/models ") {
                ("200 OK", list.as_str())
            } else {
                ("404 Not Found", "{}")
            };
            let _ = write!(
                conn,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    port
}

// Issue #269: Sources finds a model server already running on this machine and writes
// local-model.json for you, under the same rules as one written by hand.
#[test]
fn sources_finds_a_running_model_server_and_writes_the_opt_ins() {
    let d = Demo(tempfile::tempdir().unwrap());
    assert!(d.command().arg("up").output().unwrap().status.success());
    let root = d.0.path().join("data");
    let config = root.join("local-model.json");
    let f = server::client::running_server(&root).unwrap();
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap();
    let url = format!("http://127.0.0.1:{}", f.port);
    let get = |route: &str| {
        let r = client
            .get(format!("{url}/{route}"))
            .bearer_auth(&f.token)
            .send()
            .unwrap();
        (
            r.status().as_u16(),
            r.json::<Value>().unwrap_or(Value::Null),
        )
    };
    let post = |route: &str, body: Value| {
        let r = client
            .post(format!("{url}/{route}"))
            .bearer_auth(&f.token)
            .json(&body)
            .send()
            .unwrap();
        (
            r.status().as_u16(),
            r.json::<Value>().unwrap_or(Value::Null),
        )
    };
    assert_eq!(get("local-model"), (200, json!({"state":"off"})));

    let running = model_list(&["test-local", "other-local"]);
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert_eq!(
        get(&format!("local-model/found?ports={running},{closed}")),
        (
            200,
            json!({"found":[{"port":running,"models":["test-local","other-local"]}]})
        ),
        "only the port that answers is listed, with its models"
    );
    assert_eq!(get("local-model/found?ports=0").0, 400);
    assert_eq!(get("local-model/found?ports=1,2,3,4,5,6,7,8,9").0, 400);
    assert_eq!(get("local-model/found").0, 400);

    let (status, on) = post(
        "local-model",
        json!({"model":"test-local","port":running,"allow_records":true}),
    );
    assert_eq!(status, 200, "{on}");
    let expected = json!({"state":"on","model":"test-local","port":running,"allow_records":true,"evaluate_voice":false});
    assert_eq!(on, expected);
    assert_eq!(get("local-model"), (200, expected.clone()));
    let written: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(
        written,
        json!({"model":"test-local","port":running,"allow_records":true,"evaluate_voice":false})
    );

    // The same rules as a file written by hand; a refusal leaves the file as it was.
    for refused in [
        json!({"model":"test-local","port":running,"evaluate_voice":true}),
        json!({"model":"  ","port":running}),
        json!({"model":"test-local","port":0}),
        json!({"model":"test-local","port":running,"url":"http://example.org"}),
    ] {
        let (status, why) = post("local-model", refused.clone());
        assert_eq!(status, 400, "{refused} gave {why}");
        assert!(why["error"].is_string(), "{why}");
    }
    assert_eq!(get("local-model"), (200, expected));

    fs::write(&config, "{\"model\":").unwrap();
    let (status, broken) = get("local-model");
    assert_eq!((status, &broken["state"]), (200, &json!("invalid")));
    assert!(
        broken["error"]
            .as_str()
            .unwrap()
            .contains("local-model.json")
    );

    assert_eq!(
        post("local-model/off", json!({})),
        (200, json!({"state":"off"}))
    );
    assert!(!config.exists());
    assert_eq!(get("local-model"), (200, json!({"state":"off"})));
}
