//! Match citations against a single section, including points already reviewed.
//! Only the interpretation belongs to the agent. The document supplies the headings.
use super::extract::{self, PER_GUIDE, PER_SECTION, Point};
use super::guide::{self, Section};
use super::{Kind, Origin, Source, State, Statement};
use anyhow::{Context, Result, ensure};
use kernel::ledger::digest;

#[derive(Default)]
struct Batch {
    section: Section,
    kept: Vec<Statement>,
    pending: Vec<Point>,
}

fn handoff(batches: &mut [Batch], points: Vec<Point>) -> Result<()> {
    ensure!(
        (1..=PER_GUIDE).contains(&points.len()),
        "Supply 1 to {PER_GUIDE} points from a given document"
    );
    for p in points {
        ensure!(
            !p.passage.trim().is_empty() && p.passage.chars().count() <= 700,
            "Each passage must be an exact excerpt of up to 700 characters"
        );
        ensure!(
            !p.text.trim().is_empty() && p.text.chars().count() <= 700,
            "Keep each interpretation within 1 to 700 characters"
        );
        let batch = batches
            .iter_mut()
            .find(|b| {
                b.section.chapter == p.chapter
                    && b.section.section == p.section
                    && b.section.text.contains(&p.passage)
            })
            .context("Each passage must be an exact excerpt from its chapter and section")?;
        ensure!(
            p.kind != Kind::Measure
                || (extract::measurable(&p.text)
                    && !(batch.section.quiz() && p.passage.contains('?'))),
            "A measure needs a count or a rule for resolving the outcome"
        );
        ensure!(
            batch.pending.len() < PER_SECTION,
            "Supply at most seven points per section"
        );
        batch.pending.push(p);
    }
    Ok(())
}

fn carry_over(batches: &mut [Batch], mut old: Statement) {
    let Some(passage) = &old.passage else { return };
    // Prefer the original location. A unique passage can also follow a renamed heading.
    let mut matches = batches
        .iter()
        .enumerate()
        .filter(|(_, b)| b.section.text.contains(passage));
    let Some((first, _)) = matches.next() else {
        return;
    };
    let index = if matches.next().is_none() {
        first
    } else {
        let Some(i) = batches.iter().position(|b| {
            b.section.chapter == old.chapter
                && b.section.section == old.section
                && b.section.text.contains(passage)
        }) else {
            return;
        };
        i
    };
    let batch = &mut batches[index];
    old.chapter.clone_from(&batch.section.chapter);
    old.section.clone_from(&batch.section.section);
    batch.kept.push(old);
}

pub(super) fn prepare(
    source: &Source,
    points: Option<Vec<Point>>,
    previous: Vec<Statement>,
    key: &str,
    unchanged: bool,
) -> Result<Vec<Statement>> {
    let given = source.origin == Origin::Given;
    let name = source.name.trim();
    let mut batches = guide::sections(&source.text)
        .into_iter()
        .map(|section| Batch {
            section,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    if let Some(points) = points {
        ensure!(given, "Points require a given document");
        handoff(&mut batches, points)?;
    } else {
        for b in &mut batches {
            b.pending = extract::extract(&b.section.text, b.section.quiz());
        }
    }
    if given {
        for row in previous {
            if row.origin == Origin::Given
                && row.name == name
                && match row.state {
                    State::InUse | State::Note | State::Retired => true,
                    // Nothing in the text has changed since you rejected it.
                    State::Rejected => unchanged,
                    State::Draft => false,
                }
            {
                carry_over(&mut batches, row);
            }
        }
    }

    // Give every section a turn before filling a second slot in any one section, and
    // every chapter before a second section of one. Restore source order below, so
    // neither a long opening checklist nor the first chapters can crowd out the book.
    let order = {
        let sections: Vec<_> = batches.iter().map(|b| &b.section).collect();
        let open: Vec<_> = (0..batches.len())
            .filter(|n| !batches[*n].pending.is_empty())
            .collect();
        guide::turns(&sections, &open, 0)
    };
    let mut drafted = 0;
    for slot in 0..PER_SECTION {
        for b in &order {
            let b = &mut batches[*b];
            let Some(p) = b.pending.get(slot).filter(|_| drafted < PER_GUIDE) else {
                continue;
            };
            // A point you reviewed keeps its place, so the same text gives the same points.
            let reviewed =
                |r: &Statement| r.state != State::Draft && r.passage.as_ref() == Some(&p.passage);
            if b.kept.iter().any(reviewed) {
                drafted += 1;
                continue;
            }
            if b.kept.len() >= PER_SECTION {
                continue;
            }
            b.kept.push(Statement {
                id: digest(&(key, drafted)),
                name: name.to_owned(),
                origin: source.origin,
                chapter: b.section.chapter.clone(),
                section: b.section.section.clone(),
                passage: given.then(|| p.passage.clone()),
                kind: p.kind,
                text: p.text.trim().into(),
                state: State::Draft,
                compiled: None,
                tie: None,
                helped: 0,
                harmed: 0,
                forecasts: Default::default(),
                decisions: Default::default(),
            });
            drafted += 1;
        }
    }
    let mut rows = Vec::new();
    for mut b in batches {
        b.kept
            .sort_by_cached_key(|r| r.passage.as_ref().and_then(|p| b.section.text.find(p)));
        rows.extend(b.kept);
    }
    ensure!(
        !rows.is_empty(),
        "Supply the text or a recollection to review"
    );
    Ok(rows)
}
