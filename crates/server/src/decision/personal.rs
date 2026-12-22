//! A local summary of the user's own actions. Only the priority is stored.
//! Recompute counts from current versions, without loading message bodies.
use super::*;
use store::Db;

pub(super) fn profile(db: &Db, now: Time, all: &[situations::Situation]) -> Result<Value> {
    const WEEK: i64 = 7 * 86400;
    let from = now.0 - 4 * WEEK;
    let weeks = db.read_sql(|c| {
        let mut query = c.prepare(
            "SELECT (?1-o.at)/604800, count(*) FROM observed o
             WHERE o.at>?2 AND o.at<=?1 AND o.recorded_at<=?1 AND o.type='message'
             AND o.erased=0 AND o.deleted=0 AND json_type(o.fields,'$.is_from_self')='true'
             AND NOT EXISTS(SELECT 1 FROM observed v WHERE v.supersedes=o.id AND v.recorded_at<=?1)
             GROUP BY 1",
        )?;
        let mut counts = [0i64; 4];
        let mut rows = query.query([now.0, from])?;
        while let Some(row) = rows.next()? {
            counts[3 - row.get::<_, i64>(0)? as usize] = row.get(1)?;
        }
        Ok(counts)
    })?;
    let priority: String = if feedback::present(db, "personal_priority")? {
        db.read_sql(|c| {
            c.query_row(
                "SELECT priority FROM personal_priority WHERE id=1",
                [],
                |row| row.get(0),
            )
        })?
    } else {
        "auto".into()
    };
    let choices: Vec<_> = all
        .iter()
        .filter_map(|s| {
            let t = s.taken.as_ref()?;
            // A timeout or an inferred choice is not a stated preference.
            if t.by != situations::By::You || t.at.0 <= from || t.at > now {
                return None;
            }
            Some((s, t))
        })
        .collect();
    let mut roles = [0; 4];
    for (s, t) in &choices {
        let choice = s
            .choices
            .iter()
            .find(|c| Some(&c.choice) == t.choice.as_ref());
        let index = match choice.map(|c| &c.role) {
            Some(situations::Role::Move) => 0,
            Some(situations::Role::AskFirst) => 1,
            Some(situations::Role::DoNothing) => 2,
            None => 3,
        };
        roles[index] += 1;
    }
    let latest = choices.iter().max_by_key(|(_, t)| t.at).map(|(s, t)| {
        let label = s
            .choices
            .iter()
            .find(|c| Some(&c.choice) == t.choice.as_ref())
            .map(|c| c.words());
        json!({"id":s.id,"label":label,"at":t.at})
    });
    Ok(
        json!({"sent":weeks,"priority":priority,"choices":choices.len(),"latest":latest, "moves":roles[0],"asked":roles[1],"waited":roles[2],"other":roles[3]}),
    )
}

pub(super) async fn priority(State(s): State<Shared>, Json(goal): Json<String>) -> Response {
    read(s, move |s| {
        ensure!(matches!(goal.as_str(), "auto" | "follow_up" | "promises" | "review"), "Unknown priority");
        s.db().write_sql(|tx| {
            tx.execute("CREATE TABLE IF NOT EXISTS personal_priority(id INTEGER PRIMARY KEY CHECK(id=1),priority TEXT NOT NULL) STRICT", [])?;
            tx.execute("INSERT OR REPLACE INTO personal_priority VALUES(1,?)", [goal])?;
            Ok(())
        })?;
        s.events().publish("intake", json!({}));
        Ok(json!({"ok":true}))
    }).await
}
