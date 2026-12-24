//! A statement has to be checkable (Build 13; design §02 "A statement has to be
//! checkable"): a card row names a situation, a behaviour, a count and dates, so a later
//! record can contradict it. A row that nothing could contradict, or that would fit
//! anyone, is not saved; nor is a candidate belief of that kind.
//!
//! Nothing could contradict a claim with no situation, or whose situation is every
//! situation; nor one whose behaviour is a trait ("is a perfectionist") rather than
//! something done, or is hedged ("sometimes", "might"). A claim fits anyone when three or
//! more of the other people in your data, and more than half of them, are held to do the
//! same thing in the same situation: a person is compared with the other people in your
//! data, not with a fixed scale.

use std::collections::BTreeSet;

use kernel::nouns::{EntityId, Time};

use crate::text::{norm, words};
use crate::{Claim, Memory, Result};

/// Situations that are every situation.
const EVERY: &[&str] = &[
    "always",
    "any time",
    "anytime",
    "at any time",
    "all the time",
    "every time",
    "in general",
    "generally",
    "usually",
    "whenever",
    "anything",
    "everything",
    "any situation",
    "in any situation",
];

/// Words that open a description of character rather than of something done.
const TRAIT: &[&str] = &["is", "are", "was", "be", "being", "seems", "feels"];

/// Words that hedge a behaviour so that no record could contradict it.
const HEDGES: &[&str] = &[
    "sometimes",
    "may",
    "might",
    "could",
    "can",
    "possibly",
    "perhaps",
    "maybe",
    "occasionally",
];

/// Why nothing could contradict a situation and behaviour, if nothing could.
pub fn uncheckable(situation: &str, behaviour: &str) -> Option<String> {
    let s = norm(situation);
    let b = words(behaviour);
    let why = if s.is_empty() {
        "it names no situation"
    } else if EVERY.contains(&s.as_str()) {
        "its situation is every situation"
    } else if b.is_empty() {
        "it names no behaviour"
    } else if TRAIT.contains(&b[0].as_str()) {
        "it describes character, not something done"
    } else if b.iter().any(|w| HEDGES.contains(&w.as_str())) {
        "it is hedged"
    } else {
        return None;
    };
    Some(format!("nothing could contradict it: {why}"))
}

/// Why a card row is not saved, if it is not: it must also carry a count and dates.
pub fn unsaveable(
    situation: &str,
    behaviour: &str,
    count: u32,
    first: Time,
    last: Time,
) -> Option<String> {
    if let Some(why) = uncheckable(situation, behaviour) {
        return Some(why);
    }
    if count == 0 {
        return Some("it has no count of records behind it".into());
    }
    if first > last {
        return Some("its first date is after its last".into());
    }
    None
}

impl Memory<'_> {
    /// Why a claim about `who` fits anyone, if it does.
    pub(crate) fn fits_anyone(
        &self,
        who: &EntityId,
        situation: &str,
        behaviour: &str,
    ) -> Result<Option<String>> {
        let claim = Claim {
            about: who.clone(),
            situation: situation.to_owned(),
            behaviour: behaviour.to_owned(),
        };
        Ok(self.held_of_most(&claim, &[])?.map(|(n, others)| {
            format!(
                "it fits anyone: {n} of the {others} other people in your data are held to do the same"
            )
        }))
    }

    /// When a claim fits anyone: how many of the other people in your data it is held of,
    /// and how many others there are. `unsaved` are claims not stored yet, such as the
    /// earlier rows of an import that is only checked; they count as held.
    pub fn held_of_most(&self, claim: &Claim, unsaved: &[Claim]) -> Result<Option<(usize, usize)>> {
        let who = claim.about.as_str();
        let (s, b) = (norm(&claim.situation), norm(&claim.behaviour));
        let mut others: BTreeSet<String> = self
            .people()?
            .into_iter()
            .map(|p| p.as_str().to_owned())
            .collect();
        let mut held: Vec<(String, String, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare("SELECT about, situation, behaviour FROM memory_claims")?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })?;
        for c in unsaved {
            others.insert(c.about.as_str().to_owned());
            held.push((
                c.about.as_str().to_owned(),
                c.situation.clone(),
                c.behaviour.clone(),
            ));
        }
        others.remove(who);
        let holding: BTreeSet<&str> = held
            .iter()
            .filter(|(about, hs, hb)| about != who && norm(hs) == s && norm(hb) == b)
            .map(|(about, _, _)| about.as_str())
            .collect();
        let (n, others) = (holding.len(), others.len());
        Ok((n >= 3 && 2 * n > others).then_some((n, others)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_with_a_situation_and_something_done_is_checkable() {
        assert_eq!(
            uncheckable("a date is at risk", "asks for a written plan"),
            None
        );
        assert!(uncheckable("Always", "asks for a written plan").is_some());
        assert!(uncheckable("a date is at risk", "is difficult").is_some());
        assert!(uncheckable("a date is at risk", "might ask").is_some());
        assert!(uncheckable("", "asks").is_some());
    }
}
