//! What each importer reads from its fixture (item 1), the envelope every record is in
//! (item 2), content keys (item 3), cursors and watermarks (item 4), decimal amounts
//! (item 5) and column mappings (item 6).

mod support;

use std::fs;

use kernel::api::{Source, observe};
use kernel::nouns::{Event, SourceId, Time, Value};
use serde_json::json;
use sha2::{Digest, Sha256};
use sources::files::{FileSource, Format, Mapping, Options, envelope, pack_mappings, start};
use support::*;

fn keys(events: &[Event]) -> Vec<serde_json::Value> {
    events
        .iter()
        .map(|e| serde_json::from_str(e.content_key.as_deref().unwrap()).unwrap())
        .collect()
}

fn boolean(e: &Event, field: &str) -> bool {
    match e.fields.get(field) {
        Some(Value::Bool(b)) => *b,
        other => panic!("field {field} is {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Item 1: each importer

#[test]
fn mbox_reads_senders_recipients_times_and_decoded_bodies() {
    let es = events("mbox");
    assert_eq!(es.len(), 3);
    let m1 = with(&es, "subject", "Pump schedule");
    assert_eq!(m1.kind.as_str(), "message");
    assert_eq!(m1.at, t("2026-12-08T10:43:12Z"));
    assert_eq!(text(m1, "sender_id"), "ada@example.org");
    assert_eq!(text(m1, "sender_name"), "Ada Quill");
    assert_eq!(
        json(m1, "recipients"),
        json!({"to": ["sam@example.com"], "cc": ["ben@example.net"]})
    );
    let body = text(m1, "body_text");
    assert!(body.contains("30 litres \u{2014} we have time."), "{body}");
    assert!(
        body.contains("\nFrom what I saw"),
        "an escaped >From line is unquoted: {body}"
    );
    assert!(!boolean(m1, "is_from_self"));
    assert_eq!(text(m1, "thread_id"), "<m1.ada@example.org>");

    let m2 = with(&es, "subject", "Re: Pump schedule");
    assert_eq!(m2.at, t("2026-12-08T11:02:40Z"), "12:02:40 +0100");
    assert!(boolean(m2, "is_from_self"));
    assert_eq!(
        text(m2, "thread_id"),
        "<m1.ada@example.org>",
        "a reply joins the thread it refers to"
    );

    let m3 = with(&es, "subject", "Invoice for the shed roof");
    assert_eq!(m3.at, t("2026-12-09T13:15:00Z"), "08:15 -0500");
    assert_eq!(
        text(m3, "body_text"),
        "The invoice for the shed roof is 240.00. No rush.\n"
    );
}

#[test]
fn takeout_reads_gmail_threads_and_the_sent_label() {
    let es = events("takeout");
    assert_eq!(es.len(), 2);
    for e in &es {
        assert_eq!(text(e, "thread_id"), "1851234567890123456");
    }
    let m1 = with(&es, "subject", "Pump schedule");
    assert_eq!(
        text(m1, "sender_id"),
        "ada@example.org",
        "addresses are read in lower case"
    );
    assert_eq!(m1.at, t("2026-12-08T10:43:12Z"));
    let m2 = with(&es, "subject", "Re: Pump schedule");
    assert_eq!(text(m2, "sender_id"), "sam.ferro.home@example.com");
    assert!(
        boolean(m2, "is_from_self"),
        "Gmail's Sent label marks it, though the address is not listed"
    );
}

#[test]
fn pst_walks_every_folder_and_reads_mail_items_only() {
    let r = find("pst").source().import().unwrap();
    assert_eq!(r.events.len(), 2, "Inbox and Sent Items, two folders down");
    assert_eq!(r.receipt.skipped.len(), 1);
    assert_eq!(
        r.receipt.skipped[0].at,
        "folder `Top of Outlook data file/Inbox`, item 2"
    );
    assert!(r.receipt.skipped[0].why.contains("IPM.Contact"));

    let m1 = with(&r.events, "subject", "Pump schedule");
    assert_eq!(
        m1.at,
        t("2026-12-08T10:43:12Z"),
        "the submit time, not the delivery time"
    );
    assert_eq!(text(m1, "sender_id"), "ada@example.org");
    assert_eq!(
        json(m1, "recipients"),
        json!({"to": ["sam@example.com"], "cc": ["ben@example.net"]}),
        "an Exchange address gives way to the SMTP one"
    );
    assert_eq!(text(m1, "thread_id"), "<m1.ada@example.org>");
    assert!(
        text(m1, "body_text").ends_with("three hours.\n\nAda\n"),
        "line ends are plain"
    );
    assert!(!boolean(m1, "is_from_self"));

    let m2 = with(&r.events, "subject", "Re: Pump schedule");
    assert!(
        boolean(m2, "is_from_self"),
        "Outlook's from-me flag, though the address is not listed"
    );
    assert_eq!(text(m2, "thread_id"), "<m1.ada@example.org>");
    let takeout = events("takeout");
    assert_eq!(
        m2.content_key,
        with(&takeout, "subject", "Re: Pump schedule").content_key
    );
}

#[test]
fn whatsapp_reads_both_exports_in_the_zone_given() {
    let ios = find("whatsapp-ios").source().import().unwrap();
    assert_eq!(ios.events.len(), 4);
    assert_eq!(
        ios.receipt.skipped.len(),
        1,
        "the encryption notice is left out"
    );
    let first = &ios.events[0];
    assert_eq!(first.at, t("2026-12-08T09:43:12Z"), "10:43:12 in Berlin");
    assert_eq!(text(first, "sender_id"), "Ada Quill");
    assert_eq!(json(first, "recipients")["to"], json!(["Sam Ferro"]));
    assert!(!boolean(first, "is_from_self"));
    let sam = with(&ios.events, "sender_id", "Sam Ferro");
    assert!(boolean(sam, "is_from_self"));
    assert_eq!(
        text(sam, "body_text"),
        "Not yet. I asked at nine.\nIt usually starts within the hour."
    );

    let android = events("whatsapp-android");
    assert_eq!(
        android[0].at,
        t("2026-12-08T09:43:00Z"),
        "no seconds in an Android export"
    );
    assert_eq!(
        android[3].at,
        t("2026-12-13T17:02:00Z"),
        "6:02 PM, month first"
    );

    // Times with no zone cannot be read without one.
    let no_zone = FileSource::new(
        SourceId::new("w"),
        fixture("chat/whatsapp-ios.txt"),
        Format::WhatsApp,
        fetched(),
    );
    let r = no_zone.import().unwrap_err();
    assert!(r.not_read[0].why.contains("no time zone"), "{r}");
}

#[test]
fn telegram_reads_messages_edits_and_rich_text() {
    let r = find("telegram").source().import().unwrap();
    assert_eq!(r.events.len(), 3);
    assert_eq!(r.receipt.skipped.len(), 1, "the call is a service entry");
    let reply = with(&r.events, "sender_id", "user4100000002");
    assert_eq!(
        text(reply, "body_text"),
        "Not yet, see https://example.org/pump-log for the log."
    );
    assert_eq!(text(reply, "edited_at"), "2026-12-08T10:52:00Z");
    assert_eq!(reply.at, t("2026-12-08T10:45:30Z"));
    assert!(
        boolean(reply, "is_from_self"),
        "Sam Ferro is one of the names given as yours"
    );
    assert_eq!(text(reply, "thread_id"), "telegram:4100000001");
    assert_eq!(json(reply, "recipients")["to"], json!(["user4100000001"]));
    assert_eq!(json(reply, "seen_via")[0]["native_id"], "4100000001/103");
}

#[test]
fn calendar_reads_events_with_zones_attendees_and_rules() {
    let r = find("calendar").source().import().unwrap();
    assert_eq!(r.events.len(), 3);
    assert_eq!(r.receipt.skipped.len(), 1, "the to-do is left out");
    let check = with(&r.events, "title", "Pump check");
    assert_eq!(
        text(check, "start"),
        "2026-12-10T14:30:00Z",
        "09:30 in New York"
    );
    assert_eq!(text(check, "end"), "2026-12-10T15:00:00Z");
    assert_eq!(text(check, "sender_id"), "ada@example.org");
    assert_eq!(
        json(check, "attendees"),
        json!(["sam@example.com", "ben@example.net"]),
        "a folded line is joined"
    );
    assert_eq!(
        json(check, "responses"),
        json!({"sam@example.com": "accepted", "ben@example.net": "needs-action"})
    );
    assert_eq!(text(check, "location"), "Shed, back garden");
    assert_eq!(
        text(check, "body_text"),
        "Check the pump and read both tanks.\nBring the log."
    );
    assert_eq!(
        check.at,
        t("2026-11-30T15:00:00Z"),
        "the source time is when it last changed, not when it was exported"
    );
    assert_eq!(
        keys(std::slice::from_ref(check))[0],
        json!([
            "event",
            "ada@example.org",
            "2026-12-10T14:30Z",
            "pump check"
        ])
    );

    let weekly = with(&r.events, "title", "Read the tanks");
    assert_eq!(text(weekly, "recurrence"), "FREQ=WEEKLY;BYDAY=SA");
    assert_eq!(
        text(weekly, "end"),
        "2026-11-07T08:15:00Z",
        "DTSTART plus DURATION"
    );

    let roof = with(&r.events, "title", "Shed roof repair");
    assert!(boolean(roof, "all_day"));
    assert_eq!(text(roof, "start"), "2026-12-19");
    assert_eq!(text(roof, "status"), "cancelled");
}

#[test]
fn ofx_and_qfx_read_statements_as_decimal_transactions() {
    let es = events("ofx");
    assert_eq!(es.len(), 4);
    let bakery = with(&es, "amount", "-12.50");
    assert_eq!(text(bakery, "account"), "00001234");
    assert_eq!(text(bakery, "date"), "2026-12-08");
    assert_eq!(text(bakery, "counterparty"), "CORNER BAKERY");
    assert_eq!(text(bakery, "memo"), "CARD 1111");
    assert_eq!(text(bakery, "currency"), "USD");
    assert_eq!(bakery.at, t("2026-12-08T17:00:00Z"), "12:00 at -5");
    assert_eq!(json(bakery, "seen_via")[0]["native_id"], "2026120801");

    // Two identical coffees on one day are two records.
    let coffees: Vec<&Event> = es.iter().filter(|e| text(e, "amount") == "-3.50").collect();
    assert_eq!(coffees.len(), 2);
    assert_ne!(coffees[0].id, coffees[1].id);

    let card = events("qfx");
    assert_eq!(card.len(), 2);
    let barn = with(&card, "amount", "-45.00");
    assert_eq!(text(barn, "counterparty"), "HARDWARE BARN & SONS");
    assert_eq!(text(barn, "account"), "000000001111");
    assert!(
        !barn.fields.contains_key("memo"),
        "an empty memo is no memo"
    );
}

#[test]
fn ledgers_give_one_record_per_posting_and_work_out_the_blank_one() {
    for name in ["beancount", "hledger"] {
        let r = find(name).source().import().unwrap();
        assert_eq!(r.events.len(), 6, "{name}");
        let garden = r
            .events
            .iter()
            .find(|e| text(e, "account").eq_ignore_ascii_case("expenses:garden"))
            .unwrap();
        assert_eq!(
            text(garden, "amount"),
            "45.00",
            "{name}: the blank posting balances the card"
        );
        assert_eq!(text(garden, "counterparty"), "Hardware Barn", "{name}");
        assert_eq!(text(garden, "memo"), "Hose and fittings", "{name}");
        assert!(boolean(garden, "pending"), "{name}: flagged !");
        let salary = r
            .events
            .iter()
            .find(|e| text(e, "account").eq_ignore_ascii_case("income:salary"))
            .unwrap();
        assert_eq!(text(salary, "amount"), "-1234.56", "{name}");
        assert_eq!(
            text(salary, "date"),
            "2026-12-09",
            "{name}: the first date, not the second"
        );
    }
    let bean = find("beancount").source().import().unwrap();
    assert!(bean.receipt.skipped[0].why.contains("not transactions"));
    let hl = events("hledger");
    let bread = with(&hl, "amount", "12.50");
    assert_eq!(text(bread, "currency"), "$");
}

#[test]
fn pdf_is_one_document_keyed_by_its_bytes() {
    let r = find("pdf").source().import().unwrap();
    assert_eq!(r.events.len(), 1);
    let doc = &r.events[0];
    assert_eq!(doc.kind.as_str(), "document");
    assert_eq!(text(doc, "title"), "Pump maintenance note");
    assert!(text(doc, "body_text").contains("Check the pump every Thursday."));
    assert_eq!(doc.fields["pages"], Value::Number(2.0));
    assert_eq!(
        r.receipt.skipped[0].at, "page 2",
        "the page with no text is listed"
    );
    assert_eq!(doc.at, t("2026-12-08T09:43:00Z"));
    let sha = envelope::hex(&Sha256::digest(fs::read(fixture("docs/note.pdf")).unwrap()));
    assert_eq!(keys(&r.events)[0], json!(["document", sha]));
}

// ---------------------------------------------------------------------------
// Item 2: the one envelope, with method export and untrusted content

#[test]
fn every_record_is_in_the_envelope_with_method_export_and_untrusted_content() {
    for case in every_fixture() {
        let r = case.source().import().unwrap();
        let raw_ref = format!("blob://{}", r.receipt.sha256);
        for e in &r.events {
            let at = format!("{}: {}", case.name, e.id);
            let key = e.content_key.as_deref().expect("a content key");
            assert_eq!(
                e.id.as_str(),
                envelope::id_of(key),
                "{at}: id is the hash of the key"
            );
            assert_eq!(e.fields["method"], Value::Text("export".into()), "{at}");
            assert_eq!(e.fields["untrusted_content"], Value::Bool(true), "{at}");
            assert_eq!(e.fields["version"], Value::Number(1.0), "{at}");
            assert_eq!(e.supersedes, None, "{at}");
            assert!(!e.deleted, "{at}");
            assert_eq!(text(e, "fetched_at"), fetched().to_string(), "{at}");
            assert_eq!(text(e, "raw_ref"), raw_ref, "{at}");
            assert_eq!(json(e, "seen_via")[0]["source"], case.name, "{at}");
            let kind = e.kind.as_str();
            let needs: &[&str] = match kind {
                "message" => &[
                    "thread_id",
                    "sender_id",
                    "recipients",
                    "body_text",
                    "is_from_self",
                ],
                "event" => &["start", "attendees", "responses", "title"],
                "transaction" => &[
                    "account",
                    "amount",
                    "counterparty",
                    "pending",
                    "source_line",
                ],
                "document" => &["sha256", "body_text"],
                _ => &[],
            };
            for f in needs {
                assert!(e.fields.contains_key(*f), "{at}: a {kind} has {f}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Item 3: content keys

#[test]
fn content_keys_are_built_from_the_parts_section_10_names() {
    let m = events("mbox");
    let m1 = with(&m, "subject", "Pump schedule");
    let key = keys(std::slice::from_ref(m1)).remove(0);
    assert_eq!(key[0], "message");
    assert_eq!(key[1], "ada@example.org");
    assert_eq!(key[2], json!(["ben@example.net", "sam@example.com"]));
    assert_eq!(key[3], "2026-12-08T10:43Z", "sent time to the minute");
    assert!(
        key[4].as_str().unwrap().starts_with("Hi Sam, Can we move"),
        "the body, normalised"
    );

    let ofx = events("ofx");
    assert_eq!(
        keys(std::slice::from_ref(with(&ofx, "amount", "-12.50")))[0],
        json!([
            "transaction",
            "00001234",
            "2026-12-08",
            "-12.5",
            "corner bakery"
        ])
    );
}

// ---------------------------------------------------------------------------
// Item 4: a cursor and a watermark for each file

#[test]
fn the_watermark_moves_only_when_the_whole_file_is_handed_on() {
    let source = find("calendar").source().with_page_size(1);
    let mut cursor = start(source.id());
    let mut marks = Vec::new();
    for _ in 0..3 {
        let page = source.read(&cursor).unwrap();
        assert_eq!(page.events.len(), 1);
        marks.push(page.next.watermark);
        cursor = page.next;
    }
    assert_eq!(
        marks[..2],
        [Time::EARLIEST, Time::EARLIEST],
        "a file is not in time order"
    );
    assert_eq!(
        marks[2],
        t("2026-12-01T09:00:00Z"),
        "the latest change, not next year's meeting"
    );

    // Read again from the end: nothing new, and the cursor stays.
    let again = source.read(&cursor).unwrap();
    assert!(again.events.is_empty());
    assert_eq!(again.next, cursor);

    // A cursor for another source, or one this source did not write, is refused.
    let mut foreign = cursor.clone();
    foreign.source = SourceId::new("elsewhere");
    assert!(source.read(&foreign).is_err());
    let mut garbled = cursor.clone();
    garbled.position = "page 7".into();
    assert!(source.read(&garbled).is_err());
}

#[test]
fn a_file_that_grows_is_read_again_and_what_is_held_is_linked() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("growing");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("chat.txt");
    fs::copy(fixture("chat/whatsapp-ios.txt"), &path).unwrap();
    let id = SourceId::new("growing-chat");
    let source =
        FileSource::new(id.clone(), &path, Format::WhatsApp, fetched()).with_options(sam());
    let store = MemStore::new();

    let first = observe(&store, &source, &start(&id), fetched()).unwrap();
    assert_eq!((first.added, first.linked), (4, 0));
    let same = observe(&store, &source, &first.cursor, fetched()).unwrap();
    assert_eq!(
        (same.added, same.linked),
        (0, 0),
        "an unchanged file has nothing new"
    );
    assert_eq!(same.cursor, first.cursor);

    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("[14/12/2026, 08:00:00] Sam Ferro: Both tanks read.\n");
    fs::write(&path, text).unwrap();
    let grown = observe(&store, &source, &first.cursor, fetched()).unwrap();
    assert_eq!((grown.added, grown.linked), (1, 4));
    assert_eq!(grown.cursor.watermark, t("2026-12-14T07:00:00Z"));
    assert_eq!(store.cursor(&id), Some(grown.cursor));
}

// ---------------------------------------------------------------------------
// Item 5: amounts are decimal strings from file to record

#[test]
fn amounts_are_decimal_strings_from_file_to_record() {
    let csv = events("bank-csv");
    let big = with(&csv, "counterparty", "Big Number Test");
    assert_eq!(
        text(big, "amount"),
        "12345678901234567.89",
        "more digits than a float holds"
    );
    assert_eq!(
        text(
            with(&csv, "counterparty", "Invented Payroll, Ltd"),
            "amount"
        ),
        "1234.56"
    );
    assert_eq!(
        text(with(&csv, "counterparty", "Corner Bakery"), "amount"),
        "-12.50",
        "money out is negative"
    );
    for case in every_fixture() {
        for e in case.source().import().unwrap().events {
            if e.kind.as_str() == "transaction" {
                assert!(
                    matches!(e.fields["amount"], Value::Text(_)),
                    "{}: {:?}",
                    case.name,
                    e.fields["amount"]
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Item 6: a pack's column mapping, read by one generic importer

#[test]
fn a_mapping_is_checked_against_the_pack_that_ships_it() {
    let pack = toy();
    let good = toy_layout();
    assert!(good.check(&pack).is_empty(), "{:?}", good.check(&pack));

    let mut no_event = good.clone();
    no_event.event = Some("_toy/overflow".into());
    assert!(no_event.check(&pack)[0].contains("not declared"));

    let mut no_field = good.clone();
    let litres = no_field.fields.remove("litres").unwrap();
    no_field.fields.insert("depth".into(), litres);
    assert!(
        no_field
            .check(&pack)
            .iter()
            .any(|p| p.contains("no field `depth`"))
    );

    let mut wrong_type: Mapping = good.clone();
    wrong_type.fields.get_mut("litres").unwrap().kind = sources::files::table::FieldType::Text;
    assert!(wrong_type.check(&pack).iter().any(|p| p.contains("Number")));

    // The manifest's list must name what sources/ holds.
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("toy-unlisted");
    let _ = fs::remove_dir_all(&dir);
    copy(&toy_dir(), &dir);
    let manifest = fs::read_to_string(dir.join("pack.yaml")).unwrap();
    fs::write(
        dir.join("pack.yaml"),
        manifest.replace("sources: [_toy/level_readings]", "sources: []"),
    )
    .unwrap();
    let pack = kernel::schema::load_pack(&dir, &[]).unwrap();
    let err = pack_mappings(&pack).unwrap_err();
    assert!(err[0].contains("adds.sources"), "{err:?}");
}

#[test]
fn a_statement_layout_is_data_and_its_rows_are_transactions() {
    let layout = bank_layout();
    assert_eq!(layout.record.as_deref(), Some("transaction"));
    let csv = events("bank-csv");
    assert_eq!(csv.len(), 5);
    let bakery = with(&csv, "amount", "-12.50");
    assert_eq!(
        text(bakery, "date"),
        "2026-12-08",
        "the bank's date, whatever the zone"
    );
    assert_eq!(text(bakery, "memo"), "CARD 1111");
    assert_eq!(text(bakery, "currency"), "USD");
    assert_eq!(bakery.fields["source_line"], Value::Number(4.0));

    // No account in the file and none given: the rows cannot be keyed.
    let unowned = FileSource::new(
        SourceId::new("csv"),
        fixture("money/statement.csv"),
        Format::Table(Box::new(layout)),
        fetched(),
    )
    .with_options(Options::default());
    let r = unowned.import().unwrap_err();
    assert!(r.not_read[0].why.contains("no account"), "{r}");
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn statement_decimal_comma_is_normalised_only_once() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("decimal-comma");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("statement.csv");
    fs::write(
        &file,
        "Date;Amount;Name;Empty\n2026-01-01;-1.234,0500;Pond;\n",
    )
    .unwrap();
    for mapping in [
        "column: Amount, type: decimal",
        "credit: Amount, debit: Empty",
    ] {
        let yaml = dir.join("layout.yaml");
        fs::write(
            &yaml,
            format!(
                r#"source: fx/comma
record: transaction
decimal_comma: true
delimiter: ";"
at: {{column: Date, format: "%Y-%m-%d", zone: UTC}}
fields:
  amount: {{{mapping}}}
  account: {{value: pond}}
  counterparty: {{column: Name}}
  currency: {{value: EUR}}
"#
            ),
        )
        .unwrap();
        let format = Format::Table(Box::new(sources::files::Mapping::load(&yaml).unwrap()));
        let source = FileSource::new("bank".into(), &file, format, fetched());
        let rows = source.import().unwrap().events;
        assert_eq!(text(&rows[0], "amount"), "-1234.0500");
    }
}

#[test]
fn an_ofx_layout_reads_statement_lines_and_the_ledger_balance_for_the_account() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("ofx-layouts");
    fs::create_dir_all(&dir).unwrap();
    let source = |name: &str, yaml: &str, file: std::path::PathBuf| {
        let path = dir.join(format!("{name}.yaml"));
        fs::write(&path, yaml).unwrap();
        let mapping = Mapping::load(&path).unwrap();
        FileSource::new(
            SourceId::new(name),
            file,
            Format::Table(Box::new(mapping)),
            fetched(),
        )
    };
    let lines = source(
        "lines",
        r#"source: fx/ofx_lines
event: fx/moved
ofx: transactions
at: {column: DTPOSTED, format: ofx}
entities: [{column: ACCTID}]
fields:
  amount: {column: TRNAMT, type: decimal}
  currency: {column: CURDEF}
  payee: {column: NAME}
key: [ACCTID, FITID]
"#,
        fixture("money/statement.ofx"),
    );
    let es = lines.import().unwrap().events;
    assert_eq!(es.len(), 4, "two lines alike, told apart by FITID");
    let bakery = with(&es, "amount", "-12.50");
    assert_eq!(bakery.kind.as_str(), "fx/moved");
    assert_eq!(
        bakery.entities,
        vec![kernel::nouns::EntityId::new("00001234")]
    );
    assert_eq!(
        bakery.at,
        t("2026-12-08T17:00:00Z"),
        "the offset in the OFX time"
    );
    assert_eq!(text(bakery, "currency"), "USD", "the statement's CURDEF");
    assert_eq!(text(bakery, "payee"), "CORNER BAKERY");
    assert_eq!(
        text(with(&es, "payee", "INVENTED PAYROLL LTD"), "amount"),
        "1234.56"
    );

    let balance = source(
        "balance",
        r#"source: fx/ofx_balance
event: fx/balance
ofx: balance
at: {column: DTASOF, format: ofx}
entities: [{column: ACCTID}]
fields:
  amount: {column: BALAMT, type: decimal}
  currency: {column: CURDEF}
key: [ACCTID, DTASOF]
"#,
        fixture("money/statement.ofx"),
    );
    let es = balance.import().unwrap().events;
    assert_eq!(es.len(), 1);
    assert_eq!(es[0].kind.as_str(), "fx/balance");
    assert_eq!(es[0].at, t("2026-12-10T00:00:00Z"));
    assert_eq!(
        es[0].entities,
        vec![kernel::nouns::EntityId::new("00001234")]
    );
    assert_eq!(es[0].fields["amount"], Value::Text("1000.00".into()));
    assert_eq!(text(&es[0], "currency"), "USD");

    // A CSV file is not a statement in OFX.
    let wrong = source(
        "wrong",
        &fs::read_to_string(dir.join("balance.yaml")).unwrap(),
        fixture("money/statement.csv"),
    );
    let r = wrong.import().unwrap_err();
    assert!(r.not_read[0].why.contains("not an OFX file"), "{r}");

    // A part of the statement the layout cannot read.
    let path = dir.join("bad.yaml");
    fs::write(
        &path,
        "source: fx/bad\nevent: fx/balance\nofx: positions\nat: {column: DTASOF, format: ofx}\n",
    )
    .unwrap();
    assert!(Mapping::load(&path).is_err());
}

/// A calendar file of `events`, each the lines of one VEVENT, read in Berlin.
fn calendar(name: &str, events: &[&str]) -> Vec<Event> {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("calendar");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}-{}.ics", std::process::id()));
    let mut text = "BEGIN:VCALENDAR\n".to_owned();
    for e in events {
        text.push_str(&format!("BEGIN:VEVENT\n{e}\nEND:VEVENT\n"));
    }
    text.push_str("END:VCALENDAR\n");
    fs::write(&path, text).unwrap();
    FileSource::new(
        SourceId::new("calendar"),
        &path,
        Format::Calendar,
        fetched(),
    )
    .with_options(sam())
    .import()
    .unwrap()
    .events
}

/// #136: a repeating event keeps the sittings taken out of it and the zone its rule
/// repeats in; a changed or cancelled sitting keeps its series and the start it had.
#[test]
fn a_calendar_file_keeps_the_exceptions_to_a_repeating_event() {
    let es = FileSource::new(
        SourceId::new("calendar"),
        fixture("calendar/series.ics"),
        Format::Calendar,
        fetched(),
    )
    .with_options(sam())
    .import()
    .unwrap()
    .events;
    assert_eq!(es.len(), 3);
    let series = with(&es, "recurrence", "FREQ=WEEKLY;BYDAY=MO");
    assert_eq!(
        json(series, "exdates"),
        json!(["2026-02-16T15:00:00Z", "2026-03-23T15:00:00Z", "2026-04-20"]),
        "every EXDATE line, each time and each date"
    );
    assert_eq!(text(series, "time_zone"), "Europe/London");
    assert!(!series.fields.contains_key("series_id"));
    assert_eq!(
        keys(std::slice::from_ref(series))[0],
        json!([
            "event",
            "maya@example.invalid",
            "2026-02-02T15:00Z",
            "weekly planning"
        ]),
        "its content key is as section 10 words it"
    );

    let cancelled = with(&es, "status", "cancelled");
    assert_eq!(
        text(cancelled, "series_id"),
        "weekly-planning@example.invalid"
    );
    assert_eq!(
        text(cancelled, "original_start"),
        "2026-03-30T14:00:00Z",
        "15:00 in London, in summer time"
    );
    let moved = with(&es, "start", "2026-04-07T10:00:00Z");
    assert_eq!(text(moved, "series_id"), "weekly-planning@example.invalid");
    assert_eq!(text(moved, "original_start"), "2026-04-06T14:00:00Z");
    for sitting in [cancelled, moved] {
        assert!(!sitting.fields.contains_key("exdates"));
    }
}

/// #136: `exdates` says the exceptions are known. It is there, empty, on a repeating
/// event with none, and left out when they cannot all be read: a rule that takes
/// sittings out, a date that is not one, or a change to every later sitting.
#[test]
fn a_repeating_event_whose_exceptions_cannot_be_read_says_so() {
    let event =
        |uid: &str, more: &str| format!("UID:{uid}\nDTSTART:20260302T100000\nSUMMARY:{uid}{more}");
    let weekly = "\nRRULE:FREQ=WEEKLY";
    let es = calendar(
        "exceptions",
        &[
            &event("plain", weekly),
            &event("once", ""),
            &event(
                "taken by rule",
                &format!("{weekly}\nEXRULE:FREQ=WEEKLY;INTERVAL=2"),
            ),
            &event("bad date", &format!("{weekly}\nEXDATE:2026-03-09")),
            &event("later ones", weekly),
            &event(
                "later ones",
                "\nRECURRENCE-ID;RANGE=THISANDFUTURE:20260309T100000",
            ),
        ],
    );
    let exdates = |title: &str| {
        with(&es, "title", title)
            .fields
            .get("exdates")
            .and_then(Value::as_text)
    };
    assert_eq!(exdates("plain"), Some("[]"));
    assert_eq!(
        text(with(&es, "title", "plain"), "time_zone"),
        "Europe/Berlin",
        "a time with no zone repeats in the zone given"
    );
    assert_eq!(exdates("once"), None, "it does not repeat");
    for unknown in ["taken by rule", "bad date", "later ones"] {
        assert_eq!(exdates(unknown), None, "{unknown}");
    }
}

/// #136: the first sitting, changed but not moved, has its series' organiser, start and
/// title. Whichever comes first in the file, the series keeps its own content key, so an
/// export read before and read again finds it.
#[test]
fn a_first_sitting_changed_in_place_does_not_take_its_series_key() {
    let series = "UID:w\nDTSTART:20260302T100000Z\nSUMMARY:Weekly\nRRULE:FREQ=WEEKLY";
    let first = "UID:w\nRECURRENCE-ID:20260302T100000Z\nDTSTART:20260302T100000Z\n\
                 SUMMARY:Weekly\nSTATUS:CANCELLED";
    let alone = calendar("series-alone", &[series]);
    for (name, order) in [("after", [series, first]), ("before", [first, series])] {
        let es = calendar(name, &order);
        assert_eq!(es.len(), 2);
        let held = es
            .iter()
            .find(|e| e.fields.contains_key("exdates"))
            .unwrap();
        assert_eq!(held.id, alone[0].id, "{name}");
    }
}
