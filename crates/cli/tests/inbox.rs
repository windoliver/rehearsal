//! Package 6.2 end to end with the real `rehearsal` binary and its server: the ways into
//! the inbox (sentence 8), each item's receipt (7), your yes or discard (9), and
//! `rehearsal audio install` (4). Every file and text here is invented; nothing reaches
//! a model or the network.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use server::folder;

struct Folder {
    root: PathBuf,
}

impl Folder {
    fn new(name: &str) -> Folder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("cli")
            .join(format!("inbox-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        Folder { root }
    }

    fn run(&self, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(&self.root)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary runs");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn http(&self, method: &str, path: &str, body: Vec<u8>) -> (u16, Value) {
        let f = folder::read_server_file(&self.root).unwrap();
        let client = reqwest::blocking::Client::new();
        let url = format!("http://127.0.0.1:{}{path}", f.port);
        let request = match method {
            "GET" => client.get(url),
            _ => client.post(url).body(body),
        };
        let response = request
            .header("Authorization", format!("Bearer {}", f.token))
            .send()
            .unwrap();
        let status = response.status().as_u16();
        (status, response.json().unwrap_or(Value::Null))
    }

    fn items(&self) -> Vec<Value> {
        let (status, inbox) = self.http("GET", "/inbox", Vec::new());
        assert_eq!(status, 200, "{inbox}");
        inbox["items"].as_array().unwrap().clone()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = self.run(&["down"], "");
    }
}

fn ok(out: Output) -> String {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

const MBOX: &str = "From maya@example.org Mon Dec  8 10:00:00 2025\n\
From: Maya <maya@example.org>\n\
To: me@example.com\n\
Subject: Thursday\n\
Date: Mon, 08 Dec 2025 10:00:00 +0000\n\
Message-ID: <thursday-1@example.org>\n\
\n\
Can we meet on Thursday?\n";

#[test]
fn every_way_in_lands_in_the_inbox_with_a_receipt() {
    let f = Folder::new("ways");
    ok(f.run(&["up"], ""));

    // Pasted text: no model is set up to name its route, so it is held, not guessed.
    let said = ok(f.run(&["add", "Dan said the launch moves to March."], ""));
    assert!(said.contains("pasted text · text · unclassified"), "{said}");
    assert!(said.contains("until you confirm where it goes"), "{said}");

    // A file no importer is named for is recognised by its content.
    let odd = f.root.with_extension("from-maya.dat");
    fs::write(&odd, MBOX).unwrap();
    let said = ok(f.run(&["add", odd.to_str().unwrap()], ""));
    assert!(
        said.contains("from-maya.dat · mbox export · routed: record"),
        "{said}"
    );
    assert!(said.contains("1 records in mail"), "{said}");

    // Bytes no importer recognises are held as unclassified, and the command says how
    // to name an importer instead (2.1).
    let unknown = f.root.with_extension("export.bin");
    fs::write(&unknown, [0u8, 159, 146, 150, 7, 1, 2]).unwrap();
    let held = f.run(&["add", unknown.to_str().unwrap()], "");
    let said = String::from_utf8_lossy(&held.stdout);
    assert_eq!(held.status.code(), Some(2), "{said}");
    assert!(
        said.contains("unknown · unclassified · held: no importer recognises it"),
        "{said}"
    );
    assert!(String::from_utf8_lossy(&held.stderr).contains("--as <importer>"));

    // Text on standard input, and a file dropped on the Sources screen.
    ok(f.run(&["add", "-"], "Rates: tea 3, coffee 4."));
    let (status, dropped) = f.http(
        "POST",
        "/inbox/file?name=team%20guide.txt",
        b"How we run retros. Start with what went well.".to_vec(),
    );
    assert_eq!(status, 200, "{dropped}");
    assert_eq!(dropped["way"], "drop");
    assert_eq!(dropped["state"], "unclassified");

    let items = f.items();
    let ways: Vec<(&str, &str)> = items
        .iter()
        .map(|i| (i["way"].as_str().unwrap(), i["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        ways,
        [
            ("drop", "unclassified"),
            ("add", "unclassified"),
            ("add", "unclassified"),
            ("add", "filed"),
            ("add", "unclassified"),
        ]
    );
    assert!(items.iter().all(|i| i["receipt"].is_string()));

    // You place an item: a guide on the method route becomes draft method statements.
    let guide = dropped["id"].as_str().unwrap();
    let (status, filed) = f.http(
        "POST",
        &format!("/inbox/{guide}/confirm"),
        json!({"route": "method"}).to_string().into_bytes(),
    );
    assert_eq!(status, 200, "{filed}");
    assert_eq!(
        (
            filed["state"].as_str(),
            filed["route"].as_str(),
            filed["by"].as_str()
        ),
        (Some("filed"), Some("method"), Some("you"))
    );
    assert!(
        filed["stored"]
            .as_str()
            .unwrap()
            .starts_with("2 draft method statements"),
        "{filed}"
    );

    // Or discard it.
    let text = items[1]["id"].as_str().unwrap();
    let (status, gone) = f.http("POST", &format!("/inbox/{text}/discard"), Vec::new());
    assert_eq!(status, 200, "{gone}");
    assert_eq!(gone["state"], "discarded");
    let (status, again) = f.http("POST", &format!("/inbox/{text}/discard"), Vec::new());
    assert_eq!(status, 400, "{again}");
}

/// Serves `body` for every request, once per connection, and counts the requests.
fn mirror(body: &'static [u8]) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        let mut paths = Vec::new();
        listener.set_nonblocking(false).unwrap();
        for stream in listener.incoming().take(1) {
            let mut stream = stream.unwrap();
            let mut head = [0u8; 4096];
            let n = stream.read(&mut head).unwrap();
            let line = String::from_utf8_lossy(&head[..n])
                .lines()
                .next()
                .unwrap_or("")
                .to_owned();
            paths.push(line);
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        }
        paths
    });
    (address, served)
}

#[test]
fn audio_install_keeps_only_files_with_their_pinned_hash() {
    let f = Folder::new("audio");
    let (address, served) = mirror(b"not the weights");
    let out = f.run(&["audio", "install", "--from", &address], "");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("Fetching 3 files"), "{said}");
    assert!(said.contains("not the pinned ones"), "{said}");
    let paths = served.join().unwrap();
    assert_eq!(paths, ["GET /whisper-base.en/config.json HTTP/1.1"]);
    let dir = sources::files::audio::models_dir(&f.root);
    let kept: Vec<_> = fs::read_dir(dir.join("whisper-base.en"))
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert!(kept.is_empty(), "nothing was kept: {kept:?}");
}

/// Issue 337: a file that reads like a guide is offered to Methods, and one over the
/// limit is refused with the reason and the limit.
#[test]
fn a_guide_is_offered_to_methods_and_one_too_large_is_told_the_limit() {
    let f = Folder::new("guide");
    ok(f.run(&["up"], ""));
    let guide = f.root.with_extension("asking-well.html");
    let page: String = (1..=6)
        .map(|n| format!("<h2>Part {n}</h2><p>Name one date and one owner in request {n}.</p>"))
        .collect();
    fs::write(
        &guide,
        format!("<!doctype html><html><body><h1>Asking well</h1>{page}</body></html>"),
    )
    .unwrap();
    let out = f.run(&["add", guide.to_str().unwrap()], "");
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("method"), "{said}");
    assert!(
        said.contains("Confirm it there, and its points are drafted in Methods for your review."),
        "{said}"
    );
    let id = f.items()[0]["id"].as_str().unwrap().to_owned();
    let (status, filed) = f.http("POST", &format!("/inbox/{id}/confirm"), b"{}".to_vec());
    assert_eq!(status, 200, "{filed}");
    let listed = ok(f.run(&["methods", "list", "--json"], ""));
    assert!(listed.contains("Name one date and one owner"), "{listed}");

    let large = f.root.with_extension("large.html");
    let file = fs::File::create(&large).unwrap();
    file.set_len(intake::methods::LIMIT as u64 + 1).unwrap();
    let out = f.run(&["methods", "draft", large.to_str().unwrap()], "");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(said.contains("larger than 64 MB"), "{said}");
    for file in [guide, large] {
        fs::remove_file(file).unwrap();
    }
}
