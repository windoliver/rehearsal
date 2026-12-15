//! Two names for one thing (#186). Names are compared to ask you, never to decide: a
//! pair stays two entities until you choose, and a record never joins by a name.
//! People are left out. Two people can share a name, so theirs need two other signals.
use crate::{Draft, Intake, Link, Mode};
use anyhow::{Context, Result, ensure};
use kernel::ledger::digest;
use kernel::nouns::KindId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Same,
    PartOf,
    Different,
}

impl Choice {
    pub const ALL: [Choice; 3] = [Choice::Same, Choice::PartOf, Choice::Different];

    pub fn label(self) -> &'static str {
        match self {
            Choice::Same => "Same thing",
            Choice::PartOf => "Part of",
            Choice::Different => "Different",
        }
    }
}

const WRITTEN: &str = "one name written two ways";
const INSIDE: &str = "one name inside the other";

/// Two entities of one kind that may be one thing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Alike {
    /// Stays the same when a draft is confirmed, so a choice holds for both.
    pub id: String,
    /// The draft, while `entity` is not in World yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// "Same thing" merges this one into the other.
    pub entity: String,
    pub name: String,
    pub other: String,
    pub other_name: String,
    pub why: &'static str,
}

impl Alike {
    /// The piece and what it is a piece of. A longer name says more, as "Harbor billing
    /// migration" does of "Harbor billing", so it is the piece.
    fn part(&self) -> (&str, &str) {
        if words(&self.name).len() < words(&self.other_name).len() {
            (&self.other, &self.entity)
        } else {
            (&self.entity, &self.other)
        }
    }

    /// The two entities in the order a choice reads: merged into, part of, or beside.
    pub fn ends(&self, choice: Choice) -> (&str, &str) {
        match choice {
            Choice::PartOf => self.part(),
            _ => (&self.entity, &self.other),
        }
    }

    pub(crate) fn joins(&self, a: &str, b: &str) -> bool {
        (a, b) == (&self.entity, &self.other) || (b, a) == (&self.entity, &self.other)
    }

    /// Why the two are shown, and what the first two choices would do.
    pub fn detail(&self) -> String {
        let (part, whole) = if self.part().0 == self.entity {
            (&self.name, &self.other_name)
        } else {
            (&self.other_name, &self.name)
        };
        format!(
            "Same kind, {}. “Same thing” keeps {}, also called {}. “Part of” makes {part} part of {whole}.",
            self.why, self.other_name, self.name
        )
    }
}

/// The words of a name without case, punctuation or the acronym it ends in. Only
/// letters the name itself spells are its acronym: the last word of "Harbor API" is not.
fn words(name: &str) -> Vec<String> {
    const SMALL: [&str; 9] = ["a", "an", "and", "for", "in", "of", "on", "the", "to"];
    // An address is an identifier, not a name. So is a change on a code host, as in
    // "cold/atlas!42".
    let change = name.rsplit_once(['!', '#']).is_some_and(|(project, n)| {
        project.contains('/') && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())
    });
    if change || name.contains('@') {
        return vec![];
    }
    let mut words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if let [before @ .., last] = &words[..] {
        let initials = |skip: &[&str]| -> String {
            let kept = before.iter().filter(|w| !skip.contains(&w.as_str()));
            kept.filter_map(|w| w.chars().next()).collect()
        };
        if last.chars().count() > 1 && (*last == initials(&[]) || *last == initials(&SMALL)) {
            words.pop();
        }
    }
    words
}

/// A name made ready once, since World compares every two of a kind.
struct Name {
    words: Vec<String>,
    joined: String,
}

impl Name {
    fn of(name: &str) -> Name {
        let words = words(name);
        let mut joined = String::new();
        for word in &words {
            // "1.2" is not "12".
            if joined.ends_with(char::is_numeric) && word.starts_with(char::is_numeric) {
                joined.push(' ');
            }
            joined.push_str(word);
        }
        Name { joined, words }
    }

    fn like(&self, other: &Name) -> Option<&'static str> {
        let (short, long) = if self.words.len() < other.words.len() {
            (&self.words, &other.words)
        } else {
            (&other.words, &self.words)
        };
        if short.is_empty() {
            None
        } else if self.joined == other.joined {
            Some(WRITTEN)
        } else if long.windows(short.len()).any(|w| w == short) {
            Some(INSIDE)
        } else {
            None
        }
    }
}

/// Why two names may be one: they are equal without case, punctuation and a trailing
/// acronym, or all the words of one are in the other, together and in order.
pub fn alike(a: &str, b: &str) -> Option<&'static str> {
    Name::of(a).like(&Name::of(b))
}

/// The same for both orders, and the one the proposals of [`Intake::merges`] use, so a
/// pair is asked about once.
pub(crate) fn pair_id(a: &str, b: &str) -> String {
    digest(&("merge", a.max(b), a.min(b)))
}

pub(crate) fn is_person(kind: &KindId) -> bool {
    kind.as_str().rsplit('/').next() == Some("person")
}

struct Named {
    entity: String,
    /// The name on its card. A merged entity is compared by its own, and shown by this.
    shown: String,
    kind: KindId,
    name: Name,
}

/// The names World has, without those that are never compared.
#[derive(Default)]
pub(crate) struct Names(Vec<Named>);

impl Names {
    pub(crate) fn of(i: &Intake) -> Names {
        let mut names = Names(vec![]);
        for (id, p) in &i.profiles {
            let root = i.merged.get(id).unwrap_or(id);
            if let Some(whole) = i.profiles.get(root) {
                names.put(root, &whole.name, &p.entity.kind, &p.name);
            }
        }
        names
    }

    fn put(&mut self, entity: &str, shown: &str, kind: &KindId, name: &str) {
        let name = Name::of(name);
        if !is_person(kind) && !name.words.is_empty() {
            self.0.push(Named {
                entity: entity.into(),
                shown: shown.into(),
                kind: kind.clone(),
                name,
            });
        }
    }

    /// The pairs a new name makes with the ones here.
    pub(crate) fn near(&self, entity: &str, kind: &KindId, name: &str) -> Vec<Alike> {
        let mut new = Names(vec![]);
        new.put(entity, name, kind, name);
        new.0.first().map_or(vec![], |n| like(n, &self.0))
    }

    pub(crate) fn add(&mut self, entity: &str, kind: &KindId, name: &str) {
        self.put(entity, name, kind, name);
    }
}

/// Every other entity of the same kind with a name like this one's, each once.
fn like(n: &Named, among: &[Named]) -> Vec<Alike> {
    let mut seen = BTreeSet::new();
    let others = among
        .iter()
        .filter(|o| o.kind == n.kind && o.entity != n.entity);
    others
        .filter_map(|o| {
            let why = n.name.like(&o.name)?;
            seen.insert(&o.entity).then(|| Alike {
                id: pair_id(&n.entity, &o.entity),
                draft: None,
                entity: n.entity.clone(),
                name: n.shown.clone(),
                other: o.entity.clone(),
                other_name: o.shown.clone(),
                why,
            })
        })
        .collect()
}

/// An entity that a draft would add, whoever drafted it.
#[derive(Clone, Debug)]
pub struct New {
    /// What you confirm to add it.
    pub draft: String,
    pub entity: String,
    pub kind: KindId,
    pub name: String,
}

impl Intake<'_> {
    /// Every entity that waits for your yes. A draft listed here is shown with the
    /// entities it may be, and a choice on that pair can add it.
    pub fn waiting(&self) -> Result<Vec<New>> {
        let mut new = self.adds(&self.drafts()?);
        let offered = self.offered(&self.records()?)?;
        new.extend(offered.things.iter().map(|t| t.adds()));
        Ok(new)
    }

    /// The entities these drafts would add. A kind and a link are not compared.
    pub fn adds(&self, drafts: &[Draft]) -> Vec<New> {
        let things = drafts
            .iter()
            .filter(|d| !d.unclassified && !matches!(d.input.mode, Mode::Kind | Mode::Link));
        things
            .map(|d| New {
                draft: d.id.clone(),
                entity: d.input.entity_id(self),
                kind: d.input.kind_id(self).as_str().into(),
                name: d.input.name.clone(),
            })
            .collect()
    }

    /// The pairs that wait for your choice: two entities, or a draft and an entity. A
    /// link you confirmed between two says they are two.
    pub fn alike(&self, drafts: &[New]) -> Result<Vec<Alike>> {
        let names = Names::of(self);
        let mut seen = self.past_drafts()?;
        let linked: BTreeSet<_> = self
            .profiles
            .iter()
            .flat_map(|(id, p)| p.links.iter().map(move |l| (id, &l.to)))
            .map(|(a, b)| {
                let root = |id| self.merged.get(id).unwrap_or(id);
                pair_id(root(a), root(b))
            })
            .collect();
        let mut out = vec![];
        for (n, name) in names.0.iter().enumerate() {
            for mut pair in like(name, &names.0[..n]) {
                // An entity that has other names keeps them.
                if self.has_names(&pair.entity) && !self.has_names(&pair.other) {
                    std::mem::swap(&mut pair.entity, &mut pair.other);
                    std::mem::swap(&mut pair.name, &mut pair.other_name);
                }
                if !linked.contains(&pair.id) && seen.insert(pair.id.clone()) {
                    out.push(pair);
                }
            }
        }
        for d in drafts {
            let pairs = names.near(&d.entity, &d.kind, &d.name);
            let waiting = pairs.into_iter().filter(|p| !seen.contains(&p.id));
            out.extend(waiting.map(|p| Alike {
                draft: Some(d.draft.clone()),
                ..p
            }));
        }
        Ok(out)
    }

    /// Take your choice on a pair. The pair is worked out again, so a client names one
    /// and cannot supply one. The first two choices confirm a draft they are about.
    pub fn settle(&mut self, id: &str, choice: Choice) -> Result<()> {
        let pairs = self.alike(&self.waiting()?)?;
        let pair = pairs
            .iter()
            .find(|p| p.id == id)
            .context("That pair is not waiting. Review the current ones.")?;
        if choice != Choice::Different
            && let Some(draft) = &pair.draft
        {
            // Another pair it makes is asked about next, once it is in World.
            let own = pairs.iter().filter(|p| p.draft.as_ref() == Some(draft));
            self.asked.extend(own.map(|p| p.id.clone()));
            self.confirm_with_entity(draft)?;
        }
        let (entity, other) = pair.ends(choice);
        self.choose(pair, choice, entity, other)
    }

    /// The last check before any new entity is saved, so no way of drafting one can add
    /// it past a choice that waits for you.
    pub(crate) fn ask_first(&self, entity: &str, kind: &KindId, name: &str) -> Result<()> {
        if is_person(kind) {
            return Ok(());
        }
        let mut near = Names::of(self).near(entity, kind, name);
        near.retain(|p| !self.asked.contains(&p.id));
        if near.is_empty() {
            return Ok(());
        }
        let past = self.past_drafts()?;
        if let Some(pair) = near.iter().find(|p| !past.contains(&p.id)) {
            anyhow::bail!(
                "{} may be {}. Choose Same thing, Part of or Different first",
                pair.name,
                pair.other_name
            );
        }
        Ok(())
    }

    pub(crate) fn choose(
        &mut self,
        pair: &Alike,
        choice: Choice,
        entity: &str,
        other: &str,
    ) -> Result<()> {
        match choice {
            Choice::Same => {
                self.join(entity, other, &["same kind", pair.why])?;
            }
            Choice::PartOf => {
                let mut p = self.profiles[entity].clone();
                let link = part_of(other, self.now);
                if !p
                    .links
                    .iter()
                    .any(|l| l.to == link.to && l.label == link.label)
                {
                    p.links.push(link);
                    self.save_profile(p)?;
                }
            }
            Choice::Different => {}
        }
        self.append(&pair.id, None, choice.label())
    }

    pub(crate) fn has_names(&self, id: &str) -> bool {
        self.merged.values().any(|into| into == id)
    }

    /// One entity has many names, and a name belongs to one entity.
    pub(crate) fn joinable(&self, from: &str, into: &str) -> Result<()> {
        ensure!(
            from != into
                && [from, into]
                    .iter()
                    .all(|id| self.profiles.contains_key(*id) && !self.merged.contains_key(*id)),
            "Choose two current entities"
        );
        ensure!(
            !self.has_names(from),
            "{from} already has another name. Merge {into} into it, or undo that merge first"
        );
        Ok(())
    }
}

/// A link has to say how it pushes. This one says the least. You can change it on the card.
pub(crate) fn part_of(whole: &str, since: kernel::nouns::Time) -> Link {
    Link {
        to: whole.into(),
        label: "part of".into(),
        direction: "up".into(),
        strength: "weak".into(),
        since,
    }
}
