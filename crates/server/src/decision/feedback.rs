//! Attribute changes by the settlement, forecast or cited evidence that
//! actually moved a row. Sharing a subject or date is insufficient.
use super::*;
use crate::views::{Part, Words};
use std::collections::BTreeMap;
use store::{
    Db,
    rusqlite::{OptionalExtension, params},
};

pub(super) fn present(db: &Db, table: &str) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name=?)",
            [table],
            |r| r.get(0),
        )
    })?)
}

/// How your last choice was detected. `yours`: named in your words when you wrote them,
/// for the screen. The terminal and an agent read it in the pack's.
pub(crate) fn detection(db: &Db, now: Time, yours: bool) -> Result<Option<Words>> {
    if !situations::present(db)? {
        return Ok(None);
    }
    let last: Option<(Option<String>, String, i64)> = db.read_sql(|c| {
        c.query_row(
            "SELECT COALESCE((SELECT COALESCE(IIF(?2,json_extract(item.value,'$.said'),NULL),json_extract(item.value,'$.about'))
                FROM advisor_situations s, json_each(s.body,'$.choices') item
                WHERE s.id=d.situation AND json_extract(item.value,'$.choice')=d.choice), d.choice),
                d.by,d.at FROM advisor_decisions d
                WHERE d.at<=?1 ORDER BY d.at DESC,d.rowid DESC LIMIT 1",
            (now.0, yours),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
    })?;
    Ok(last.map(|(choice, by, at)| {
        let why = match by.as_str() {
            "message" => "Your sent message matched exactly one choice at 80% confidence or higher in this thread before the deadline.",
            "deadline" => "The deadline passed without a match, so the choice was do nothing.",
            _ => "You confirmed this choice in the app.",
        };
        let choice = choice.unwrap_or_else(|| "Other".into());
        Words::Parts(vec![Part::At { at: Time(at) }, format!(" · {choice}. {why}").into()])
    }))
}

pub(crate) fn changes(
    db: &Db,
    ledger: &Ledger,
    groups: &[usize],
    now: Time,
) -> Result<BTreeMap<String, String>> {
    let mut changes = BTreeMap::<String, Vec<String>>::new();
    let mut settlements = vec![];
    let mut forecast_rows = BTreeMap::new();
    for &i in groups {
        let f = &ledger.forecasts()[i];
        settlements.extend(ledger.settlements(&f.id).iter().map(|s| s.id.as_str()));
        if let Some(s) = ledger.current(&f.id) {
            forecast_rows.insert(f.id.as_str(), s.id.as_str());
        }
    }
    if settlements.is_empty() {
        return Ok(BTreeMap::new());
    }
    if present(db, "memory_steps")? {
        let ids = serde_json::to_string(&settlements)?;
        let edits = present(db, "learn_edits")?;
        let rows: Vec<(String, String, String, u32, String, Option<u32>)> = db.read_sql(|c| {
            let extra = if edits {
                "(SELECT e.version FROM learn_edits e,json_each(e.evidence) j
                    WHERE e.belief=m.belief AND j.value=m.record
                      AND e.version IS NOT NULL AND e.at<=?2
                    ORDER BY e.at LIMIT 1)"
            } else {
                "NULL"
            };
            let mut q = c.prepare(&format!(
                "SELECT m.row,a.about,a.behaviour,m.version,m.kind,{extra}
                FROM memory_steps m JOIN memory_claims a USING(belief)
                WHERE m.row IN (SELECT value FROM json_each(?1)) AND m.kind!='explained' AND m.recorded_at<=?2"
            ))?;
            q.query_map(params![ids, now.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect()
        })?;
        for (row, about, text, v, kind, card) in rows {
            let items = changes.entry(row).or_default();
            let action = if kind == "compensate" {
                "reversed"
            } else {
                "updated"
            };
            items.push(format!("{about} · {action} belief v{v} · {text}"));
            if let Some(n) = card {
                items.push(format!("Card v{n}"));
            }
        }
    }
    if present(db, "learn_assumed_proposals")? {
        let rows: Vec<(String, String, String)> = db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT json_extract(j.value,'$.forecast'),p.entity,p.behaviour
                FROM learn_assumed_proposals p,json_each(p.misses) j
                WHERE p.state='accepted' AND p.decided_at<=?",
            )?;
            q.query_map([now.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })?;
        for (forecast, entity, behaviour) in rows {
            if let Some(&row) = forecast_rows.get(forecast.as_str()) {
                changes
                    .entry(row.into())
                    .or_default()
                    .push(format!("{entity} · prior for {behaviour}"));
            }
        }
    }
    Ok(changes
        .into_iter()
        .map(|(id, parts)| (id, parts.join(" · ")))
        .collect())
}

/// What changed in the last seven days, each by the name on its card: `names` holds the
/// reviewed names by entity id, and `text` words a forecast's question.
pub(super) fn week(
    db: &Db,
    ledger: &Ledger,
    now: Time,
    names: &BTreeMap<String, String>,
    text: &dyn Fn(&kernel::questions::Question) -> String,
) -> Result<Vec<Words>> {
    let from = now.0 - 7 * 86400;
    let name = |id: &str| names.get(id).map_or(id, String::as_str).to_owned();
    let said: Vec<(String, String, String)> = db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT a.about, a.behaviour, m.why
            FROM memory_changes m JOIN memory_claims a USING(belief)
            WHERE m.recorded_at BETWEEN ? AND ? ORDER BY m.recorded_at DESC",
        )?;
        q.query_map(params![from, now.0], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect()
    })?;
    let mut changes: Vec<Words> = said
        .into_iter()
        .map(|(about, behaviour, why)| {
            Words::from(format!("{} · {behaviour} · {why}", name(&about)))
        })
        .collect();
    for correction in ledger
        .corrections()
        .iter()
        .filter(|c| c.recorded_at.0 >= from)
    {
        if let Some(f) = ledger
            .forecasts()
            .iter()
            .find(|f| f.id == correction.forecast)
        {
            let what = format!(
                "{} · {} · corrected ",
                name(f.question.subject.as_str()),
                text(&f.question)
            );
            let at = correction.recorded_at;
            changes.push(Words::Parts(vec![what.into(), Part::At { at }]));
        }
    }
    Ok(changes)
}

#[test]
fn a_detected_choice_describes_the_message_without_its_storage_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let key = "a".repeat(64);
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE advisor_plans(id);
            CREATE TABLE advisor_triggers(id);
            CREATE TABLE advisor_situations(id,body);
            CREATE TABLE advisor_decisions(situation,choice,by,record,at);",
        )?;
        tx.execute(
            "INSERT INTO advisor_decisions VALUES('s',null,'message',?,10)",
            [&key],
        )
    })
    .unwrap();
    let line = detection(&db, Time(20), true).unwrap().unwrap();
    let line = serde_json::to_string(&line).unwrap();
    assert!(
        line.contains("sent message") && !line.contains(&key),
        "{line}"
    );
}

// Today's "Corrected this week" read "maya · Replied that afternoon · you stated it".
#[test]
fn a_change_this_week_names_its_entity_rather_than_its_id() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE memory_claims(belief, about, behaviour);
            CREATE TABLE memory_changes(belief, why, recorded_at);
            INSERT INTO memory_claims VALUES('b1', 'maya', 'Replied that afternoon');
            INSERT INTO memory_changes VALUES('b1', 'you stated it', 100);",
        )
    })
    .unwrap();
    let names = BTreeMap::from([("maya".to_owned(), "Maya".to_owned())]);
    let lines = week(&db, &Ledger::default(), Time(200), &names, &|q| {
        q.template.to_string()
    })
    .unwrap();
    assert_eq!(
        serde_json::to_value(&lines).unwrap(),
        serde_json::json!(["Maya · Replied that afternoon · you stated it"])
    );
}
