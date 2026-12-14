//! Your own card (issue #133): how you write, built only from messages you sent. Each
//! line cites the records it was read from, and you can edit or remove any line. A first
//! draft uses it only once enough of your messages are stored, and says so otherwise. A
//! difference by reader is stated only when your messages to them show it. Building it,
//! editing it or handing it to a draft writes nothing a forecast reads.
//!
//! Every name and message here is invented.

mod support;

use std::collections::BTreeMap;

use gateway::{Content, Settings};
use kernel::nouns::{EntityId, Time};
use memory::Memory;
use memory::persona::Situation;
use memory::voice::{ENOUGH, ForDraft, Measure, VoiceCard};
use store::Db;
use support::*;

const BASE: &str = "2026-09-01T09:00:00Z";

fn on(day: i64) -> Time {
    t(BASE).plus(days(day))
}

/// A message you sent on `day` in a thread of its own about `readers`, and a reply from
/// the first of them an hour later.
fn sent(db: &Db, n: usize, day: i64, readers: &[&str], text: &str) {
    let at = on(day);
    let ep = episode(
        &format!("ep-{n}"),
        &format!("th-{n}"),
        readers,
        vec![
            line(&format!("you-{n}"), at, "me", text),
            line(
                &format!("them-{n}"),
                at.plus(hours(1)),
                readers[0],
                "Hey! Sure thing, I will get to it after lunch and let you know how it went. Cheers",
            ),
        ],
        0.4,
    );
    Memory::open(db)
        .unwrap()
        .store_episode(&ep, at.plus(hours(2)))
        .unwrap();
}

/// Six messages in English, five opening with "Hi", all closing with "Thanks", four of
/// the five requests with "Could you".
fn six_in_english(db: &Db) {
    let said = [
        (
            MAYA,
            "Hi Maya,\nCould you look over the seating plan before Friday?\nThanks",
        ),
        (
            TOMAS,
            "Hi Tomas,\nCould you send me the venue quote when you have it?\nThanks",
        ),
        (
            ODILE,
            "Hi Odile,\nThe caterer confirmed the date. Could you check the menu with them?\nThanks",
        ),
        (
            MAYA,
            "Hi Maya,\nI moved the rehearsal to Thursday at six. Could you tell the band?\nThanks",
        ),
        (
            TOMAS,
            "Hello Tomas,\nThe invoice is attached and the total matches the quote.\nThanks",
        ),
        (
            ODILE,
            "Hi Odile,\nCan you book the room for the second day as well?\nThanks",
        ),
    ];
    for (n, (who, text)) in said.iter().enumerate() {
        sent(db, n, n as i64, &[who], text);
    }
}

/// Gateway settings that name no source: every record is work data.
fn settings() -> Settings {
    serde_json::from_value(serde_json::json!({
        "endpoints": {}, "personal": "main", "budget": 0.0
    }))
    .unwrap()
}

fn card(db: &Db, as_of: Time) -> VoiceCard {
    Memory::open(db).unwrap().voice(as_of).unwrap()
}

fn keys(card: &VoiceCard) -> Vec<&str> {
    card.lines.iter().map(|l| l.key.as_str()).collect()
}

fn line_of<'a>(card: &'a VoiceCard, key: &str) -> &'a memory::voice::VoiceLine {
    card.lines
        .iter()
        .find(|l| l.key == key)
        .unwrap_or_else(|| panic!("no line {key} in {:?}", keys(card)))
}

fn used(draft: ForDraft) -> (Vec<String>, Vec<Content>) {
    match draft {
        ForDraft::Used { lines, contents } => {
            (lines.into_iter().map(|l| l.key).collect(), contents)
        }
        ForDraft::NotUsed { note } => panic!("the card was not used: {note}"),
    }
}

#[test]
fn your_card_is_read_only_from_messages_you_sent_and_each_line_cites_them() {
    let db = folder("voice-yours");
    six_in_english(&db);
    let card = card(&db, on(30));

    assert_eq!(card.sent, 6, "their six replies are not yours");
    assert!(card.enough);
    assert_eq!(
        keys(&card),
        ["length", "opening", "closing", "language", "request"]
    );
    for l in &card.lines {
        assert!(!l.records.is_empty(), "{} cites no record", l.key);
        assert!(
            l.records
                .iter()
                .all(|c| c.record.as_str().starts_with("you-")),
            "{} cites a record you did not send: {:?}",
            l.key,
            l.records
        );
        assert!(!l.edited);
        assert_eq!(l.text, l.built);
        for theirs in ["Hey", "Cheers", "Sure"] {
            assert!(!l.text.contains(theirs), "{}: {}", l.key, l.text);
        }
        assert_eq!(l.reader, None);
    }

    let opening = line_of(&card, "opening");
    assert_eq!(opening.measure, Measure::Opening);
    assert_eq!((opening.shown, opening.of), (5, 6));
    assert!(opening.text.contains("“Hi”"), "{}", opening.text);
    assert_eq!(opening.records.len(), 5, "it cites the five that open so");

    let closing = line_of(&card, "closing");
    assert_eq!((closing.shown, closing.of), (6, 6));
    assert!(closing.text.contains("“Thanks”"), "{}", closing.text);

    let language = line_of(&card, "language");
    assert_eq!((language.shown, language.of), (6, 6));
    assert!(language.text.contains("English"), "{}", language.text);

    let request = line_of(&card, "request");
    assert_eq!(
        (request.shown, request.of),
        (4, 5),
        "one message asks nothing"
    );
    assert!(request.text.contains("“could you”"), "{}", request.text);

    let length = line_of(&card, "length");
    assert_eq!((length.shown, length.of), (6, 6));
    assert_eq!(length.records.len(), 6);
    assert!(length.text.contains("words"), "{}", length.text);
}

#[test]
fn with_too_few_sent_messages_a_draft_does_not_use_your_card_and_says_so() {
    let db = folder("voice-few");
    let settings = settings();
    for n in 0..ENOUGH - 1 {
        sent(
            &db,
            n,
            n as i64,
            &[MAYA],
            "Hi Maya,\nCould you send the guest list?\nThanks",
        );
    }
    let few = card(&db, on(30));
    assert_eq!(few.sent, ENOUGH - 1);
    assert!(!few.enough);
    match few.for_draft(Some(&e(MAYA)), &settings) {
        ForDraft::NotUsed { note } => {
            assert!(
                note.contains(&format!("{}", ENOUGH - 1)) && note.contains(&format!("{ENOUGH}")),
                "the note says how many are stored and how many are needed: {note}"
            );
        }
        ForDraft::Used { .. } => panic!("a card from {} messages was used", ENOUGH - 1),
    }

    sent(
        &db,
        ENOUGH,
        ENOUGH as i64,
        &[MAYA],
        "Hi Maya,\nCould you send the guest list?\nThanks",
    );
    let enough = card(&db, on(30));
    assert!(enough.enough);
    let (lines, contents) = used(enough.for_draft(Some(&e(MAYA)), &settings));
    assert!(!lines.is_empty());
    assert!(
        contents.len() > lines.len(),
        "a heading, then one item per line"
    );
}

/// Three short messages to Maya in German, four long ones to Tomas and Odile in English.
fn german_to_maya(db: &Db, to_maya: usize) {
    let maya = [
        "Hallo Maya, kannst du mir die Liste schicken? Danke",
        "Hallo Maya, ist der Termin am Freitag noch frei? Danke",
        "Hallo Maya, bitte sag mir kurz Bescheid, wenn du da bist. Danke",
    ];
    for (n, text) in maya.iter().take(to_maya).enumerate() {
        sent(db, n, n as i64, &[MAYA], text);
    }
    let others = [
        (
            TOMAS,
            "Hi Tomas,\nThe venue sent a new quote this morning and the total is higher than the one we agreed in June. Could you compare the two and tell me which lines changed before we answer them?\nThanks",
        ),
        (
            ODILE,
            "Hi Odile,\nThe caterer can do the Saturday after all, but only if we confirm the menu by the end of this week. Could you check with the family whether the vegetarian option still works for everyone?\nThanks",
        ),
        (
            TOMAS,
            "Hi Tomas,\nI have attached the seating plan with the changes from yesterday. The two tables near the stage are still open, so could you let me know who should sit there before Thursday?\nThanks",
        ),
        (
            ODILE,
            "Hi Odile,\nThe band asked whether they can arrive an hour earlier to set up their equipment in the hall. Could you ask the venue whether the room is free from four instead of five?\nThanks",
        ),
    ];
    for (n, (who, text)) in others.iter().enumerate() {
        sent(db, 10 + n, 10 + n as i64, &[who], text);
    }
}

#[test]
fn a_difference_by_reader_is_stated_only_when_your_messages_to_them_show_it() {
    let settings = settings();

    // German and short to Maya, English and long to everyone else: both are stated.
    let db = folder("voice-reader");
    german_to_maya(&db, 3);
    let card = card(&db, on(30));
    let maya = format!("language:{MAYA}");
    let language = line_of(&card, &maya);
    assert_eq!(language.reader, Some(e(MAYA)));
    assert!(language.text.contains("German"), "{}", language.text);
    assert_eq!((language.shown, language.of), (3, 3));
    assert!(
        language
            .records
            .iter()
            .all(|c| ["you-0", "you-1", "you-2"].contains(&c.record.as_str())),
        "{:?}",
        language.records
    );
    let length = line_of(&card, &format!("length:{MAYA}"));
    assert!(
        length.text.contains("shorter") || length.text.contains("words"),
        "{}",
        length.text
    );
    assert!(
        card.lines
            .iter()
            .all(|l| l.reader.is_none() || l.reader == Some(e(MAYA))),
        "two messages each to Tomas and Odile show no difference: {:?}",
        keys(&card)
    );

    // A draft to Maya reads her lines in place of the general ones; a draft to Tomas
    // reads the general ones and none of hers.
    let (to_maya, _) = used(card.for_draft(Some(&e(MAYA)), &settings));
    assert!(to_maya.contains(&maya), "{to_maya:?}");
    assert!(!to_maya.contains(&"language".to_owned()), "{to_maya:?}");
    let (to_tomas, _) = used(card.for_draft(Some(&e(TOMAS)), &settings));
    assert!(to_tomas.contains(&"language".to_owned()), "{to_tomas:?}");
    assert!(to_tomas.iter().all(|k| !k.contains(MAYA)), "{to_tomas:?}");

    // The same language and length to everyone: no line names a reader.
    let db = folder("voice-same");
    six_in_english(&db);
    sent(
        &db,
        6,
        6,
        &[MAYA],
        "Hi Maya,\nCould you confirm the florist booking for Saturday?\nThanks",
    );
    let same = card_of(&db);
    assert!(
        same.lines.iter().all(|l| l.reader.is_none()),
        "{:?}",
        keys(&same)
    );

    // Two messages to Maya are too few to show a difference.
    let db = folder("voice-two");
    german_to_maya(&db, 2);
    let two = card_of(&db);
    assert!(
        two.lines.iter().all(|l| l.reader.is_none()),
        "{:?}",
        keys(&two)
    );

    // A message in a thread with Maya and Tomas is to neither of them alone.
    let db = folder("voice-group");
    german_to_maya(&db, 2);
    sent(
        &db,
        2,
        2,
        &[MAYA, TOMAS],
        "Hallo Maya, bitte sag mir kurz Bescheid, wenn du da bist. Danke",
    );
    let group = card_of(&db);
    assert_eq!(group.sent, 7);
    assert!(
        group.lines.iter().all(|l| l.reader.is_none()),
        "{:?}",
        keys(&group)
    );
}

fn card_of(db: &Db) -> VoiceCard {
    card(db, on(30))
}

#[test]
fn you_can_edit_or_remove_any_line_and_a_draft_reads_your_edit_as_your_words() {
    let db = folder("voice-edit");
    six_in_english(&db);
    let memory = Memory::open(&db).unwrap();
    let before = memory.voice(on(30)).unwrap();
    let built = line_of(&before, "opening").clone();

    let mine = "I open with “Hello” to people I have not met.";
    let edited = memory.edit_voice("opening", mine, on(31)).unwrap();
    assert_eq!(edited.text, mine);
    assert!(edited.edited);
    assert_eq!(
        edited.built, built.built,
        "what was read stays beside your edit"
    );
    assert_eq!(
        edited.records, built.records,
        "the line still cites its records"
    );
    memory.remove_voice("closing", on(31)).unwrap();

    let after = memory.voice(on(32)).unwrap();
    assert_eq!(line_of(&after, "opening").text, mine);
    assert!(!keys(&after).contains(&"closing"));
    assert_eq!(after.removed, ["closing"]);

    let (lines, contents) = used(after.for_draft(Some(&e(MAYA)), &settings()));
    assert!(!lines.contains(&"closing".to_owned()));
    assert!(
        contents.contains(&Content::own(mine)),
        "your edit goes in as your own words"
    );

    // A line as read carries the rule of its records' source: work data unless the
    // settings say the source is personal.
    let length = line_of(&after, "length").text.clone();
    let labelled = |rule: &str| -> gateway::Label {
        serde_json::from_value(serde_json::json!({ "rule": rule, "sources": ["mail"] })).unwrap()
    };
    assert!(contents.contains(&Content::derived(length.clone(), &labelled("work"))));
    let mut personal = settings();
    personal.sources.insert(
        kernel::nouns::SourceId::new("mail"),
        gateway::SourceSettings {
            work: false,
            endpoint: None,
        },
    );
    let (_, contents) = used(after.for_draft(Some(&e(MAYA)), &personal));
    assert!(contents.contains(&Content::derived(length, &labelled("personal"))));

    // Edits are dated: as of before them, the card is as read.
    let earlier = memory.voice(on(30)).unwrap();
    assert_eq!(line_of(&earlier, "opening").text, built.text);
    assert!(keys(&earlier).contains(&"closing"));

    // Only a line the card holds can be edited, and only with one line of words.
    assert!(memory.edit_voice("mood", "cheerful", on(33)).is_err());
    assert!(memory.edit_voice("opening", "  ", on(33)).is_err());
    assert!(memory.edit_voice("opening", "two\nlines", on(33)).is_err());
    assert!(memory.remove_voice("mood", on(33)).is_err());
}

#[test]
fn your_card_is_read_as_of_a_time() {
    let db = folder("voice-as-of");
    six_in_english(&db);
    // Sent on day 3, stored on day 3: not read as of day 2.
    assert_eq!(card(&db, on(2)).sent, 2, "messages of days 0 and 1 only");
    // A message dated day 1 but stored on day 40 is not read as of day 30.
    let ep = episode(
        "ep-late",
        "th-late",
        &[MAYA],
        vec![line(
            "you-late",
            on(1),
            "me",
            "Hi Maya,\nCould you call me?\nThanks",
        )],
        0.4,
    );
    Memory::open(&db)
        .unwrap()
        .store_episode(&ep, on(40))
        .unwrap();
    assert_eq!(card(&db, on(30)).sent, 6);
    assert_eq!(card(&db, on(41)).sent, 7);
}

/// Every row of every table, as text: what a forecast could read.
fn everything(db: &Db) -> BTreeMap<String, Vec<String>> {
    db.read_sql(|c| {
        let tables: Vec<String> = c
            .prepare(
                "SELECT name FROM sqlite_schema WHERE type = 'table'
                 AND name <> 'memory_voice_edits' AND name NOT LIKE 'sqlite_%'",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        let mut out = BTreeMap::new();
        for t in tables {
            let mut q = c.prepare(&format!("SELECT * FROM \"{t}\""))?;
            let n = q.column_count();
            let mut rows: Vec<String> = q
                .query_map([], |r| {
                    (0..n)
                        .map(|i| {
                            r.get::<_, store::rusqlite::types::Value>(i)
                                .map(|v| format!("{v:?}"))
                        })
                        .collect::<Result<Vec<_>, _>>()
                        .map(|v| v.join("|"))
                })?
                .collect::<Result<_, _>>()?;
            rows.sort();
            out.insert(t, rows);
        }
        Ok(out)
    })
    .unwrap()
}

#[test]
fn building_editing_and_drafting_from_your_card_feeds_no_forecast() {
    let db = folder("voice-no-forecast");
    six_in_english(&db);
    let memory = Memory::open(&db).unwrap();
    memory
        .state(
            &claim(
                MAYA,
                "a seating plan is sent on a Friday",
                "answers by Monday morning",
            ),
            on(5),
        )
        .unwrap();
    let situation = Situation {
        person: e(MAYA),
        text: "Could you look over the seating plan?".into(),
        frame: on(30),
        budget: 4_000,
        trust: BTreeMap::new(),
    };
    let persona = memory.persona(&situation).unwrap();
    let held = everything(&db);

    let card = memory.voice(on(30)).unwrap();
    memory
        .edit_voice("length", "I keep a message under forty words.", on(30))
        .unwrap();
    memory.remove_voice("request", on(30)).unwrap();
    let _ = card.for_draft(Some(&e(MAYA)), &settings());
    let _ = memory.voice(on(31)).unwrap();

    assert_eq!(
        everything(&db),
        held,
        "your card wrote outside its own table: beliefs, cards, episodes and the ledger are as they were"
    );
    assert_eq!(
        memory.persona(&situation).unwrap(),
        persona,
        "Maya's persona reads nothing of your card"
    );
}

#[test]
fn forgetting_a_reader_removes_your_messages_to_them_and_your_edits_about_them() {
    let db = folder("voice-erase");
    german_to_maya(&db, 3);
    let memory = Memory::open(&db).unwrap();
    let maya = format!("language:{MAYA}");
    memory
        .edit_voice(&maya, "I write to Maya in German.", on(30))
        .unwrap();
    memory.erase(&EntityId::new(MAYA)).unwrap();

    let after = memory.voice(on(31)).unwrap();
    assert_eq!(
        after.sent, 4,
        "your three messages to Maya went with her episodes"
    );
    assert!(after.lines.iter().all(|l| l.reader.is_none()));
    let kept: i64 = db
        .read_sql(|c| {
            c.query_row(
                "SELECT count(*) FROM memory_voice_edits WHERE reader = ?1",
                [MAYA],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(kept, 0, "no edit about Maya is kept");
}

#[test]
fn a_folder_made_before_your_card_gains_its_table_and_its_old_snapshots_still_erase() {
    let db = folder("voice-older");
    german_to_maya(&db, 3);
    // As a folder from before your card: memory's tables, and no table of edits, in the
    // folder and in a snapshot taken then.
    db.write_sql(|tx| tx.execute_batch("DROP TABLE memory_voice_edits"))
        .unwrap();
    db.snapshot(on(20)).unwrap();

    let memory = Memory::open(&db).unwrap();
    memory
        .edit_voice(
            &format!("language:{MAYA}"),
            "I write to Maya in German.",
            on(30),
        )
        .unwrap();
    let erased = memory.erase(&EntityId::new(MAYA)).unwrap();
    assert_eq!(
        erased.snapshots, 1,
        "her episodes were erased from the old snapshot"
    );
    assert_eq!(memory.voice(on(31)).unwrap().sent, 4);
}
