//! Match citations against a single section, including points already reviewed.
//! Only the interpretation belongs to the agent. The document supplies the headings.
use super::extract::{self, PER_GUIDE, PER_SECTION, Point, Worth};
use super::guide::{self, Section};
use super::{Kind, Left, Origin, State, Statement, stance};
use anyhow::{Context, Result, ensure};
use kernel::ledger::digest;

#[derive(Default)]
struct Batch {
    section: Section,
    kept: Vec<Statement>,
    pending: Vec<(Worth, Point)>,
}

/// What to draft from a text.
pub(super) enum Ask {
    /// The points an agent read in it.
    Points(Vec<Point>),
    /// The best points of every section, up to the caps. `unchanged` is a text that is in
    /// the library already.
    Best { unchanged: bool },
    /// What the caps left out the last time.
    More,
}

pub(super) struct Drafted {
    pub rows: Vec<Statement>,
    /// The sections a cap left points out of.
    pub left: Vec<Left>,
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
                    && b.section.holds(&p.passage)
            })
            .context("Each passage must be an exact excerpt from its chapter and section")?;
        ensure!(
            p.kind != Kind::Measure
                || (extract::measurable(&p.text)
                    && !(batch.section.quiz() && p.passage.contains('?'))),
            "A measure needs a count or a rule for resolving the outcome"
        );
        ensure!(
            p.stance
                .as_ref()
                .is_none_or(|s| s.topic().is_some() || s.way == stance::TAKE),
            "A stance names one of the topics and one of its sides"
        );
        ensure!(
            batch.pending.len() < PER_SECTION,
            "Supply at most seven points per section"
        );
        batch.pending.push((Worth::Do, p));
    }
    Ok(())
}

fn carry_over(batches: &mut [Batch], mut old: Statement) {
    let Some(passage) = &old.passage else { return };
    // Prefer the original location. A unique passage can also follow a renamed heading.
    let mut matches = batches
        .iter()
        .enumerate()
        .filter(|(_, b)| b.section.holds(passage));
    let Some((first, _)) = matches.next() else {
        return;
    };
    let index = if matches.next().is_none() {
        first
    } else {
        let Some(i) = batches.iter().position(|b| {
            b.section.chapter == old.chapter
                && b.section.section == old.section
                && b.section.holds(passage)
        }) else {
            return;
        };
        i
    };
    let batch = &mut batches[index];
    old.chapter.clone_from(&batch.section.chapter);
    old.section.clone_from(&batch.section.section);
    old.sources = batch.section.sources(passage);
    batch.kept.push(old);
}

pub(super) fn prepare(
    name: &str,
    origin: Origin,
    text: &str,
    ask: Ask,
    previous: Vec<Statement>,
    key: &str,
) -> Result<Drafted> {
    let given = origin == Origin::Given;
    let mut batches = guide::sections(text)
        .into_iter()
        .map(|section| Batch {
            section,
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let more = matches!(ask, Ask::More);
    // An agent chose its own points, so only a full batch says that some were left out.
    let chosen = match &ask {
        Ask::Points(points) => Some(points.len() == PER_GUIDE),
        _ => None,
    };
    let unchanged = more || matches!(ask, Ask::Best { unchanged: true });
    if let Ask::Points(points) = ask {
        ensure!(given, "Points require a given document");
        handoff(&mut batches, points)?;
    } else {
        for b in &mut batches {
            b.pending = extract::extract(&b.section);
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
                    State::Draft => more,
                }
            {
                carry_over(&mut batches, row);
            }
        }
    }
    if more {
        for b in &mut batches {
            let kept = &b.kept;
            b.pending
                .retain(|(_, p)| !kept.iter().any(|r| r.passage.as_ref() == Some(&p.passage)));
        }
    }
    // The points a pass over a section may add to those it has.
    let room: Vec<usize> = batches
        .iter()
        .map(|b| PER_SECTION.saturating_sub(if more { 0 } else { b.kept.len() }))
        .collect();

    // What the guide says to do comes before what it says about it, in every section.
    // Give every section a turn before filling a second slot in any one section, and
    // every chapter before a second section of one. Restore source order below, so
    // neither a long opening checklist nor the first chapters can crowd out the book.
    let order = {
        let sections: Vec<_> = batches.iter().map(|b| &b.section).collect();
        let mut open: Vec<_> = (0..batches.len())
            .filter(|n| !batches[*n].pending.is_empty())
            .collect();
        let mut turns = Vec::with_capacity(open.len());
        // After a first pass, the sections with no point yet come first.
        if more {
            let none: Vec<_> = open
                .iter()
                .copied()
                .filter(|n| batches[*n].kept.is_empty())
                .collect();
            open.retain(|n| !batches[*n].kept.is_empty());
            turns = guide::turns(&sections, &none, 0);
        }
        turns.extend(guide::turns(&sections, &open, 0));
        turns
    };
    let mut drafted = 0;
    let mut added = vec![0; batches.len()];
    let slots = [Worth::Do, Worth::Idea, Worth::Background]
        .into_iter()
        .flat_map(|worth| (0..PER_SECTION).map(move |slot| (worth, slot)));
    for (worth, slot) in slots {
        for n in &order {
            let b = &mut batches[*n];
            let mut as_good = b.pending.iter().filter(|(w, _)| *w == worth);
            let Some((_, p)) = as_good.nth(slot).filter(|_| drafted < PER_GUIDE) else {
                continue;
            };
            // A point you reviewed keeps its place, so the same text gives the same points.
            let reviewed =
                |r: &Statement| r.state != State::Draft && r.passage.as_ref() == Some(&p.passage);
            if b.kept.iter().any(reviewed) {
                drafted += 1;
                continue;
            }
            if added[*n] >= room[*n] {
                continue;
            }
            let row = Statement {
                id: digest(&(key, drafted)),
                name: name.to_owned(),
                origin,
                chapter: b.section.chapter.clone(),
                section: b.section.section.clone(),
                passage: given.then(|| p.passage.clone()),
                kind: p.kind,
                text: p.text.trim().into(),
                state: State::Draft,
                compiled: None,
                tie: None,
                // One instruction takes a side. A method of several steps takes none.
                stance: p.stance.clone().or_else(|| {
                    let advice = p.kind == Kind::Move || stance::advises(&p.text);
                    (advice && !p.text.contains('\n')).then(|| stance::read(&p.text))?
                }),
                sources: if given {
                    b.section.sources(&p.passage)
                } else {
                    Vec::new()
                },
                helped: 0,
                harmed: 0,
                forecasts: Default::default(),
                decisions: Default::default(),
            };
            b.kept.push(row);
            added[*n] += 1;
            drafted += 1;
        }
    }
    let mut left = Vec::new();
    if given && chosen != Some(false) {
        for b in &batches {
            let found = match chosen {
                Some(_) if !b.kept.is_empty() => continue,
                Some(_) => &extract::extract(&b.section),
                None => &b.pending,
            };
            let out = found
                .iter()
                .filter(|(_, p)| {
                    !b.kept
                        .iter()
                        .any(|r| r.passage.as_ref() == Some(&p.passage))
                })
                .count();
            if out > 0 {
                left.push(Left {
                    chapter: b.section.chapter.clone(),
                    section: b.section.section.clone(),
                    drafted: b.kept.len(),
                    points: out,
                });
            }
        }
    }
    let mut rows = Vec::new();
    for mut b in batches {
        b.kept
            .sort_by_cached_key(|r| r.passage.as_ref().and_then(|p| b.section.at(p)));
        rows.extend(b.kept);
    }
    ensure!(
        !rows.is_empty(),
        "Supply the text or a recollection to review"
    );
    Ok(Drafted { rows, left })
}
