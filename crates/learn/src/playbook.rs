//! The playbook (Builds 6, 13; design §07 "Playbook", §02 "Playbook · lessons with their
//! record"). A lesson is a line, "when X, do Y" or "when X, expect Y", with its origin
//! (your own scored decisions, a text you gave, or the model) and two counts: the
//! forecasts it was used in that beat their baseline, and those that did worse.
//!
//! - An edit to a lesson is a small delta, never a rewrite: it may change at most 30% of
//!   the longer text's words (and at least one word). Every version is kept.
//! - A use is counted once, when the forecast it was used in settles and is scored:
//!   helped when it scored better than the person's own past frequency, harmed when worse.
//! - A lesson is judged as a guide point is, by [`scoring::ledger::retired`]: once it has
//!   ten scored uses, it is retired when harmed outnumber helped among ten in a row. Fewer
//!   are too few to judge. A retired lesson keeps its counts and its versions; it is no
//!   longer offered and cannot be edited or used.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use kernel::ledger::digest;
use kernel::nouns::{ForecastId, Time};
use scoring::ledger::{Ledger, PAST_FREQUENCY, retired};
use store::rusqlite::{OptionalExtension, params};

use crate::{Learn, LearnError, Result};

/// Where a lesson came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Your own scored decisions.
    Ledger,
    /// A text you gave or named.
    Text,
    /// The model, not checked.
    Model,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Origin::Ledger => "ledger",
            Origin::Text => "text",
            Origin::Model => "model",
        }
    }

    fn parse(s: &str) -> Result<Origin> {
        match s {
            "ledger" => Ok(Origin::Ledger),
            "text" => Ok(Origin::Text),
            "model" => Ok(Origin::Model),
            other => Err(LearnError::Store(format!("a lesson's origin: {other}"))),
        }
    }
}

/// A lesson as it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Lesson {
    pub id: String,
    pub version: u32,
    pub text: String,
    pub origin: Origin,
    pub retired: bool,
    pub helped: u32,
    pub harmed: u32,
    /// Its uses scored so far: helped, harmed and even.
    pub scored: u32,
    pub at: Time,
    pub retired_at: Option<Time>,
}

/// What crediting a settled use did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Credited {
    pub helped: usize,
    pub harmed: usize,
    pub even: usize,
    /// Lessons retired by these counts.
    pub retired: Vec<String>,
}

/// How many words change from `a` to `b`: the edit distance over words.
fn words_changed(a: &str, b: &str) -> usize {
    let a: Vec<&str> = a.split_whitespace().collect();
    let b: Vec<&str> = b.split_whitespace().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, wa) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, wb) in b.iter().enumerate() {
            let here = row[j + 1];
            row[j + 1] = if wa == wb {
                prev
            } else {
                1 + prev.min(row[j]).min(row[j + 1])
            };
            prev = here;
        }
    }
    row[b.len()]
}

type LessonRow = (
    String,
    u32,
    String,
    String,
    String,
    u32,
    u32,
    u32,
    i64,
    Option<i64>,
);

fn lesson_of(r: LessonRow) -> Result<Lesson> {
    Ok(Lesson {
        id: r.0,
        version: r.1,
        text: r.2,
        origin: Origin::parse(&r.3)?,
        retired: r.4 == "retired",
        helped: r.5,
        harmed: r.6,
        scored: r.7,
        at: Time(r.8),
        retired_at: r.9.map(Time),
    })
}

const COLUMNS: &str = "id, version, text, origin, state, helped, harmed,
    (SELECT count(*) FROM learn_lesson_uses u WHERE u.lesson = l.id AND u.counted IS NOT NULL),
    at, retired_at FROM learn_lessons l";

impl Learn<'_> {
    /// Add a lesson. Its id is drawn from its text, origin and time.
    pub fn add_lesson(&self, text: &str, origin: Origin, now: Time) -> Result<String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(LearnError::Invalid("a lesson needs words".into()));
        }
        let id = format!("lesson-{}", &digest(&(text, origin.name(), now.0))[..12]);
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO learn_lessons (id, version, text, origin, state, at)
                 VALUES (?1, 1, ?2, ?3, 'active', ?4)",
                params![id, text, origin.name(), now.0],
            )?;
            tx.execute(
                "INSERT INTO learn_lesson_versions (lesson, version, text, at)
                 VALUES (?1, 1, ?2, ?3)",
                params![id, text, now.0],
            )
        })?;
        Ok(id)
    }

    pub fn lesson(&self, id: &str) -> Result<Option<Lesson>> {
        let row: Option<LessonRow> = self.db.read_sql(|c| {
            c.query_row(&format!("SELECT {COLUMNS} WHERE id = ?1"), [id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            })
            .optional()
        })?;
        row.map(lesson_of).transpose()
    }

    /// Every lesson, retired ones with their counts too.
    pub fn lessons(&self) -> Result<Vec<Lesson>> {
        let rows: Vec<LessonRow> = self.db.read_sql(|c| {
            let mut q = c.prepare(&format!("SELECT {COLUMNS} ORDER BY at, id"))?;
            q.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            })?
            .collect()
        })?;
        rows.into_iter().map(lesson_of).collect()
    }

    /// The lessons that may be offered: those not retired.
    pub fn offered(&self) -> Result<Vec<Lesson>> {
        Ok(self.lessons()?.into_iter().filter(|l| !l.retired).collect())
    }

    /// The texts a lesson has had, oldest first.
    pub fn lesson_versions(&self, id: &str) -> Result<Vec<(u32, String)>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT version, text FROM learn_lesson_versions WHERE lesson = ?1
                 ORDER BY version",
            )?;
            q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?)
    }

    /// Edit a lesson by a small delta. Refused when it would change more than the
    /// allowed share of its words, when it changes nothing, or when the lesson is retired.
    pub fn edit_lesson(&self, id: &str, text: &str, now: Time) -> Result<u32> {
        let lesson = self
            .lesson(id)?
            .ok_or_else(|| LearnError::Invalid(format!("no lesson {id}")))?;
        if lesson.retired {
            return Err(LearnError::Refused(format!("lesson {id} is retired")));
        }
        let text = text.trim();
        let changed = words_changed(&lesson.text, text);
        let longer = lesson
            .text
            .split_whitespace()
            .count()
            .max(text.split_whitespace().count());
        let allowed = ((longer as f64 * self.rules.delta).floor() as usize).max(1);
        if changed == 0 {
            return Err(LearnError::Refused("the edit changes nothing".into()));
        }
        if changed > allowed {
            return Err(LearnError::Refused(format!(
                "an edit is a small delta: it changes {changed} words, and may change {allowed}"
            )));
        }
        let version = lesson.version + 1;
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE learn_lessons SET version = ?2, text = ?3 WHERE id = ?1",
                params![id, version, text],
            )?;
            tx.execute(
                "INSERT INTO learn_lesson_versions (lesson, version, text, at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, version, text, now.0],
            )
        })?;
        Ok(version)
    }

    /// Record that a forecast drew on a lesson. Counted when it settles.
    pub fn used(&self, lesson: &str, forecast: &ForecastId, now: Time) -> Result<()> {
        let l = self
            .lesson(lesson)?
            .ok_or_else(|| LearnError::Invalid(format!("no lesson {lesson}")))?;
        if l.retired {
            return Err(LearnError::Refused(format!("lesson {lesson} is retired")));
        }
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO learn_lesson_uses (lesson, forecast, at)
                 VALUES (?1, ?2, ?3)",
                params![lesson, forecast.as_str(), now.0],
            )
        })?;
        Ok(())
    }

    /// Count each use whose forecast has settled and been scored, and retire the lessons
    /// whose last ten scored uses harmed more than they helped.
    pub fn credit(&self, ledger: &Ledger, now: Time) -> Result<Credited> {
        let open: Vec<(String, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT lesson, forecast FROM learn_lesson_uses WHERE counted IS NULL
                 ORDER BY at, lesson, forecast",
            )?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        })?;
        let mut out = Credited::default();
        for (lesson, forecast) in open {
            let id = ForecastId::new(forecast.clone());
            let Some(row) = ledger.current_before(&id, Time(now.0 + 1)) else {
                continue;
            };
            let Some(score) = ledger.score_of(&row.id) else {
                continue;
            };
            let Some(past) = score.baselines.get(PAST_FREQUENCY) else {
                continue;
            };
            // Keep the existing tolerance for binary64 scores only.
            let order = match (score.value.as_number(), past.as_number()) {
                (Some(a), Some(b)) if a >= b - 1e-12 && a <= b + 1e-12 => std::cmp::Ordering::Equal,
                _ => match score.value.partial_cmp(past) {
                    Some(order) => order,
                    None => continue,
                },
            };
            let counted = if order.is_lt() {
                out.helped += 1;
                "helped"
            } else if order.is_gt() {
                out.harmed += 1;
                "harmed"
            } else {
                out.even += 1;
                "even"
            };
            self.db.write_sql(|tx| {
                tx.execute(
                    "UPDATE learn_lesson_uses SET counted = ?3 WHERE lesson = ?1 AND forecast = ?2",
                    params![lesson, forecast, counted],
                )?;
                match counted {
                    "helped" => tx.execute(
                        "UPDATE learn_lessons SET helped = helped + 1 WHERE id = ?1",
                        [&lesson],
                    ),
                    "harmed" => tx.execute(
                        "UPDATE learn_lessons SET harmed = harmed + 1 WHERE id = ?1",
                        [&lesson],
                    ),
                    _ => Ok(0),
                }
            })?;
        }
        // Judge each lesson in use as a guide point is judged: its scored uses in the order
        // they were scored.
        let judged: Vec<(String, String, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT u.lesson, u.forecast, u.counted FROM learn_lesson_uses u
                 JOIN learn_lessons l ON l.id = u.lesson
                 WHERE l.state = 'active' AND u.counted IS NOT NULL",
            )?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })?;
        let mut uses = BTreeMap::<String, Vec<(Time, String, Ordering)>>::new();
        for (lesson, forecast, counted) in judged {
            let id = ForecastId::new(forecast.clone());
            let Some(score) = ledger
                .current_before(&id, Time(now.0 + 1))
                .and_then(|row| ledger.score_of(&row.id))
            else {
                continue;
            };
            let order = match counted.as_str() {
                "helped" => Ordering::Less,
                "harmed" => Ordering::Greater,
                _ => Ordering::Equal,
            };
            uses.entry(lesson)
                .or_default()
                .push((score.recorded_at, forecast, order));
        }
        let retire: Vec<String> = uses
            .into_iter()
            .filter_map(|(lesson, mut uses)| {
                uses.sort();
                retired(&uses.iter().map(|u| u.2).collect::<Vec<_>>()).then_some(lesson)
            })
            .collect();
        for id in &retire {
            self.db.write_sql(|tx| {
                tx.execute(
                    "UPDATE learn_lessons SET state = 'retired', retired_at = ?2 WHERE id = ?1",
                    params![id, now.0],
                )
            })?;
        }
        out.retired = retire;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::words_changed;

    #[test]
    fn words_changed_counts_word_edits() {
        assert_eq!(
            words_changed("when a date slips, say so", "when a date slips, say so"),
            0
        );
        assert_eq!(
            words_changed("when a date slips, say so", "when a date slips, say it"),
            1
        );
        assert_eq!(words_changed("a b c", "a c"), 1);
        assert_eq!(words_changed("a b c", "x y z w"), 4);
    }
}
