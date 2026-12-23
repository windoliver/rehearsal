//! Shared by the server crate's tests: fresh data folders, servers started in this
//! process, and raw HTTP so a test can send any header. None of this is crate code.
#![allow(dead_code)]

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use kernel::nouns::Time;
use schedule::{JobModule, ManualClock};
use server::{Bind, Options, RouteModule, Running, ServerFile};
use store::Db;

pub const VERSION: &str = "0.1.0-test";

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("server")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder holding an empty database, copied from one made once per test binary.
pub fn folder(name: &str) -> PathBuf {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        let root = scratch("template");
        drop(Db::create(&root).expect("a template data folder"));
        root
    });
    let root = scratch(name);
    fs::create_dir_all(&root).unwrap();
    fs::copy(
        template.join(store::folder::DB_FILE),
        root.join(store::folder::DB_FILE),
    )
    .unwrap();
    root
}

/// Options for a server in this process: no scheduled jobs unless given, a clock that
/// moves only when told, and a short tick.
pub fn options(root: &Path, clock: &Arc<ManualClock>) -> Options {
    Options::new(root, VERSION)
        .clock(clock.clone())
        .tick(Duration::from_millis(20))
}

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(t("2026-12-01T09:00:00Z")))
}

/// Bind and publish, or fail the test.
pub fn start(options: Options) -> Running {
    match server::bind(options).expect("the server starts") {
        Bind::Bound(bound) => bound.publish().expect("the server publishes"),
        Bind::Held => panic!("the folder lock is held"),
    }
}

pub fn start_with(root: &Path, routes: Vec<RouteModule>, jobs: Vec<JobModule>) -> Running {
    let mut routes_all = vec![server::core_routes()];
    routes_all.extend(routes);
    start(options(root, &clock()).routes(routes_all).jobs(jobs))
}

/// One HTTP request with exactly these headers. Returns the status and the body.
pub fn raw(port: u16, request_line: &str, headers: &[(&str, String)]) -> (u16, String) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut text = format!("{request_line} HTTP/1.1\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("Content-Length: 0\r\nConnection: close\r\n\r\n");
    stream.write_all(text.as_bytes()).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let reply = String::from_utf8_lossy(&reply).into_owned();
    let status = reply
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {reply:?}"));
    let body = reply
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_owned())
        .unwrap_or_default();
    (status, body)
}

/// The headers a well-behaved local client sends.
pub fn good(file: &ServerFile) -> Vec<(&'static str, String)> {
    vec![
        ("Host", format!("127.0.0.1:{}", file.port)),
        ("Authorization", format!("Bearer {}", file.token)),
    ]
}

pub fn get(file: &ServerFile, path: &str) -> (u16, String) {
    raw(file.port, &format!("GET {path}"), &good(file))
}

/// The server's status, as JSON.
pub fn status(file: &ServerFile) -> serde_json::Value {
    let (code, body) = get(file, "/status");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

/// Wait until `ok` holds, or fail after five seconds.
pub fn eventually(what: &str, ok: impl FnMut() -> bool) {
    within(Duration::from_secs(5), what, ok);
}

/// Wait until `ok` holds, or fail after `limit`: for work that takes long beside other
/// tests, where how long is not what the test is about.
pub fn within(limit: Duration, what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// One HTTP request with these headers and body, sent in one write. Returns the status,
/// the reply's head and its body as bytes, de-chunked. Body bytes the server has not read
/// when it closes make it reset the connection, and the reset can lose its reply.
pub fn exchange(
    port: u16,
    request_line: &str,
    headers: &[(&str, String)],
    body: &[u8],
) -> (u16, String, Vec<u8>) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let mut text = format!("{request_line} HTTP/1.1\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    let mut request = text.into_bytes();
    request.extend_from_slice(body);
    stream.write_all(&request).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let split = reply
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a reply head");
    let head = String::from_utf8_lossy(&reply[..split]).into_owned();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    let mut body = reply[split + 4..].to_vec();
    if header(&head, "transfer-encoding").is_some_and(|v| v.contains("chunked")) {
        let mut out = Vec::new();
        let mut rest = &body[..];
        loop {
            let end = rest.windows(2).position(|w| w == b"\r\n").unwrap();
            let size = usize::from_str_radix(std::str::from_utf8(&rest[..end]).unwrap().trim(), 16)
                .unwrap();
            rest = &rest[end + 2..];
            if size == 0 {
                break;
            }
            out.extend_from_slice(&rest[..size]);
            rest = &rest[size + 2..];
        }
        body = out;
    }
    (status, head, body)
}

/// A header's value in a reply head, by name in any case.
pub fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.split("\r\n").skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// One request with a JSON body, or none for `null`, and the token. Returns the status and
/// the reply's JSON.
pub fn send_json(
    file: &ServerFile,
    method: &str,
    path: &str,
    body: &serde_json::Value,
) -> (u16, serde_json::Value) {
    let mut headers = good(file);
    headers.push(("Content-Type", "application/json".into()));
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let (status, _, reply) = exchange(
        file.port,
        &format!("{method} {path}"),
        &headers,
        body.as_bytes(),
    );
    (
        status,
        serde_json::from_slice(&reply).unwrap_or(serde_json::Value::Null),
    )
}
