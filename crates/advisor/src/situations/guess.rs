//! Your own guess before the shares (#257).
//!
//! With the Ledger's switch on, Compare asks one question before it shows the shares of
//! a yes or no goal: how likely you think the outcome is, with five plain answers and a
//! skip. The answer is kept here, one per situation, and cannot be changed. A guess is
//! refused once the situation's shares have been shown, whatever the switch said then.
//!
//! A guess is never a row of the ledger, so it never feeds the simulation: no anchor, no
//! baseline and no track record reads it. When you take a choice, [`paired`] finds the
//! forecast the simulation committed for the same question, and `scoring::guesses`
//! scores your guess beside it when that question settles.

use kernel::engine::World;
use kernel::ledger::Forecast;
use kernel::nouns::{QuestionTemplateId, Time};
use kernel::questions::{AnswerShape, Distribution};
use scoring::ledger::Ledger;
use serde::Serialize;
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

use super::{Error, Result, tables};
use crate::runs::Shown;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS advisor_guesses (
    situation TEXT PRIMARY KEY,
    question TEXT NOT NULL,
    outcome TEXT NOT NULL,
    answer TEXT NOT NULL,
    made_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS advisor_shares_shown (
    situation TEXT PRIMARY KEY,
    at INTEGER NOT NULL
) STRICT;
";

/// Your answer: how likely you think the outcome is, or a skip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    VeryUnlikely,
    Unlikely,
    Even,
    Likely,
    VeryLikely,
    Skip,
}

impl Answer {
    pub const ALL: [Answer; 6] = [
        Answer::VeryUnlikely,
        Answer::Unlikely,
        Answer::Even,
        Answer::Likely,
        Answer::VeryLikely,
        Answer::Skip,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Answer::VeryUnlikely => "very_unlikely",
            Answer::Unlikely => "unlikely",
            Answer::Even => "even",
            Answer::Likely => "likely",
            Answer::VeryLikely => "very_likely",
            Answer::Skip => "skip",
        }
    }

    pub fn parse(name: &str) -> Option<Answer> {
        Answer::ALL.into_iter().find(|a| a.name() == name)
    }

    /// As the question offers it.
    pub fn words(self) -> &'static str {
        match self {
            Answer::VeryUnlikely => "Very unlikely",
            Answer::Unlikely => "Unlikely",
            Answer::Even => "About even",
            Answer::Likely => "Likely",
            Answer::VeryLikely => "Very likely",
            Answer::Skip => "Skip",
        }
    }

    /// The chance it stands for; none for a skip.
    pub fn chance(self) -> Option<f64> {
        match self {
            Answer::VeryUnlikely => Some(0.1),
            Answer::Unlikely => Some(0.3),
            Answer::Even => Some(0.5),
            Answer::Likely => Some(0.7),
            Answer::VeryLikely => Some(0.9),
            Answer::Skip => None,
        }
    }
}

/// One situation's answer.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Guess {
    pub situation: String,
    /// The question asked about, and the outcome its chance is of.
    pub question: QuestionTemplateId,
    pub outcome: String,
    pub answer: Answer,
    pub made_at: Time,
}

impl Guess {
    /// What you said over the question's two outcomes; none for a skip.
    pub fn said(&self, outcomes: &[String]) -> Option<Distribution> {
        let p = self.answer.chance()?;
        if outcomes.len() != 2 || !outcomes.contains(&self.outcome) {
            return None;
        }
        Some(Distribution::Outcomes(
            outcomes
                .iter()
                .map(|o| (o.clone(), if *o == self.outcome { p } else { 1.0 - p }))
                .collect(),
        ))
    }
}

/// The question a comparison asks your guess about: its goal, when that is a question of
/// two named outcomes.
pub fn question(world: &World, shown: &Shown) -> Option<(QuestionTemplateId, String)> {
    let lead = &shown.lead;
    let q = world.schema.questions.get(&lead.question)?;
    match &q.answer {
        AnswerShape::Outcomes(names) if names.len() == 2 && names.contains(&lead.outcome) => {
            Some((lead.question.clone(), lead.outcome.clone()))
        }
        _ => None,
    }
}

fn present(db: &Db) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 2 FROM sqlite_schema WHERE type = 'table' AND name IN
             ('advisor_guesses', 'advisor_shares_shown')",
            [],
            |r| r.get(0),
        )
    })?)
}

fn make(db: &Db) -> Result<()> {
    if !present(db)? {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, String, String, i64)> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

fn guess(
    (situation, question, outcome, answer, made_at): (String, String, String, String, i64),
) -> Result<Guess> {
    Ok(Guess {
        situation,
        question: QuestionTemplateId::new(&question),
        outcome,
        answer: Answer::parse(&answer)
            .ok_or_else(|| Error::Store(format!("a saved guess reads `{answer}`")))?,
        made_at: Time(made_at),
    })
}

/// The situation's answer, if one is saved.
pub fn of(db: &Db, situation: &str) -> Result<Option<Guess>> {
    if !present(db)? {
        return Ok(None);
    }
    db.read_sql(|c| {
        c.query_row(
            "SELECT situation, question, outcome, answer, made_at FROM advisor_guesses
             WHERE situation = ?1",
            [situation],
            row,
        )
        .optional()
    })?
    .map(guess)
    .transpose()
}

/// Every saved answer, oldest first.
pub fn all(db: &Db) -> Result<Vec<Guess>> {
    if !present(db)? {
        return Ok(Vec::new());
    }
    db.read_sql(|c| {
        c.prepare(
            "SELECT situation, question, outcome, answer, made_at FROM advisor_guesses
             ORDER BY made_at, situation",
        )?
        .query_map([], row)?
        .collect::<rusqlite::Result<Vec<_>>>()
    })?
    .into_iter()
    .map(guess)
    .collect()
}

/// When the situation's shares were first shown, if they were.
pub fn shown_at(db: &Db, situation: &str) -> Result<Option<Time>> {
    if !present(db)? {
        return Ok(None);
    }
    Ok(db
        .read_sql(|c| {
            c.query_row(
                "SELECT at FROM advisor_shares_shown WHERE situation = ?1",
                [situation],
                |r| r.get(0),
            )
            .optional()
        })?
        .map(Time))
}

/// Note that the situation's shares were shown at `at`. The first time stands.
pub fn mark_shown(db: &Db, situation: &str, at: Time) -> Result<()> {
    if shown_at(db, situation)?.is_some() {
        return Ok(());
    }
    make(db)?;
    db.write_sql(|tx| {
        tx.execute(
            "INSERT OR IGNORE INTO advisor_shares_shown (situation, at) VALUES (?1, ?2)",
            params![situation, at.0],
        )
    })?;
    Ok(())
}

/// Save your answer for the situation, about `question` and its `outcome`. Refused when
/// one is already saved, or once its shares were shown; then nothing is written.
pub fn save(
    db: &Db,
    situation: &str,
    question: &QuestionTemplateId,
    outcome: &str,
    answer: Answer,
    at: Time,
) -> Result<Guess> {
    make(db)?;
    let refused = db.write_sql(|tx| {
        let saved: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM advisor_guesses WHERE situation = ?1)",
            [situation],
            |r| r.get(0),
        )?;
        if saved {
            return Ok(Some(
                "Your guess for this decision is already saved. It cannot be changed.",
            ));
        }
        let shown: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM advisor_shares_shown WHERE situation = ?1)",
            [situation],
            |r| r.get(0),
        )?;
        if shown {
            return Ok(Some(
                "The shares were already shown, so a guess now would lean on them. It was not saved.",
            ));
        }
        tx.execute(
            "INSERT INTO advisor_guesses (situation, question, outcome, answer, made_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![situation, question.as_str(), outcome, answer.name(), at.0],
        )?;
        Ok(None)
    })?;
    if let Some(why) = refused {
        return Err(Error::Refused(why.to_owned()));
    }
    Ok(Guess {
        situation: situation.to_owned(),
        question: question.clone(),
        outcome: outcome.to_owned(),
        answer,
        made_at: at,
    })
}

/// Each guess that is not a skip, paired with the forecast the simulation committed for
/// its question when the choice was taken. A guess whose choice was not taken, or whose
/// choice does not forecast its question, has none and is left out.
pub fn paired(db: &Db, ledger: &Ledger) -> Result<Vec<scoring::guesses::Guess>> {
    let mut out = Vec::new();
    for g in all(db)? {
        if g.answer.chance().is_none() {
            continue;
        }
        let Some(s) = tables::one(db, &g.situation)? else {
            continue;
        };
        let committed = |f: &&Forecast| s.committed.contains(&f.id);
        let Some(f) = ledger
            .forecasts()
            .iter()
            .filter(committed)
            .find(|f| f.question.template == g.question)
        else {
            continue;
        };
        let AnswerShape::Outcomes(names) = &f.question.answer else {
            continue;
        };
        if let Some(said) = g.said(names) {
            out.push(scoring::guesses::Guess {
                forecast: f.id.clone(),
                said,
            });
        }
    }
    Ok(out)
}
