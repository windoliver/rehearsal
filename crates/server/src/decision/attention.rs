//! Short, local review queue. Read from the current visible source versions and
//! intake revisions. Only opaque acknowledgment keys survive a review.
use super::*;
use intake::Profile;
use kernel::ledger::digest;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use store::Db;

#[derive(Serialize)]
pub(crate) struct Notice {
    pub(crate) token: String,
    entity: String,
    kind: String,
    name: String,
    reason: String,
    detail: String,
    at: Time,
    sample: Option<f64>,
    source: Option<String>,
    #[serde(skip)]
    rank: u8,
    #[serde(skip)]
    pub(crate) reviewed: bool,
}

impl Notice {
    pub(crate) fn reading(&self) -> serde_json::Value {
        json!({"direction":"Measurement", "at":self.at, "title":"Recorded measurement",
            "source":self.source, "body":self.detail})
    }

    /// Whether one of these records, by its row in the log, raised this update (#300).
    pub(crate) fn raised_by(&self, rows: &[i64]) -> bool {
        ["message", "source"].iter().any(|stream| {
            rows.iter()
                .any(|seq| self.token == digest(&(*stream, *seq, &self.entity)))
        })
    }

    fn new(
        p: &Profile,
        at: Time,
        stream: &str,
        seq: i64,
        rank: u8,
        reason: &str,
        detail: String,
    ) -> Self {
        let entity = p.entity.id.to_string();
        Self {
            token: digest(&(stream, seq, &entity)),
            entity,
            name: p.name.clone(),
            kind: p
                .entity
                .kind
                .as_str()
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .into(),
            at,
            rank,
            reviewed: false,
            reason: reason.into(),
            detail,
            sample: None,
            source: None,
        }
    }
}

// A literal, unique name and the complete unit are required. An ambiguous
// estimate in a note must never become a number on another entity's card.
fn measurement(text: &str, unit: &str) -> Option<f64> {
    let (number, rest) = text.split_once(char::is_whitespace)?;
    let value = number.parse::<f64>().ok()?;
    (value.is_finite()
        && rest.trim().trim_end_matches('.').to_lowercase() == unit.trim().to_lowercase())
    .then_some(value)
}

pub(crate) fn difference(old: &Profile, p: &Profile) -> Option<String> {
    if let (Some(a), Some(b)) = (&old.range, &p.range)
        && a != b
    {
        let mut changes = vec![b.param.clone()];
        if a.best != b.best {
            changes.push(format!("best {} → {}", a.best, b.best));
        }
        if (a.low, a.high) != (b.low, b.high) {
            changes.push(format!("range {}–{} → {}–{}", a.low, a.high, b.low, b.high));
        }
        if a.sure != b.sure {
            changes.push(format!(
                "confidence {}% → {}%",
                a.sure * 100.,
                b.sure * 100.
            ));
        }
        return Some(changes.join(" · "));
    }
    if old.statements != p.statements || old.closed != p.closed {
        return Some(
            "An observation changed. Check the evidence before your next decision.".into(),
        );
    }
    if let Some((a, b)) = old
        .links
        .iter()
        .zip(&p.links)
        .find(|(a, b)| a != b && a.label == b.label && a.to == b.to)
    {
        return Some(format!(
            "{} · {} {} → {} {}",
            a.label, a.direction, a.strength, b.direction, b.strength
        ));
    }
    let kept = |l: &intake::Link| {
        p.links
            .iter()
            .any(|new| new.to == l.to && new.label == l.label)
    };
    if let Some(gone) = old.links.iter().find(|l| !kept(l)) {
        return Some(format!("{} · removed", gone.label));
    }
    if old.links != p.links {
        return Some(
            "A connection changed. Check the direction and strength of its effect.".into(),
        );
    }
    if old.entity.stated != p.entity.stated || old.prediction != p.prediction {
        return Some(
            "The stated inputs changed. Check earlier comparisons before relying on them.".into(),
        );
    }
    None
}

// Constrain the local alert to a reviewed identifier on an open decision.
// Importing old history must not present it as a new reply.
fn handles<'a>(
    profiles: &'a [Profile],
    situations: &[situations::Situation],
    now: Time,
) -> BTreeMap<String, (&'a Profile, Time)> {
    let mut actors = BTreeMap::new();
    for p in profiles {
        for (key, value) in &p.entity.keys {
            if !matches!(key.as_str(), "handle" | "email" | "sender_id") {
                continue;
            }
            let handle = privacy::handle(value);
            if !handle.is_empty() {
                let owner = actors.entry(handle).or_insert(Some(p));
                if *owner != Some(p) {
                    *owner = None
                }
            }
        }
    }
    actors
        .into_iter()
        .filter_map(|(id, p)| {
            let p = p?;
            let first = situations
                .iter()
                .filter(|s| {
                    s.subject == p.entity.id
                        && matches!(
                            s.state,
                            situations::State::Raised | situations::State::Shown
                        )
                        && s.deadline >= now
                })
                .map(|s| s.raised_at)
                .min()?;
            Some((id, (p, first)))
        })
        .collect()
}

fn source_note(
    p: &Profile,
    line: &str,
    at: Time,
    seq: i64,
    source: &str,
    focus: Option<&str>,
) -> Option<Notice> {
    let (_, text) = line.split_once([':', '='])?;
    let text = text.trim();
    if text.is_empty()
        || focus.is_some_and(|id| id != p.entity.id.as_str())
        || p.entity.kind.as_str() == "people/person"
    {
        return None;
    }
    let mut n = if let Some(r) = &p.range {
        let value = measurement(text, &r.param)?;
        let outside = value < r.low || value > r.high;
        let mut n = Notice::new(
            p,
            at,
            "source",
            seq,
            if outside { 0 } else { 1 },
            if outside {
                "Outside the range"
            } else {
                "New measurement"
            },
            format!(
                "{} · {} → {} suggested · current range {}–{}",
                r.param, r.best, value, r.low, r.high
            ),
        );
        n.sample = Some(value);
        n
    } else {
        Notice::new(
            p,
            at,
            "source",
            seq,
            3,
            "New context",
            "A source mentions this name. Check the context before changing the card.".into(),
        )
    };
    if focus.is_some() {
        n.detail = line.trim().chars().take(240).collect();
        n.source = Some(source.to_owned());
    }
    Some(n)
}

const CHANGED: &str = "Model updated";

pub(crate) fn list(
    db: &Db,
    now: Time,
    focus: Option<&str>,
    pending: &[situations::Situation],
) -> Result<Vec<Notice>> {
    let mut out = every(db, now, focus, pending)?;
    out.truncate(20);
    Ok(out)
}

/// Mark every model change listed so far reviewed, as Today's button does, so that
/// Today lists only later ones. Evidence from sources stays listed. A set-up, such as
/// the launcher's example, is a starting point rather than a change. Returns how many.
pub(crate) fn review_changes(db: &Db, now: Time) -> Result<usize> {
    let tokens: Vec<String> = every(db, now, None, &[])?
        .into_iter()
        .filter(|n| n.reason == CHANGED)
        .map(|n| n.token)
        .collect();
    for some in tokens.chunks(20) {
        acknowledge(db, now, some)?;
    }
    Ok(tokens.len())
}

pub(super) fn every(
    db: &Db,
    now: Time,
    focus: Option<&str>,
    pending: &[situations::Situation],
) -> Result<Vec<Notice>> {
    if !super::feedback::present(db, "intake_versions")? {
        return Ok(vec![]);
    }
    let from = now.0 - 7 * 86400;
    let seen: BTreeSet<String> = if super::feedback::present(db, "decision_seen")? {
        db.read_sql(|c| {
            c.prepare("SELECT token FROM decision_seen WHERE at >= ?")?
                .query_map([from], |r| r.get(0))?
                .collect()
        })?
    } else {
        BTreeSet::new()
    };
    let profiles: Vec<(i64, i64, String, Option<String>)> = db.read_sql(|c| {
        c.prepare("SELECT v.seq,v.recorded_at,v.body,
          (SELECT p.body FROM intake_versions p WHERE p.object=v.object AND p.seq<v.seq ORDER BY p.seq DESC LIMIT 1)
          FROM entities e JOIN intake_versions v ON v.seq=(SELECT max(seq) FROM intake_versions WHERE object='entity:'||e.id AND recorded_at<=?1)
          WHERE e.erased=0 AND e.id IS NOT NULL")?
        .query_map([now.0], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?.collect()
    })?;
    let mut out = Vec::new();
    let mut current = Vec::new();
    for (seq, at, body, prior) in profiles {
        let Ok(p) = serde_json::from_str::<Profile>(&body) else {
            continue;
        };
        if focus.is_none()
            && at >= from
            && let Some(old) = prior.and_then(|prev| serde_json::from_str(&prev).ok())
            && let Some(detail) = difference(&old, &p)
        {
            let n = Notice::new(&p, Time(at), "profile", seq, 2, CHANGED, detail);
            if !seen.contains(&n.token) {
                out.push(n);
            }
        }
        current.push(p);
    }
    // Identical display names block free-text matches only. A unique
    // reviewed handle still identifies its owner.
    let actors = handles(&current, pending, now);
    let mut names = BTreeMap::new();
    for p in &current {
        let name = p.name.trim().to_lowercase();
        names
            .entry(name)
            .and_modify(|v| *v = None)
            .or_insert(Some(p));
    }
    if names.is_empty() {
        return Ok(out);
    }
    // Match labeled lines in one pass over recent records. Keep free text off
    // Today, and never treat imported guidance or generated runs as observations.

    let latest = db.read_sql(|c| {
        let mut query = c.prepare(
            "WITH recent AS MATERIALIZED (
               SELECT o.seq FROM observed o
               WHERE o.recorded_at BETWEEN ?1 AND ?2 AND o.erased=0 AND o.deleted=0
                 AND o.type IN ('message','document')
                 AND NOT EXISTS (SELECT 1 FROM observed v WHERE v.supersedes=o.id AND v.recorded_at<=?2)
               ORDER BY o.recorded_at DESC,o.seq DESC LIMIT 512
             )
             SELECT o.seq,recorded_at,substr(json_extract(fields,'$.body_text'),1,16385),
               CASE WHEN o.type='message' AND json_extract(fields,'$.is_from_self')=0
               THEN json_extract(fields,'$.sender_id') END,at,
               coalesce(CASE WHEN json_valid(json_extract(fields,'$.seen_via'))
                 THEN json_extract(json_extract(fields,'$.seen_via'),'$[0].source') END,
                 json_extract(fields,'$.source'),type)
             FROM recent JOIN observed o ON recent.seq=o.seq
             WHERE json_type(fields,'$.body_text')='text'
             ORDER BY recorded_at DESC,o.seq DESC",
        )?;
        let mut rows = query.query([from, now.0])?;
        let mut latest = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let at = Time(row.get(1)?);
            if let Some(sender) = row.get::<_, Option<String>>(3)?
                && let Some((p, raised)) = actors.get(&privacy::handle(&sender))
                && (raised.0..=now.0).contains(&row.get::<_,i64>(4)?)
            {
                latest.entry(p.entity.id.to_string()).or_insert_with(|| Notice::new(
                    p, at, "message", seq, 1, "New message",
                    "New evidence for an open decision. Check the exchange before relying on the earlier comparison.".into(),
                ));
            }
            let body: String = row.get(2)?;
            let text = if body.chars().nth(16384).is_some() {
                body.rsplit_once('\n').map_or("", |(whole, _)| whole)
            } else { &body };
            for line in text.lines() {
                let Some((label, _)) = line.split_once([':', '=']) else { continue };
                let Some(Some(p)) = names.get(&label.trim().to_lowercase()) else { continue };
                let id = p.entity.id.as_str();
                if latest.contains_key(id) { continue }
                if let Some(n) = source_note(p, line, at, seq, &row.get::<_, String>(5)?, focus) {
                    latest.insert(id.to_owned(), n);
                }
            }
        }
        Ok(latest)
    })?;
    for mut n in latest.into_values() {
        n.reviewed = seen.contains(&n.token);
        if n.reviewed {
            let Some(value) = n.sample else { continue };
            if focus.is_none() {
                // Keep a single pending change, with the source value for comparison.
                if let Some(change) = out.iter_mut().find(|c| c.entity == n.entity) {
                    change.detail.push_str(&format!(" · recorded {value}"));
                }
                continue;
            }
        }
        // On a card, reviewing a measurement retires its prompt, not the reading.
        // Read it from the same bounded, current source versions on every request.
        out.push(n);
    }
    out.sort_by_key(|n| (n.rank, std::cmp::Reverse(n.at)));
    Ok(out)
}

pub(crate) fn acknowledge(db: &Db, now: Time, tokens: &[String]) -> Result<()> {
    ensure!(
        (1..=20).contains(&tokens.len())
            && tokens
                .iter()
                .all(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())),
        "Invalid review selection"
    );
    db.write_sql(|tx| {
        tx.execute("CREATE TABLE IF NOT EXISTS decision_seen(token TEXT PRIMARY KEY, at INTEGER NOT NULL) STRICT",[])?;
        tx.execute("DELETE FROM decision_seen WHERE at < ?",[now.0-7*86400])?;
        for token in tokens {
            tx.execute("INSERT OR IGNORE INTO decision_seen VALUES (?,?)",store::rusqlite::params![token,now.0])?;
        }
        Ok(())
    })?;
    Ok(())
}

pub(super) async fn mark(State(s): State<Shared>, Json(tokens): Json<Vec<String>>) -> Response {
    read(s, move |s| {
        acknowledge(s.db(), s.now(), &tokens)?;
        s.events().publish("intake", json!({}));
        Ok(json!({"ok":true}))
    })
    .await
}
