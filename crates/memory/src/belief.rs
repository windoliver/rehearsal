//! Beliefs (Builds 2, 3, 5; design §08 "Belief", "Beliefs and behaviours"): dated claims
//! about a person, "when this situation, they do this", versioned in the kernel's belief
//! log on two clocks: when it was true (`valid_from`, `valid_until`) and when the app
//! learned it (`recorded_at`).
//!
//! An inferred belief starts as a candidate at 0.50 with at least one evidence pointer to
//! a stored record about the person. It becomes active after 3 settled records from 2 or
//! more threads inside 180 days; it expires on the 60th day after it was recorded if it is
//! still a candidate. A belief you state starts active at 0.60. A belief closes under 0.20
//! after 5 or more scored records, when you contradict it, or when a later record
//! contradicts a candidate: close replaces delete, and every version is kept.
//!
//! Beside each version the library keeps the claim, the evidence links, the steps and
//! the reason for each change. Those rows are written first and count only once the
//! version they name is in the belief log.

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::{Belief, BeliefId, BeliefState, EntityId, EventId, Time, Value};
use kernel::schema::Grounding;
use serde::{Deserialize, Serialize};
use store::rusqlite::params;

use crate::checkable::uncheckable;
use crate::text::{list, norm};
use crate::{Memory, MemoryError, Result, episode};

/// What a memory belief estimates, in the belief log: a situation and a behaviour.
pub(crate) const OF: &str = "memory/when-then";

/// A situation after the word "when", which a stated one may start with itself.
pub fn after_when(situation: &str) -> &str {
    match situation.split_at_checked(5) {
        Some((first, rest)) if first.eq_ignore_ascii_case("when ") => rest.trim_start(),
        _ => situation,
    }
}

/// A checkable claim about a person: in this situation, they do this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub about: EntityId,
    pub situation: String,
    pub behaviour: String,
}

impl Claim {
    /// The claim as one sentence, as search and the belief log hold it.
    pub fn text(&self) -> String {
        format!("When {}, then {}", self.situation, self.behaviour)
    }
}

/// Where a belief came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeliefOrigin {
    /// Drawn from records, with evidence pointers.
    Inferred,
    /// You stated it.
    Stated,
}

impl BeliefOrigin {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            BeliefOrigin::Inferred => "inferred",
            BeliefOrigin::Stated => "stated",
        }
    }

    fn parse(text: &str) -> BeliefOrigin {
        if text == "stated" {
            BeliefOrigin::Stated
        } else {
            BeliefOrigin::Inferred
        }
    }
}

/// A belief as known at one time: its latest version then, and what stands behind it.
#[derive(Clone, Debug, PartialEq)]
pub struct BeliefView {
    pub belief: Belief,
    pub claim: Claim,
    pub origin: BeliefOrigin,
    /// Settled records whose step stands (not reversed), and the threads they came from.
    pub records: usize,
    pub threads: usize,
    /// Steps that stand: the scored records the closing rule counts.
    pub scored: usize,
    /// Records linked as evidence for it, and against it.
    pub support: usize,
    pub against: usize,
    /// The first and last time something supported it.
    pub first_seen: Option<Time>,
    pub last_seen: Option<Time>,
    /// When a candidate expires, if it is still a candidate by then.
    pub expires: Option<Time>,
    /// Why it closed, when it is closed.
    pub closed_because: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A record's step.
    Step,
    /// A correction's reversal of a step.
    Compensate,
    /// A surprise the situation explained: no step.
    Explained,
}

impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Kind::Step => "step",
            Kind::Compensate => "compensate",
            Kind::Explained => "explained",
        }
    }

    fn parse(text: &str) -> Kind {
        match text {
            "compensate" => Kind::Compensate,
            "explained" => Kind::Explained,
            _ => Kind::Step,
        }
    }
}

/// One row of `memory_steps`.
#[derive(Clone, Debug)]
pub(crate) struct StepRow {
    /// The key in the version's evidence: the record (or, as first worded, the outcome).
    pub evidence: String,
    pub version: u32,
    pub kind: Kind,
    pub record: EventId,
    pub thread: String,
    pub at: Time,
    /// The ledger row that settled it, or the correction that reversed it.
    pub row: String,
    pub delta: f64,
    pub observed: Option<f64>,
    pub stated: Option<f64>,
    /// For a reversal: the evidence key of the step it reverses.
    pub reverses: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub record: EventId,
    pub at: Time,
    pub against: bool,
}

/// Everything held about one belief as of a time.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    pub versions: Vec<Belief>,
    pub claim: Claim,
    pub origin: BeliefOrigin,
    /// Steps whose version is in the log, and explained surprises.
    pub steps: Vec<StepRow>,
    pub links: Vec<Link>,
    /// The reason for each version in the log, and the closing reason if it closed.
    pub changes: BTreeMap<u32, (String, Option<String>)>,
}

impl Held {
    pub(crate) fn current(&self) -> &Belief {
        self.versions.last().expect("a held belief has a version")
    }

    pub(crate) fn id(&self) -> &BeliefId {
        &self.current().id
    }

    /// Steps that stand: taken, and not reversed by a correction.
    pub(crate) fn standing(&self) -> Vec<&StepRow> {
        let reversed: BTreeSet<&str> = self
            .steps
            .iter()
            .filter(|s| s.kind == Kind::Compensate)
            .filter_map(|s| s.reverses.as_deref())
            .collect();
        self.steps
            .iter()
            .filter(|s| s.kind == Kind::Step && !reversed.contains(s.evidence.as_str()))
            .collect()
    }

    /// A record (or outcome) that has already been weighed: it moves the belief no more.
    pub(crate) fn spent(&self, key: &str) -> bool {
        self.steps
            .iter()
            .any(|s| s.kind != Kind::Compensate && s.evidence == key)
            || self
                .versions
                .iter()
                .any(|v| v.evidence.iter().any(|e| e.as_str() == key))
    }
}

/// Why a belief has a version that you said again.
const AGAIN: &str = "you stated it again";

/// Which beliefs to load.
pub(crate) enum Filter<'f> {
    Ids(&'f [BeliefId]),
    About(&'f EntityId),
    All,
}

/// A record of the evidence: the record, the episode holding it, when it happened.
pub(crate) type Pointer = (EventId, String, Time);

fn belief_id(claim: &Claim, salt: usize) -> BeliefId {
    let d = kernel::ledger::digest(&(
        claim.about.as_str(),
        norm(&claim.situation),
        norm(&claim.behaviour),
        salt,
    ));
    BeliefId::new(format!("belief/{}", &d[..24]))
}

/// The change row of a version. Written before the version; replaced if a version of
/// that number is written again, so a stale row never names a version it did not cause.
pub(crate) fn put_change(
    tx: &store::rusqlite::Transaction,
    belief: &BeliefId,
    version: u32,
    why: &str,
    closed: Option<&str>,
    now: Time,
) -> store::rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO memory_changes (belief, version, why, closed, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![belief.as_str(), version, why, closed, now.0],
    )?;
    Ok(())
}

impl Memory<'_> {
    /// Beliefs as known at `at`: the versions recorded by then, and the rows beside them
    /// recorded by then whose version is among those.
    pub(crate) fn load(&self, filter: Filter<'_>, at: Time) -> Result<Vec<Held>> {
        let (cond, param) = match filter {
            Filter::Ids(ids) => (
                "belief IN (SELECT value FROM json_each(?2))",
                list(&ids.iter().map(BeliefId::as_str).collect::<Vec<_>>()),
            ),
            Filter::About(who) => ("about = ?2", who.as_str().to_owned()),
            Filter::All => ("?2 = ''", String::new()),
        };
        let claims: Vec<(String, Claim, BeliefOrigin)> = self.db.read_sql(|c| {
            let mut q = c.prepare(&format!(
                "SELECT belief, about, situation, behaviour, origin FROM memory_claims
                 WHERE recorded_at <= ?1 AND {cond} ORDER BY recorded_at, belief"
            ))?;
            q.query_map(params![at.0, param], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    Claim {
                        about: EntityId::new(r.get::<_, String>(1)?),
                        situation: r.get(2)?,
                        behaviour: r.get(3)?,
                    },
                    BeliefOrigin::parse(&r.get::<_, String>(4)?),
                ))
            })?
            .collect()
        })?;
        if claims.is_empty() {
            return Ok(Vec::new());
        }
        let wanted: BTreeSet<&str> = claims.iter().map(|(id, ..)| id.as_str()).collect();
        let ids = list(&wanted.iter().copied().collect::<Vec<_>>());

        let mut versions: BTreeMap<String, Vec<Belief>> = BTreeMap::new();
        for row in self.db.read(LogId::Beliefs, &Cut { recorded_at: at })?.rows {
            if let Row::Belief(b) = row
                && wanted.contains(b.id.as_str())
            {
                versions.entry(b.id.0.clone()).or_default().push(b);
            }
        }

        type Side = (
            Vec<(String, StepRow)>,
            Vec<(String, Link)>,
            Vec<(String, u32, String, Option<String>)>,
        );
        let (steps, links, changes): Side = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT belief, evidence, version, kind, record, thread, at, row, delta,
                        observed, stated, reverses
                 FROM memory_steps WHERE belief IN (SELECT value FROM json_each(?1))
                 AND recorded_at <= ?2 ORDER BY recorded_at, rowid",
            )?;
            let steps = q
                .query_map(params![ids, at.0], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        StepRow {
                            evidence: r.get(1)?,
                            version: r.get(2)?,
                            kind: Kind::parse(&r.get::<_, String>(3)?),
                            record: EventId::new(r.get::<_, String>(4)?),
                            thread: r.get(5)?,
                            at: Time(r.get(6)?),
                            row: r.get(7)?,
                            delta: r.get(8)?,
                            observed: r.get(9)?,
                            stated: r.get(10)?,
                            reverses: r.get(11)?,
                        },
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut q = c.prepare(
                "SELECT belief, record, at, against FROM memory_links
                 WHERE belief IN (SELECT value FROM json_each(?1)) AND recorded_at <= ?2
                 ORDER BY at, record",
            )?;
            let links = q
                .query_map(params![ids, at.0], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        Link {
                            record: EventId::new(r.get::<_, String>(1)?),
                            at: Time(r.get(2)?),
                            against: r.get::<_, i64>(3)? == 1,
                        },
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut q = c.prepare(
                "SELECT belief, version, why, closed FROM memory_changes
                 WHERE belief IN (SELECT value FROM json_each(?1)) AND recorded_at <= ?2",
            )?;
            let changes = q
                .query_map(params![ids, at.0], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok((steps, links, changes))
        })?;

        let mut held: Vec<Held> = Vec::new();
        let mut index: BTreeMap<String, usize> = BTreeMap::new();
        for (id, claim, origin) in claims {
            let Some(vs) = versions.remove(&id) else {
                continue; // written, but its first version is not in the log
            };
            index.insert(id, held.len());
            held.push(Held {
                versions: vs,
                claim,
                origin,
                steps: Vec::new(),
                links: Vec::new(),
                changes: BTreeMap::new(),
            });
        }
        for (id, s) in steps {
            let Some(h) = index.get(&id).map(|&i| &mut held[i]) else {
                continue;
            };
            let committed = s.kind == Kind::Explained
                || h.versions
                    .iter()
                    .find(|v| v.version == s.version)
                    .is_some_and(|v| v.evidence.iter().any(|e| e.as_str() == s.evidence));
            if committed {
                h.steps.push(s);
            }
        }
        for (id, l) in links {
            if let Some(&i) = index.get(&id) {
                held[i].links.push(l);
            }
        }
        for (id, version, why, closed) in changes {
            if let Some(&i) = index.get(&id)
                && version <= held[i].current().version
            {
                held[i].changes.insert(version, (why, closed));
            }
        }
        Ok(held)
    }

    pub(crate) fn held(&self, id: &BeliefId, at: Time) -> Result<Option<Held>> {
        Ok(self.load(Filter::Ids(std::slice::from_ref(id)), at)?.pop())
    }

    /// When a candidate recorded at `recorded` expires: on the 60th day after it.
    pub(crate) fn expiry(&self, recorded: Time) -> Time {
        Time(recorded.0.div_euclid(86_400) * 86_400).plus(self.rules.candidate_life)
    }

    pub(crate) fn view(&self, h: &Held) -> BeliefView {
        let b = h.current().clone();
        let standing = h.standing();
        let records: BTreeSet<&str> = standing.iter().map(|s| s.record.as_str()).collect();
        let threads: BTreeSet<&str> = standing.iter().map(|s| s.thread.as_str()).collect();
        let support: BTreeSet<&EventId> = h
            .links
            .iter()
            .filter(|l| !l.against)
            .map(|l| &l.record)
            .collect();
        let against: BTreeSet<&EventId> = h
            .links
            .iter()
            .filter(|l| l.against)
            .map(|l| &l.record)
            .collect();
        let mut seen: Vec<Time> = h
            .links
            .iter()
            .filter(|l| !l.against)
            .map(|l| l.at)
            .collect();
        if h.origin == BeliefOrigin::Stated {
            seen.push(h.versions[0].valid_from);
            let again = |v: &&Belief| {
                h.changes
                    .get(&v.version)
                    .is_some_and(|(why, _)| why == AGAIN)
            };
            seen.extend(h.versions.iter().filter(again).map(|v| v.recorded_at));
        }
        let expires = (h.origin == BeliefOrigin::Inferred && b.state == BeliefState::Candidate)
            .then(|| self.expiry(h.versions[0].recorded_at));
        let closed_because = if b.state == BeliefState::Closed {
            h.changes
                .get(&b.version)
                .map(|(why, closed)| closed.clone().unwrap_or_else(|| why.clone()))
        } else {
            None
        };
        BeliefView {
            claim: h.claim.clone(),
            origin: h.origin,
            records: records.len(),
            threads: threads.len(),
            scored: standing.len(),
            support: support.len(),
            against: against.len(),
            first_seen: seen.iter().min().copied(),
            last_seen: seen.iter().max().copied(),
            expires,
            closed_because,
            belief: b,
        }
    }

    /// A belief as it stands now.
    pub fn belief(&self, id: &BeliefId) -> Result<Option<BeliefView>> {
        self.belief_known_at(id, Time::LATEST)
    }

    /// A belief as the app knew it at `at` (the record clock).
    pub fn belief_known_at(&self, id: &BeliefId, at: Time) -> Result<Option<BeliefView>> {
        Ok(self.held(id, at)?.map(|h| self.view(&h)))
    }

    /// Every belief about a person known at `as_of`, closed ones included.
    pub fn beliefs(&self, about: &EntityId, as_of: Time) -> Result<Vec<BeliefView>> {
        Ok(self
            .load(Filter::About(about), as_of)?
            .iter()
            .map(|h| self.view(h))
            .collect())
    }

    /// Every version of a belief, oldest first.
    pub fn versions(&self, id: &BeliefId) -> Result<Vec<Belief>> {
        Ok(self
            .held(id, Time::LATEST)?
            .map(|h| h.versions)
            .unwrap_or_default())
    }

    /// Why each version was written, oldest first.
    pub fn changes(&self, id: &BeliefId) -> Result<Vec<String>> {
        Ok(self
            .held(id, Time::LATEST)?
            .map(|h| h.changes.into_values().map(|(why, _)| why).collect())
            .unwrap_or_default())
    }

    /// How many steps each record has caused on a belief.
    pub fn steps_per_record(&self, id: &BeliefId) -> Result<Vec<(EventId, u32)>> {
        let mut count: BTreeMap<EventId, u32> = BTreeMap::new();
        if let Some(h) = self.held(id, Time::LATEST)? {
            for s in h.steps.iter().filter(|s| s.kind == Kind::Step) {
                *count.entry(s.record.clone()).or_default() += 1;
            }
        }
        Ok(count.into_iter().collect())
    }

    /// Propose a candidate belief drawn from records. It needs at least one evidence
    /// pointer, each to a stored record of an episode about the person; it must be
    /// checkable and must not fit anyone. The same open claim again adds its evidence.
    pub fn propose(&self, claim: &Claim, evidence: &[EventId], now: Time) -> Result<BeliefId> {
        let w = self.lock();
        let _g = w.hold();
        if evidence.is_empty() {
            return Err(MemoryError::Refused("no evidence pointer".into()));
        }
        let mut pointers = Vec::new();
        for record in evidence {
            let Some((line, episode, _)) = self.line_about(record, &claim.about)? else {
                return Err(MemoryError::Refused(format!(
                    "record {record} is not a stored record about {}",
                    claim.about
                )));
            };
            pointers.push((record.clone(), episode, line.at));
        }
        self.check_claim(claim)?;
        self.add_claim(claim, BeliefOrigin::Inferred, &pointers, None, now)
    }

    /// A belief you state: active at 0.60 from now, grounded in your word.
    pub fn state(&self, claim: &Claim, now: Time) -> Result<BeliefId> {
        let w = self.lock();
        let _g = w.hold();
        self.check_claim(claim)?;
        self.add_claim(claim, BeliefOrigin::Stated, &[], None, now)
    }

    pub(crate) fn check_claim(&self, claim: &Claim) -> Result<()> {
        if let Some(why) = uncheckable(&claim.situation, &claim.behaviour) {
            return Err(MemoryError::Refused(why));
        }
        if let Some(why) = self.fits_anyone(&claim.about, &claim.situation, &claim.behaviour)? {
            return Err(MemoryError::Refused(why));
        }
        Ok(())
    }

    /// Write a claim's first version, or add evidence to the same claim held open with
    /// the same origin.
    pub(crate) fn add_claim(
        &self,
        claim: &Claim,
        origin: BeliefOrigin,
        pointers: &[Pointer],
        label: Option<&str>,
        now: Time,
    ) -> Result<BeliefId> {
        let key = (norm(&claim.situation), norm(&claim.behaviour));
        let same: Vec<Held> = self
            .load(Filter::About(&claim.about), now)?
            .into_iter()
            .filter(|h| (norm(&h.claim.situation), norm(&h.claim.behaviour)) == key)
            .collect();
        if let Some(open) = same
            .iter()
            .find(|h| h.origin == origin && h.current().state != BeliefState::Closed)
        {
            self.add_links(open.id(), pointers, false, now)?;
            return Ok(open.id().clone());
        }
        let id = belief_id(claim, same.len());
        let (confidence, state, grounding, valid_from, why) = match origin {
            BeliefOrigin::Inferred => (
                self.rules.inferred_at,
                BeliefState::Candidate,
                Grounding::Observed,
                pointers.iter().map(|p| p.2).min().unwrap_or(now),
                format!(
                    "proposed from record {}",
                    pointers
                        .iter()
                        .map(|p| p.0.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ),
            BeliefOrigin::Stated => (
                self.rules.stated_at,
                BeliefState::Active,
                Grounding::Assumed,
                now,
                "you stated it".to_owned(),
            ),
        };
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO memory_claims
                 (belief, about, situation, behaviour, origin, label, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    id.as_str(),
                    claim.about.as_str(),
                    claim.situation,
                    claim.behaviour,
                    origin.as_str(),
                    label,
                    now.0
                ],
            )?;
            put_change(tx, &id, 1, &why, None, now)?;
            episode::index(tx, id.as_str(), &claim.text())
        })?;
        self.add_links(&id, pointers, false, now)?;
        let first = Belief {
            id: id.clone(),
            version: 1,
            about: claim.about.clone(),
            of: OF.into(),
            estimate: Value::Text(claim.text()),
            spread: None,
            confidence,
            grounding,
            state,
            evidence: Vec::new(),
            valid_from,
            valid_until: None,
            recorded_at: now,
            rolls_back: None,
        };
        self.db
            .append(LogId::Beliefs, now, &[Row::Belief(first)], None)?;
        Ok(id)
    }

    /// Link records to a belief as evidence for it, or against it.
    pub(crate) fn add_links(
        &self,
        id: &BeliefId,
        pointers: &[Pointer],
        against: bool,
        now: Time,
    ) -> Result<()> {
        if pointers.is_empty() {
            return Ok(());
        }
        self.db.write_sql(|tx| {
            for (record, episode, at) in pointers {
                tx.execute(
                    "INSERT OR IGNORE INTO memory_links
                     (belief, record, episode, at, against, recorded_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        id.as_str(),
                        record.as_str(),
                        episode,
                        at.0,
                        against as i64,
                        now.0
                    ],
                )?;
            }
            Ok(())
        })?;
        Ok(())
    }

    /// You state again what you stated before: the belief stands as it is, and was last
    /// seen now. False when no open belief of yours has those words.
    pub fn confirm(&self, claim: &Claim, now: Time) -> Result<bool> {
        let w = self.lock();
        let _g = w.hold();
        let words = |c: &Claim| (norm(&c.situation), norm(&c.behaviour));
        let held = self.load(Filter::About(&claim.about), now)?;
        let mut open = held.iter().filter(|h| {
            h.origin == BeliefOrigin::Stated && h.current().state != BeliefState::Closed
        });
        let Some(h) = open.find(|h| words(&h.claim) == words(claim)) else {
            return Ok(false);
        };
        let cur = h.current();
        let next = Belief {
            version: cur.version + 1,
            evidence: Vec::new(),
            recorded_at: now,
            rolls_back: None,
            ..cur.clone()
        };
        self.db
            .write_sql(|tx| put_change(tx, &cur.id, next.version, AGAIN, None, now))?;
        self.db
            .append(LogId::Beliefs, now, &[Row::Belief(next)], None)?;
        Ok(true)
    }

    /// You contradict a belief: it closes, whatever its score.
    pub fn contradict(&self, id: &BeliefId, now: Time) -> Result<()> {
        let w = self.lock();
        let _g = w.hold();
        let Some(h) = self.held(id, now)? else {
            return Err(MemoryError::Invalid(format!("no belief {id} is held")));
        };
        if h.current().state == BeliefState::Closed {
            return Ok(());
        }
        self.close_held(&h, "you contradicted it", now, now)
    }

    /// Close every candidate whose time is up. Returns the beliefs closed.
    pub fn expire(&self, now: Time) -> Result<Vec<BeliefId>> {
        let w = self.lock();
        let _g = w.hold();
        self.expire_held(now)
    }

    pub(crate) fn expire_held(&self, now: Time) -> Result<Vec<BeliefId>> {
        let mut closed = Vec::new();
        for h in self.load(Filter::All, now)? {
            if h.origin == BeliefOrigin::Inferred
                && h.current().state == BeliefState::Candidate
                && self.expiry(h.versions[0].recorded_at) <= now
            {
                self.close_held(&h, "expired", now, now)?;
                closed.push(h.id().clone());
            }
        }
        Ok(closed)
    }

    /// Write a closed version: no step, so no new evidence, and the reason kept.
    pub(crate) fn close_held(&self, h: &Held, why: &str, until: Time, now: Time) -> Result<()> {
        let cur = h.current();
        let next = Belief {
            version: cur.version + 1,
            state: BeliefState::Closed,
            evidence: Vec::new(),
            valid_until: Some(until),
            recorded_at: now,
            rolls_back: None,
            ..cur.clone()
        };
        self.db
            .write_sql(|tx| put_change(tx, &cur.id, next.version, why, Some(why), now))?;
        self.db
            .append(LogId::Beliefs, now, &[Row::Belief(next)], None)?;
        Ok(())
    }

    /// Whether records, as (key, thread, when), make a candidate active: enough of them,
    /// from enough threads, inside one window.
    pub(crate) fn activates(&self, records: &[(String, String, Time)]) -> bool {
        let mut sorted: Vec<&(String, String, Time)> = records.iter().collect();
        sorted.sort_by_key(|r| r.2);
        sorted.iter().enumerate().any(|(i, first)| {
            let end = first.2.plus(self.rules.window);
            let inside = sorted[i..].iter().filter(|r| r.2 <= end);
            let keys: BTreeSet<&str> = inside.clone().map(|r| r.0.as_str()).collect();
            let threads: BTreeSet<&str> = inside.map(|r| r.1.as_str()).collect();
            keys.len() >= self.rules.records && threads.len() >= self.rules.threads
        })
    }
}

#[cfg(test)]
mod tests {
    use super::after_when;

    /// A person's details read "When When the draft was ready".
    #[test]
    fn a_situation_says_when_once() {
        assert_eq!(
            after_when("When the draft was ready"),
            "the draft was ready"
        );
        assert_eq!(after_when("a date slips"), "a date slips");
        assert_eq!(after_when("Whenever it rains"), "Whenever it rains");
    }
}
