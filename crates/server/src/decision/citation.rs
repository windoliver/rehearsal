//! Screen citations. A message can be read before the memory job has stored its
//! episode. Only the focused record view needs the message body.
use super::*;
use kernel::nouns::{Event, EventId};
use kernel::schema::records::MESSAGE;

pub(super) fn remembered(line: &memory::Line) -> Value {
    json!({"record": line.record, "from": line.from, "source": line.source, "at": line.at})
}

pub(crate) fn observed(e: &Event) -> Value {
    let field = |name: &str| e.fields.get(name).and_then(|v| v.as_text());
    if e.kind.as_str() == situations::TOOK {
        return json!({"from":"You", "source":"Decision", "at":e.at, "situation":field("situation")});
    }
    let from = if scoring::observe::is_from_self(e) {
        Some("You")
    } else {
        field("sender_id")
    };
    let source = intake::sources(e).into_iter().next();
    let mut label = json!({"at":e.at, "from":from, "source":source});
    if e.kind.as_str() == MESSAGE {
        label["record"] = json!(e.id);
    }
    label
}

/// How many characters of a message a card or a check-in quotes.
const QUOTED: usize = 240;

/// What a card quotes of a message: all of a short one, and of a longer one what it asks,
/// or how it starts. The citation opens the whole message.
pub(super) fn quoted(text: String) -> String {
    if text.chars().count() <= QUOTED {
        return text;
    }
    let ask = situations::asks::by_rule(&text).next().map(|a| a.sentence);
    crate::map::excerpt(ask.as_deref().unwrap_or(&text), QUOTED)
}

/// An unanswered ask points at the app's reading, which names the actual message.
/// Only follow a reference made by the app, and only within the current history.
pub(super) fn raised_by<'a>(events: &'a [Event], id: &EventId) -> Option<&'a Event> {
    let find = |key: &str| events.iter().find(|e| e.id.as_str() == key && !e.erased);
    let e = find(id.as_str())?;
    if e.fields.get("source").and_then(|v| v.as_text()) == Some(situations::APP_READING)
        && let Some(record) = e.fields.get("record").and_then(|v| v.as_text())
    {
        return find(record).filter(|e| e.kind.as_str() == MESSAGE);
    }
    Some(e)
}

/// Resolve only the requested messages. A run can cite many of them, but only
/// asks for labels. Standalone episodes have no observed row. If a row does
/// exist, its visibility takes precedence over any older episode.
pub(super) fn messages(
    db: &store::Db,
    ids: &[EventId],
    now: Time,
    with_text: bool,
) -> Result<Vec<Value>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    memory::Memory::open(db)?;
    let ids = serde_json::to_string(ids)?;
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT j.value, coalesce(l.at,o.at),
                coalesce(l.author, CASE WHEN json_extract(o.fields,'$.is_from_self') THEN 'me'
                    ELSE json_extract(o.fields,'$.sender_id') END),
                coalesce(l.source, CASE WHEN json_valid(json_extract(o.fields,'$.seen_via'))
                    THEN json_extract(json_extract(o.fields,'$.seen_via'),'$[0].source') END,
                    json_extract(o.fields,'$.source')),
                CASE WHEN ?3 THEN coalesce(l.text,json_extract(o.fields,'$.body_text')) END
             FROM json_each(?1) j
             LEFT JOIN observed o ON o.id=j.value
             LEFT JOIN memory_lines l ON l.rowid=(
                SELECT m.rowid FROM memory_lines m JOIN memory_episodes e ON e.id=m.episode
                WHERE m.record=j.value AND m.at<=?2 AND e.recorded_at<=?2
                ORDER BY e.recorded_at,m.n LIMIT 1)
             WHERE o.id IS NULL OR (o.type='message' AND o.at<=?2 AND o.recorded_at<=?2
                AND o.erased=0 AND o.deleted=0 AND NOT EXISTS
                  (SELECT 1 FROM observed v WHERE v.supersedes=o.id AND v.recorded_at<=?2))
             ORDER BY j.key",
        )?;
        q.query_map(store::rusqlite::params![ids, now.0, with_text], |r| {
            let Some(at) = r.get::<_, Option<i64>>(1)? else {
                return Ok(Value::Null);
            };
            let mut label = json!({"record":r.get::<_,String>(0)?, "at":Time(at),
                "from":r.get::<_,Option<String>>(2)?, "source":r.get::<_,Option<String>>(3)?});
            if with_text {
                label["text"] = json!(r.get::<_, Option<String>>(4)?);
            }
            Ok(label)
        })?
        .collect()
    })?)
}

pub(super) async fn record(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    read(s, move |s| {
        Ok(messages(s.db(), &[EventId::new(id)], s.now(), true)?
            .pop()
            .unwrap_or(Value::Null))
    })
    .await
}

#[test]
fn a_card_quotes_what_a_long_message_asks_and_all_of_a_short_one() {
    let news = "The north crates came on Monday and are stacked by the door. ".repeat(6);
    let short = "Two crates are still missing. Can you call the carrier?";
    assert_eq!(quoted(short.into()), short);
    let long = format!("Hi Sam,\n\n{news}\n\nCan you call the carrier about the last two?\n\nAna");
    assert_eq!(quoted(long), "Can you call the carrier about the last two?");
    let start: String = news.chars().take(QUOTED).collect();
    assert_eq!(quoted(news), start + "…");
}

#[test]
fn a_message_link_uses_current_evidence_even_before_memory_catches_up() {
    let dir = tempfile::tempdir().unwrap();
    let db = store::Db::create(dir.path()).unwrap();
    db.write_sql(|tx| tx.execute_batch(
        r#"INSERT INTO observed(id,type,at,recorded_at,entities,fields,supersedes,deleted) VALUES
            ('old','message',10,10,'[]','{"body_text":"first"}',NULL,0),
            ('edit','message',20,20,'[]','{"sender_id":"Maya","body_text":"second","source":"mail"}','old',0),
            ('gone','message',30,30,'[]','{}','edit',1),
            ('guide','document',10,10,'[]','{"body_text":"guide"}',NULL,0);"#
    )).unwrap();
    let old = EventId::new("old");
    let edit = EventId::new("edit");
    let read = |id, now| messages(&db, &[id], Time(now), true).unwrap();
    assert_eq!(read(old.clone(), 15)[0]["text"], "first");
    assert!(read(edit.clone(), 15).is_empty());
    assert!(read(old, 25).is_empty());
    let labels = messages(&db, std::slice::from_ref(&edit), Time(25), false).unwrap();
    assert_eq!(labels[0]["from"], "Maya");
    assert_eq!(labels[0]["source"], "mail");
    assert!(labels[0].get("text").is_none());
    assert_eq!(read(edit.clone(), 25)[0]["text"], "second");
    assert!(read(edit, 35).is_empty());
    assert!(read(EventId::new("guide"), 35).is_empty());
}
