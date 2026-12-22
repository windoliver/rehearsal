//! Issue #232 over real HTTP, on a server started in this process with a clock that moves
//! only when told: Maya's ask arrives in a replayed mailbox and raises a situation; the
//! Rehearse screen confirms a draft; the agent door reads it; and the message you sent,
//! read back from the next mailbox, carries out the draft's choice. No run calls a model,
//! and nothing here sends. Every name, address and text is invented.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ingest::Unwired;
use kernel::nouns::Time;
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use schedule::{Clock, JobContext, ManualClock};
use serde_json::{Value, json};
use server::{ServerFile, wire};
use store::Db;
use support::*;

const YOU: &str = "sam@example.invalid";
const MAYA: &str = "maya@example.invalid";
const SEND: &str = "people/person_send_now";
const DRAFT: &str = "Hi Maya,\n\nThe survey budget is 40 crates.";
const HOSTED: &str = "[endpoints]\ndefault = \"main\"\nwork = \"main\"\n";
const LOCAL: &str = "[endpoints]\ndefault = \"local\"\nwork = \"local\"\n";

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

/// A data folder with the people pack and its invented people, and no records.
fn people(name: &str) -> PathBuf {
    let root = folder(name);
    copy_dir(&pack(), &root.join("packs/people"));
    fs::write(root.join("settings.toml"), HOSTED).unwrap();
    let db = Db::open(&root).unwrap();
    let at = t("2026-03-01T00:00:00Z");
    for kind in wire::packs(&root).unwrap()[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack(), &[]).unwrap()).unwrap();
    for entity in fixtures.world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    root
}

fn serve(root: &Path, clock: &Arc<ManualClock>) -> server::Running {
    start(options(root, clock).routes(vec![
        server::core_routes(),
        server::ingest_routes::routes::<Unwired>(),
        server::situations::routes::<Unwired>(),
        server::confirmed_draft::routes(),
    ]))
}

/// The scheduled situations pass, once, as the scheduler runs it.
fn tick(root: &Path, now: Time) {
    let db = Db::open(root).unwrap();
    let pass = server::situations::jobs().jobs.remove(0);
    (pass.run)(&JobContext::new(&db, now)).unwrap();
}

/// One message of a mailbox.
fn mail(
    n: usize,
    date: &str,
    from: &str,
    to: &str,
    replies_to: Option<usize>,
    body: &str,
) -> String {
    let thread = replies_to
        .map(|n| format!("In-Reply-To: <{n}@example.invalid>\nReferences: <{n}@example.invalid>\n"))
        .unwrap_or_default();
    format!(
        "From x@example.invalid Mon Mar 30 09:00:00 2026\n\
         Message-ID: <{n}@example.invalid>\n\
         Date: {date}\n\
         From: {from}\n\
         To: {to}\n\
         {thread}Subject: Survey budget\n\
         Content-Type: text/plain; charset=utf-8\n\
         \n\
         {body}\n\
         \n"
    )
}

fn import(file: &ServerFile, name: &str, messages: &[String]) {
    let dir = scratch(name);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("mail.mbox");
    fs::write(&path, messages.concat()).unwrap();
    let body =
        json!({ "path": path, "format": "mbox", "source": "mail", "me": [YOU], "account": YOU });
    let (code, reply) = send_json(file, "POST", "/add", &body);
    assert_eq!(code, 200, "{reply}");
}

/// A request as the page sends it: a browser's cookie and origin, and no token header.
fn page(file: &ServerFile, path: &str, body: &Value) -> (u16, Value) {
    let here = format!("127.0.0.1:{}", file.port);
    let headers = [
        ("Host", here.clone()),
        ("Origin", format!("http://{here}")),
        ("Cookie", format!("rehearsal-{}={}", file.port, file.token)),
        ("Content-Type", "application/json".into()),
    ];
    let line = format!("POST {path}");
    let (code, _, reply) = exchange(file.port, &line, &headers, body.to_string().as_bytes());
    (code, serde_json::from_slice(&reply).unwrap())
}

fn read(file: &ServerFile, path: &str) -> (u16, Value) {
    let (code, body) = get(file, path);
    (code, serde_json::from_str(&body).unwrap())
}

/// The mailbox holding Maya's ask, and a later message that shows it was read past the
/// ask's window.
fn mailbox() -> [String; 2] {
    let ask = "Sam, can you send me the survey budget by Thursday? I need it for the review.";
    [
        mail(1, "Mon, 30 Mar 2026 09:00:00 +0000", MAYA, YOU, None, ask),
        mail(
            2,
            "Wed, 1 Apr 2026 09:30:00 +0000",
            "dan@example.invalid",
            YOU,
            None,
            "The room is booked.",
        ),
    ]
}

/// The one situation in the folder, about Maya.
fn raised(file: &ServerFile) -> String {
    let (_, all) = read(file, "/situations");
    let sit = &all["situations"][0]["situation"];
    assert_eq!(sit["subject"], "maya", "{all}");
    sit["id"].as_str().unwrap().to_owned()
}

#[test]
fn you_confirm_on_the_page_your_agent_reads_it_and_the_sent_message_is_matched() {
    let root = people("confirmed-draft");
    let clock = clock();
    clock.set(t("2026-04-01T10:00:00Z"));
    let running = serve(&root, &clock);
    let file = running.info().clone();
    let [ask, later] = mailbox();
    import(&file, "confirmed-draft-mail", &[ask.clone(), later.clone()]);
    tick(&root, clock.now());
    let id = raised(&file);
    let which = json!({ "situation": id, "choice": SEND });
    let words = json!({ "situation": id, "choice": SEND, "text": DRAFT });
    let door = format!("/rehearse/confirmed/{id}");

    // With none confirmed the agent door says so, and gives the page.
    let (code, none) = read(&file, &door);
    assert_eq!(code, 200, "{none}");
    assert!(none["draft"].is_null(), "{none}");
    let link = format!("http://127.0.0.1:{}/s/{id}", file.port);
    assert_eq!(none["page"], link.as_str(), "{none}");

    // Sentences 1 and 3: the token alone, as a command or an agent calls, confirms and
    // withdraws nothing.
    for (path, body) in [
        ("/rehearse/goes", &which),
        ("/rehearse/confirm", &words),
        ("/rehearse/withdraw", &json!({ "situation": id })),
    ] {
        let (code, refused) = send_json(&file, "POST", path, body);
        assert_eq!(code, 403, "{path}: {refused}");
    }
    assert!(read(&file, &door).1["draft"].is_null());

    // The page sees where it goes, and confirms the exact words.
    let (code, shown) = page(&file, "/rehearse/goes", &which);
    assert_eq!(code, 200, "{shown}");
    assert_eq!(shown["goes"]["recipient"], MAYA, "{shown}");
    assert_eq!(shown["goes"]["about"], "Survey budget", "{shown}");
    assert_eq!(shown["called"], "send them the message now", "{shown}");
    assert_eq!(
        (&shown["draft"], &shown["by_hand"]),
        (&Value::Null, &json!(false)),
        "{shown}"
    );
    let mut left = words.clone();
    left["text"] = json!("It comes on [date].");
    let (code, refused) = page(&file, "/rehearse/confirm", &left);
    assert_eq!(code, 409, "{refused}");
    let (code, confirmed) = page(&file, "/rehearse/confirm", &words);
    assert_eq!(code, 200, "{confirmed}");

    // The agent door gives what was confirmed, and nothing more.
    let (_, given) = read(&file, &door);
    assert_eq!(given, json!({ "draft": confirmed }));
    let mut keys: Vec<&String> = confirmed.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "channel",
            "choice",
            "confirmed_at",
            "deadline",
            "recipient",
            "situation",
            "text",
            "thread"
        ]
    );
    assert_eq!(confirmed["text"], DRAFT);
    assert_eq!(confirmed["channel"], "mail");

    // For a folder limited to a local model, the link alone.
    fs::write(root.join("settings.toml"), LOCAL).unwrap();
    assert_eq!(
        read(&file, &door).1,
        json!({ "local_only": true, "link": link })
    );
    assert_eq!(page(&file, "/rehearse/goes", &which).1["by_hand"], true);
    fs::write(root.join("settings.toml"), HOSTED).unwrap();

    // Editing withdraws, and confirming again stands.
    let (code, _) = page(&file, "/rehearse/withdraw", &json!({ "situation": id }));
    assert_eq!(code, 200);
    assert!(read(&file, &door).1["draft"].is_null());
    assert_eq!(page(&file, "/rehearse/confirm", &words).0, 200);

    // Sentence 4: your message, read back from the source in that thread, takes the
    // choice. No model is wired to sort it.
    clock.set(t("2026-04-01T12:00:00Z"));
    let sent = mail(
        3,
        "Wed, 1 Apr 2026 11:00:00 +0000",
        YOU,
        MAYA,
        Some(1),
        &format!("{DRAFT}\n\nSam\n\nOn Mon, 30 Mar 2026, Maya wrote:\n> can you send me"),
    );
    import(&file, "confirmed-draft-mail", &[ask, later, sent]);
    tick(&root, clock.now());
    let (_, card) = read(&file, &format!("/situations/{id}"));
    let taken = &card["situation"]["taken"];
    assert_eq!(
        (&taken["choice"], &taken["by"]),
        (&json!(SEND), &json!("message")),
        "{card}"
    );
    assert!(read(&file, &door).1["draft"].is_null());
    running.stop();
}

/// Forgetting the person, and purging the message a draft answers, each take the words you
/// confirmed with them.
#[test]
fn erasing_the_person_or_the_message_takes_the_confirmed_words() {
    use privacy::erase::{Subject, erase};
    for (name, person) in [("confirmed-forget", true), ("confirmed-purge", false)] {
        let root = people(name);
        let clock = clock();
        clock.set(t("2026-04-01T10:00:00Z"));
        let running = serve(&root, &clock);
        let file = running.info().clone();
        import(&file, name, &mailbox());
        tick(&root, clock.now());
        let id = raised(&file);
        let words = json!({ "situation": id, "choice": SEND, "text": DRAFT });
        let (code, confirmed) = page(&file, "/rehearse/confirm", &words);
        assert_eq!(code, 200, "{confirmed}");
        running.stop();

        let db = Db::open(&root).unwrap();
        let kept = || -> i64 {
            db.read_sql(|c| {
                c.query_row(
                    "SELECT count(*) FROM advisor_drafts WHERE instr(text, 'crates')",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap()
        };
        assert_eq!(kept(), 1);
        let subject = if person {
            Subject::Person(vec!["maya".into()])
        } else {
            Subject::Records(privacy::erase::records_of_source(&db, "mail", None).unwrap())
        };
        erase(&db, &subject, clock.now()).unwrap();
        assert_eq!(kept(), 0, "{name}");
    }
}
