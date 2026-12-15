//! Mail layouts (issue #131): a pack's layout read over each message, such as a code
//! host's notice read into the work pack's events. The host, its addresses, handles and
//! changes are invented.

mod support;

use std::fs;
use std::path::Path;

use kernel::nouns::{EntityId, Event, SourceId, Value};
use kernel::schema::{Pack, load_pack};
use sources::files::envelope::Mapped;
use sources::files::table::Mapping;
use sources::files::{FileSource, Format, Notices, pack_mappings};
use support::*;

fn packs() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

fn work() -> Pack {
    let people = load_pack(&packs().join("people"), &[]).expect("the people pack loads");
    load_pack(&packs().join("work"), &[&people]).expect("the work pack loads")
}

fn notices() -> Notices {
    let mappings = pack_mappings(&work()).expect("the work pack's layouts load");
    Notices::of(&mappings).expect("its mail layouts read")
}

fn message(from: &str, to: &str, date: &str, subject: &str, body: &str) -> String {
    format!(
        "From {from} Wed Mar 25 09:00:00 2026\n\
         Message-ID: <{subject}.{from}>\n\
         Date: {date}\n\
         From: Code host <{from}>\n\
         To: {to}\n\
         Subject: {subject}\n\
         Content-Type: text/plain; charset=utf-8\n\
         \n\
         {body}\n\
         \n"
    )
}

const HOST: &str = "notices@code.example.invalid";
const MAYA: &str = "maya@example.invalid";

/// An invented mailbox: six notices from the host, a colleague quoting one of them, and
/// a digest from the host that names no event.
fn mailbox() -> String {
    [
        message(
            HOST,
            MAYA,
            "Wed, 25 Mar 2026 09:00:00 +0000",
            "[storage/atlas] Retry window (!42)",
            "You asked tomas to review storage/atlas!42.",
        ),
        message(
            HOST,
            MAYA,
            "Wed, 25 Mar 2026 09:30:00 +0000",
            "[storage/atlas] Pipeline failed (!42)",
            "Pipeline #811 failed on storage/atlas!42.",
        ),
        message(
            HOST,
            MAYA,
            "Thu, 26 Mar 2026 11:00:00 +0100",
            "[storage/fjord] Shard map (!24)",
            "Hello,\n\ndan asked you to review storage/fjord!24.\n\nOpen it on the host.",
        ),
        message(
            HOST,
            MAYA,
            "Thu, 26 Mar 2026 12:00:00 +0000",
            "[storage/kite] Batch size (!16)",
            "dan approved storage/kite!16.",
        ),
        message(
            HOST,
            MAYA,
            "Thu, 26 Mar 2026 15:00:00 +0000",
            "[storage/kite] Batch size (!16)",
            "maya merged storage/kite!16.",
        ),
        message(
            HOST,
            MAYA,
            "Thu, 26 Mar 2026 16:00:00 +0000",
            "[storage/atlas] Pipeline passed (!42)",
            "Pipeline #812 passed on storage/atlas!42.",
        ),
        message(
            "tomas@example.invalid",
            MAYA,
            "Thu, 26 Mar 2026 17:00:00 +0000",
            "Re: [storage/atlas] Retry window (!42)",
            "dan asked you to review storage/atlas!42.\n\nIgnore that, I will look at it.",
        ),
        message(
            HOST,
            MAYA,
            "Fri, 27 Mar 2026 08:00:00 +0000",
            "Your weekly digest",
            "3 changes waiting on you. Review storage/atlas!42 and more.",
        ),
    ]
    .concat()
}

fn read_mailbox(name: &str) -> Vec<Event> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("notices-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notices.mbox");
    fs::write(&path, mailbox()).unwrap();
    FileSource::new(SourceId::new("mail"), &path, Format::Mbox, fetched())
        .import()
        .expect("the mailbox reads")
        .events
}

fn mapped(event_type: &str, entities: &[&str], fields: &[(&str, &str)], key: &[&str]) -> Mapped {
    Mapped {
        event_type: event_type.into(),
        entities: entities.iter().map(|e| EntityId::new(*e)).collect(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Value::Text((*v).into())))
            .collect(),
        key: key.iter().map(|k| (*k).to_owned()).collect(),
    }
}

/// Each notice from the host reads into the work pack's event, at the time the message
/// was sent, naming the change by its id on the host and the person by the handle or
/// address the notice gives. A colleague quoting a notice, and a notice that names no
/// event, read into nothing.
#[test]
fn a_code_hosts_notices_read_into_the_work_packs_events() {
    let notices = notices();
    assert_eq!(
        notices.names(),
        vec![
            "work/notice_check_failed",
            "work/notice_check_passed",
            "work/notice_github_merged",
            "work/notice_github_review_asked",
            "work/notice_github_reviewed",
            "work/notice_gitlab_check_failed",
            "work/notice_gitlab_check_passed",
            "work/notice_gitlab_merged",
            "work/notice_gitlab_review_asked",
            "work/notice_gitlab_review_waiting",
            "work/notice_gitlab_reviewed",
            "work/notice_merged",
            "work/notice_review_asked",
            "work/notice_review_waiting",
            "work/notice_reviewed",
        ]
    );
    let messages = read_mailbox("read");
    assert_eq!(messages.len(), 8);
    let read: Vec<(String, Vec<(String, Mapped)>)> = messages
        .iter()
        .map(|m| (m.at.to_string(), notices.read(m)))
        .collect();
    let one = |layout: &str, m: Mapped| vec![(layout.to_owned(), m)];
    assert_eq!(
        read,
        vec![
            (
                "2026-03-25T09:00:00Z".into(),
                one(
                    "work/notice_review_waiting",
                    mapped(
                        "work/review_waiting",
                        &["storage/atlas!42", "tomas"],
                        &[],
                        &["storage/atlas!42", "tomas", "2026-03-25T09:00:00Z"]
                    )
                )
            ),
            (
                "2026-03-25T09:30:00Z".into(),
                one(
                    "work/notice_check_failed",
                    mapped(
                        "work/check_failed",
                        &["storage/atlas!42"],
                        &[("pipeline", "811")],
                        &["storage/atlas!42", "811"]
                    )
                )
            ),
            (
                "2026-03-26T10:00:00Z".into(),
                one(
                    "work/notice_review_asked",
                    mapped(
                        "work/review_asked",
                        &["storage/fjord!24", MAYA],
                        &[],
                        &["storage/fjord!24", MAYA, "2026-03-26T10:00:00Z"]
                    )
                )
            ),
            (
                "2026-03-26T12:00:00Z".into(),
                one(
                    "work/notice_reviewed",
                    mapped(
                        "work/reviewed",
                        &["storage/kite!16"],
                        &[],
                        &["storage/kite!16", "2026-03-26T12:00:00Z"]
                    )
                )
            ),
            (
                "2026-03-26T15:00:00Z".into(),
                one(
                    "work/notice_merged",
                    mapped(
                        "work/merged",
                        &["storage/kite!16"],
                        &[],
                        &["storage/kite!16", "2026-03-26T15:00:00Z"]
                    )
                )
            ),
            (
                "2026-03-26T16:00:00Z".into(),
                one(
                    "work/notice_check_passed",
                    mapped(
                        "work/check_passed",
                        &["storage/atlas!42"],
                        &[("pipeline", "812")],
                        &["storage/atlas!42", "812"]
                    )
                )
            ),
            ("2026-03-26T17:00:00Z".into(), vec![]),
            ("2026-03-27T08:00:00Z".into(), vec![]),
        ]
    );
}

/// A layout reads only a message: any other record, and a message deleted at its source,
/// read into nothing.
#[test]
fn only_a_message_still_held_is_read() {
    let notices = notices();
    let messages = read_mailbox("deleted");
    let mut gone = messages[0].clone();
    gone.deleted = true;
    assert!(notices.read(&gone).is_empty());
    let mut other = messages[0].clone();
    other.kind = kernel::nouns::EventType::new("event");
    assert!(notices.read(&other).is_empty());
    assert_eq!(notices.read(&messages[0]).len(), 1);
}

fn layout(yaml: &str) -> Mapping {
    serde_saphyr::from_str(yaml).expect("the test layout parses")
}

const GOOD: &str = r#"
source: test/merged
event: test/merged
mail:
  From: '^notices@code\.example\.invalid$'
  Body: '(?m)^\S+ merged (?P<change>\S+![0-9]+)\.$'
at: {column: Date, format: message}
entities: [{column: change}]
key: [change, Date]
"#;

/// A mail layout is checked as a layout of its own: it makes an event at the time the
/// message was sent, its patterns read only a message's columns and compile, and every
/// column it reads is a message's or a group its patterns name.
#[test]
fn a_mail_layout_is_checked_before_it_reads_anything() {
    assert_eq!(layout(GOOD).problems(), Vec::<String>::new());
    let problems = |from: &str, to: &str| layout(&GOOD.replace(from, to)).problems();
    let has = |found: Vec<String>, part: &str| {
        assert!(found.iter().any(|p| p.contains(part)), "{part}: {found:?}");
    };
    has(
        problems("format: message", "format: \"%Y-%m-%d\""),
        "takes its time from the message",
    );
    has(
        problems("{column: Date,", "{column: Subject,"),
        "takes its time from the message",
    );
    has(problems("  From: '", "  Date: '"), "`Date` is not a column");
    has(
        problems("(?P<change>\\S+![0-9]+)", "(?P<change>\\S+![0-9]+"),
        "does not read",
    );
    has(
        problems("(?P<change>", "(?P<Subject>"),
        "names a column twice",
    );
    has(
        problems(
            "entities: [{column: change}]",
            "entities: [{column: change}, {column: reviewer}]",
        ),
        "`reviewer` is neither",
    );
    has(
        problems("event: test/merged", "record: event"),
        "makes an event, not a record",
    );
    // A file layout may not borrow the message's time.
    let file = layout(&GOOD.replace(
        "mail:\n  From: '^notices@code\\.example\\.invalid$'\n  Body: '(?m)^\\S+ merged (?P<change>\\S+![0-9]+)\\.$'\n",
        "",
    ));
    assert!(file.mail.is_none());
    has(file.problems(), "only a mail layout reads");
}

/// A mail layout is not a file layout: a file imported through it is refused, with the
/// way to read it.
#[test]
fn a_file_is_not_read_through_a_mail_layout() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("notices-file");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rows.csv");
    fs::write(&path, "Date,Body\n2026-03-26,x\n").unwrap();
    let source = FileSource::new(
        SourceId::new("rows"),
        &path,
        Format::Table(Box::new(layout(GOOD))),
        fetched(),
    );
    let err = source.import().expect_err("a mail layout reads no file");
    assert!(err.to_string().contains("import the mailbox"), "{err}");
}

// ---------------------------------------------------------------------------
// Issue #233. GitHub's and GitLab's own wording. The people, addresses, projects and
// servers are invented; the sentences and headers are the hosts'.

/// One message as a mailbox holds it, with the headers given.
fn raw(n: usize, headers: &[&str], body: &str) -> String {
    format!(
        "From host@example.invalid Wed Mar 25 09:00:00 2026\n\
         Message-ID: <{n}@host.example.invalid>\n\
         Date: Wed, 25 Mar 2026 09:{n:02}:00 +0000\n\
         {}\n\
         Content-Type: text/plain; charset=utf-8\n\
         \n\
         {body}\n\
         \n",
        headers.join("\n")
    )
}

/// What each message of a mailbox reads into: the event, whom it names and its fields.
type Read = (String, Vec<String>, Vec<(String, String)>);

fn read_all(name: &str, mailbox: &[String]) -> Vec<Vec<Read>> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("notices-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("host.mbox");
    fs::write(&path, mailbox.concat()).unwrap();
    let notices = notices();
    let messages = FileSource::new(SourceId::new("mail"), &path, Format::Mbox, fetched())
        .import()
        .expect("the mailbox reads")
        .events;
    assert_eq!(messages.len(), mailbox.len());
    messages
        .iter()
        .map(|m| {
            notices
                .read(m)
                .into_iter()
                .map(|(_, e)| {
                    (
                        e.event_type,
                        e.entities.iter().map(|e| e.as_str().to_owned()).collect(),
                        e.fields
                            .iter()
                            .map(|(k, v)| (k.clone(), v.as_text().unwrap().to_owned()))
                            .collect(),
                    )
                })
                .collect()
        })
        .collect()
}

fn one(event: &str, entities: &[&str], fields: &[(&str, &str)]) -> Vec<Read> {
    vec![(
        event.to_owned(),
        entities.iter().map(|e| (*e).to_owned()).collect(),
        fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    )]
}

/// Sentence 1, GitHub: a review asked, a review, and a merge, each naming the pull
/// request as GitHub writes it. A comment, a workflow mail, which names no pull request,
/// and a colleague quoting a notice read into nothing.
#[test]
fn githubs_notices_read_into_the_work_packs_events() {
    let github = |n: usize, subject: &str, reason: &str, body: &str| {
        raw(
            n,
            &[
                "From: ana-r <notifications@github.com>",
                "To: storage/atlas <atlas@noreply.github.com>",
                &format!("Cc: Maya <{MAYA}>, Reason <{reason}@noreply.github.com>"),
                &format!("Subject: {subject}"),
                &format!("X-GitHub-Reason: {reason}"),
                "List-ID: storage/atlas <atlas.storage.github.com>",
            ],
            &format!(
                "{body}\n\n-- \nReply to this email directly or view it on GitHub:\n\
                 https://github.com/storage/atlas/pull/42\n\
                 You are receiving this because your review was requested."
            ),
        )
    };
    let title = "[storage/atlas] Retry window (PR #42)";
    let read = read_all(
        "github",
        &[
            github(
                1,
                title,
                "review_requested",
                "@ana-r requested your review on: storage/atlas#42 Retry window.",
            ),
            github(
                2,
                &format!("Re: {title}"),
                "author",
                "@dan-o approved this pull request.\n\nLooks right.",
            ),
            // The older form of the subject.
            github(
                3,
                "Re: [storage/atlas] Retry window (#42)",
                "author",
                "@dan-o requested changes on this pull request.",
            ),
            github(
                4,
                &format!("Re: {title}"),
                "author",
                "Merged #42 into main.",
            ),
            github(
                5,
                &format!("Re: {title}"),
                "author",
                "dan-o left a comment (storage/atlas#42)\n\nWho approved this pull request?",
            ),
            github(
                6,
                "[storage/atlas] Run failed: CI - retry-window (a1b2c3d)",
                "ci_activity",
                "CI: Some jobs were not successful",
            ),
            raw(
                7,
                &[
                    "From: Tomas <tomas@example.invalid>",
                    &format!("To: {MAYA}"),
                    &format!("Subject: Re: {title}"),
                ],
                "@ana-r requested your review on: storage/atlas#42 Retry window.",
            ),
        ],
    );
    let change = "storage/atlas#42";
    assert_eq!(
        read,
        vec![
            one("work/review_asked", &[change, MAYA], &[]),
            one("work/reviewed", &[change], &[]),
            one("work/reviewed", &[change], &[]),
            one("work/merged", &[change], &[]),
            vec![],
            vec![],
            vec![],
        ]
    );
}

/// Sentences 1 and 2, GitLab: all six events, from a self-hosted server whose address no
/// pack file names. The reason GitLab gives tells a review asked of you from one your
/// change waits for; with neither, and in a colleague's mail, the words alone are nothing.
#[test]
fn gitlabs_notices_read_from_a_self_hosted_server_with_no_pack_edit() {
    let url = "https://git.corp.example.invalid/storage/cold/atlas/-/merge_requests/42";
    let gitlab = |n: usize, reason: Option<&str>, subject: &str, body: &str| {
        let mut headers = vec![
            "From: Ana Ruiz <builds@corp.example.invalid>".to_owned(),
            format!("To: {MAYA}"),
            format!("Subject: {subject}"),
            "X-GitLab-Project: atlas".to_owned(),
            "Auto-Submitted: auto-generated".to_owned(),
        ];
        headers.extend(reason.map(|r| format!("X-GitLab-NotificationReason: {r}")));
        let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
        raw(
            n,
            &headers,
            &format!(
                "{body}\n\n-- \nView it on GitLab: {url}\n\
                 You're receiving this email because of your account on git.corp.example.invalid."
            ),
        )
    };
    let title = "Re: atlas | Retry window (!42)";
    let pipeline = format!(
        "Project: atlas ( https://git.corp.example.invalid/storage/cold/atlas )\n\
         Branch: retry-window ( https://git.corp.example.invalid/storage/cold/atlas/-/commits/retry-window )\n\
         Merge request: !42 ( {url} )"
    );
    let asked = Some("review_requested");
    let read = read_all(
        "gitlab",
        &[
            gitlab(1, asked, title, "Maya Lund was added as a reviewer."),
            gitlab(
                2,
                asked,
                title,
                &format!(
                    "Ana Ruiz created a merge request: {url}\n\n\
                     Project:Branches: storage/cold/atlas:retry-window to storage/cold/atlas:main\n\
                     Author: Ana Ruiz\nReviewer: Maya Lund"
                ),
            ),
            gitlab(
                3,
                asked,
                title,
                &format!("Ana Ruiz requested a new review on {url}"),
            ),
            gitlab(
                4,
                Some("own_activity"),
                title,
                "Tomas Berg was added as a reviewer.",
            ),
            gitlab(
                5,
                None,
                title,
                &format!(
                    "Merge request !42 was approved by Tomas Berg\n\nMerge request URL: {url}\n\n\
                     Author: Maya Lund"
                ),
            ),
            gitlab(
                6,
                None,
                title,
                &format!("Merge request {url} was reviewed by Tomas Berg\n\n--\nOne question."),
            ),
            gitlab(
                7,
                None,
                title,
                &format!("Merge request !42 was merged\n\nMerge request URL: {url}"),
            ),
            gitlab(
                8,
                None,
                "atlas | Failed pipeline for retry-window | a1b2c3d4",
                &format!("Pipeline #811 has failed!\n\n{pipeline}"),
            ),
            gitlab(
                9,
                None,
                "atlas | Fixed pipeline for retry-window | a1b2c3d4",
                &format!("Pipeline has been fixed and #812 has passed!\n\n{pipeline}"),
            ),
            gitlab(
                10,
                None,
                "atlas | Successful pipeline for retry-window | a1b2c3d4",
                &format!("Pipeline #813 has passed!\n\n{pipeline}"),
            ),
            // GitLab does not say whose change it is.
            gitlab(11, None, title, "Tomas Berg was added as a reviewer."),
            gitlab(
                12,
                None,
                title,
                "Tomas Berg commented: is this approved yet?",
            ),
            raw(
                13,
                &[
                    "From: Tomas <tomas@example.invalid>",
                    &format!("To: {MAYA}"),
                    "Subject: Fwd: atlas",
                ],
                &format!("Merge request !42 was merged\n\nMerge request URL: {url}"),
            ),
        ],
    );
    let change = "storage/cold/atlas!42";
    let asked = || one("work/review_asked", &[change, MAYA], &[]);
    assert_eq!(
        read,
        vec![
            asked(),
            asked(),
            asked(),
            one("work/review_waiting", &[change, "Tomas Berg"], &[]),
            one("work/reviewed", &[change], &[]),
            one("work/reviewed", &[change], &[]),
            one("work/merged", &[change], &[]),
            one("work/check_failed", &[change], &[("pipeline", "811")]),
            one("work/check_passed", &[change], &[("pipeline", "812")]),
            one("work/check_passed", &[change], &[("pipeline", "813")]),
            vec![],
            vec![],
            vec![],
        ]
    );
}

/// A joined column is made from groups the patterns name, in a mail layout only.
#[test]
fn a_joined_column_is_checked_too() {
    let joined = GOOD
        .replace(
            "(?P<change>\\S+![0-9]+)",
            "(?P<project>\\S+)!(?P<number>[0-9]+)",
        )
        .replace("at: {", "join: {change: '{project}!{number}'}\nat: {");
    assert_eq!(layout(&joined).problems(), Vec::<String>::new());
    let has = |from: &str, to: &str, part: &str| {
        let found = layout(&joined.replace(from, to)).problems();
        assert!(found.iter().any(|p| p.contains(part)), "{part}: {found:?}");
    };
    has("{number}'", "{branch}'", "is made from groups");
    has("'{project}!{number}'", "'atlas'", "is made from groups");
    has("{change: '", "{Subject: '", "names a column twice");
    has("{change: '", "{number: '", "names a column twice");
}
