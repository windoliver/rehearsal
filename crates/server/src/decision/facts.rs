//! What your own records hold that helps with a reply, brought up without being asked:
//! the days they are away, what was said about the same thing, what else is open between
//! you, and when you meet next. A few of each, each with where it comes from, and nothing
//! when nothing fits. A plain rule finds it: no model is asked and nothing is stored.
//!
//! It is for your own screen. Your agent and the terminal have doors of their own to your
//! records, which keep the rule for what stays on this machine (#263).

use super::citation::{self, Asked, standing};
use super::guidance::Practised;
use super::*;
use advisor::delivery::{clock, meetings};
use advisor::situations::asks::rule::sentences;
use advisor::situations::away::{self, away};
use commitments::{Commitments, Item, view::Way};
use intake::methods::fit::{PART, rarity, telling, written};
use jiff::civil::Date;
use kernel::nouns::{Event, Span, Value as Field};
use scoring::observe::Handles;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// One thing worth knowing before you answer.
#[derive(Serialize)]
#[serde(tag = "fact", rename_all = "snake_case")]
pub(crate) enum Fact {
    /// The days that they write they are away, now or soon. No estimate of when they reply
    /// allows for them.
    Away {
        from: String,
        until: String,
        text: String,
        source: Value,
    },
    /// A message about the same thing, with the words both share.
    Said {
        shares: Vec<String>,
        text: String,
        source: Value,
    },
    /// Something else that is open between you and them, as Today lists it.
    Open {
        way: Way,
        what: String,
        due: Option<Time>,
        item: String,
    },
    /// The next meeting that they are in too.
    Meets(Meets),
}

/// The next meeting with somebody.
#[derive(Serialize)]
pub(crate) struct Meets {
    title: String,
    at: Time,
    /// The days they write that they are away, when it falls in them.
    #[serde(skip_serializing_if = "Option::is_none")]
    away: Option<Days>,
}

/// Days in a row, both included.
#[derive(Clone, Serialize)]
pub(crate) struct Days {
    from: String,
    until: String,
}

impl From<&away::Away> for Days {
    fn from(a: &away::Away) -> Days {
        Days {
            from: a.from.to_string(),
            until: a.until.to_string(),
        }
    }
}

/// An option of yours whose days fall while the person it is about is away.
#[derive(Serialize)]
struct Clash {
    /// In your words. None when your decision names the days and no options.
    #[serde(skip_serializing_if = "Option::is_none")]
    said: Option<String>,
    #[serde(flatten)]
    days: Days,
    /// Whether every day that it names does.
    whole: bool,
}

impl Fact {
    /// The message it quotes.
    fn record(&self) -> Option<&Value> {
        match self {
            Fact::Said { source, .. } => source.get("record"),
            _ => None,
        }
    }
}

/// How many messages are brought up for the ask and for your draft, how many open items,
/// and how far ahead a meeting.
const SAID: usize = 2;
const OPEN: usize = 2;
pub(super) const AHEAD: Span = Span(7 * 86_400);
/// How rare the words that a message shares with the ask must be, taken together.
const SAME: f64 = 1.0;
/// Of the many words of a long text, how many a message must share at most.
const WORDS: usize = 4;
/// How many words an open ask shares with a decision that answers it.
const ALIKE: usize = 2;
/// How many messages are read to find those.
const READ: usize = 200;
/// How far back a message that tells of days away is read.
const TOLD: Span = Span(180 * 86_400);

/// What is worth knowing for a rehearsal: for the ask, and then for what you last wrote.
pub(super) fn worth_knowing(s: &Shared, w: &World, of: &Practised) -> Result<Vec<Fact>> {
    let handles = Handles::of_world(w);
    let ask = format!("{}\n{}", of.asked.theirs, of.asked.yours);
    let mut same = said(s, w, &handles, of, &ask)?;
    if let Some(draft) = &of.draft {
        for found in said(s, w, &handles, of, draft)? {
            if !same.iter().any(|f| f.record() == found.record()) {
                same.push(found);
            }
        }
        same.truncate(SAID + 1);
    }
    let told = told(s, w, &BTreeSet::from([&of.person]))?;
    let mut facts = Vec::from_iter(told.near().into_values());
    facts.extend(same);
    facts.extend(open(s, &handles, of)?);
    facts.extend(meets(s, w, &of.person, AHEAD, &told)?.map(Fact::Meets));
    Ok(facts)
}

/// The days that people write they are away.
pub(crate) struct Told {
    /// Each stretch with the message that tells of it, the newest message first.
    days: BTreeMap<EntityId, Vec<(away::Away, Event)>>,
    today: Date,
    /// The last day that counts as soon.
    soon: Date,
}

impl Told {
    /// Who is away now or within the week, each in the words of the newest message of
    /// theirs that says so.
    pub(crate) fn near(&self) -> BTreeMap<EntityId, Fact> {
        let next = |(person, told): (&EntityId, &Vec<(away::Away, Event)>)| {
            let near = told
                .iter()
                .filter(|(days, _)| days.until >= self.today && days.from <= self.soon);
            Some((
                person.clone(),
                fact(near.min_by_key(|(days, _)| days.from)?),
            ))
        };
        self.days.iter().filter_map(next).collect()
    }

    /// The days away of `person` that have one of those from `from` to `until`.
    fn over(&self, person: &EntityId, from: Date, until: Date) -> Option<&away::Away> {
        let told = self.days.get(person)?.iter().map(|(days, _)| days);
        told.filter(|days| days.from <= until && from <= days.until)
            .min_by_key(|days| days.from)
    }

    /// The days away that a decision has to do with: of each of `asked` those now or soon,
    /// and any that an option of yours names. Each says which options do.
    pub(super) fn beside(
        &self,
        w: &World,
        s: &Shared,
        sit: &situations::Situation,
        asked: &BTreeSet<&EntityId>,
    ) -> Result<Vec<Value>> {
        let zone = crate::delivery::config(&s.settings()).zone;
        let options = sit.choices.iter().filter_map(|c| c.said.as_deref());
        let mut named: Vec<(Option<&str>, &str)> = options
            .chain(sit.unplayed.iter().map(|u| u.said.as_str()))
            .map(|said| (Some(said), said))
            .collect();
        // With no options in your words, the days are the decision's own.
        if named.is_empty() && sit.trigger == triggers::DESCRIBED {
            named.push((None, &sit.text));
        }
        let named: Vec<_> = named
            .into_iter()
            .map(|(said, words)| (said, away::named(words, sit.raised_at, &zone)))
            .collect();
        let mut found = Vec::new();
        for person in asked {
            let near = self.near().remove(*person).map(|f| json!(f));
            for one @ (away, _) in self.days.get(*person).into_iter().flatten() {
                if away.until < self.today {
                    continue;
                }
                let inside =
                    |(from, until): &(Date, Date)| away.from <= *from && *until <= away.until;
                let clashes: Vec<Clash> = named
                    .iter()
                    .filter_map(|(said, days)| {
                        let (from, until) = days
                            .iter()
                            .find(|(from, until)| *from <= away.until && away.from <= *until)?;
                        Some(Clash {
                            said: said.map(str::to_owned),
                            days: Days {
                                from: from.to_string(),
                                until: until.to_string(),
                            },
                            whole: days.iter().all(inside),
                        })
                    })
                    .collect();
                let mut one = json!(fact(one));
                if clashes.is_empty() && near.as_ref() != Some(&one) {
                    continue;
                }
                one["name"] = json!(situations::display_name(s.db(), w, person)?);
                if !clashes.is_empty() {
                    one["clashes"] = json!(clashes);
                }
                found.push((away.from, one));
            }
        }
        found.sort_by_key(|(from, _)| *from);
        Ok(found.into_iter().map(|(_, one)| one).collect())
    }
}

fn fact((days, e): &(away::Away, Event)) -> Fact {
    Fact::Away {
        from: days.from.to_string(),
        until: days.until.to_string(),
        text: crate::map::excerpt(&days.said, citation::QUOTED),
        source: citation::observed(e),
    }
}

/// When `people` are away, in their own words.
pub(crate) fn told(s: &Shared, w: &World, people: &BTreeSet<&EntityId>) -> Result<Told> {
    let (db, now) = (s.db(), s.now());
    let mut names = BTreeMap::new();
    for person in people {
        names.insert(*person, situations::display_name(db, w, person)?);
    }
    let zone = crate::delivery::config(&s.settings()).zone;
    let mut all = Told {
        days: BTreeMap::new(),
        today: clock::date(&zone, now),
        soon: clock::date(&zone, now.plus(AHEAD)),
    };
    if names.is_empty() {
        return Ok(all);
    }
    let english: Vec<String> = away::AWAY.iter().map(|w| format!("\"{w}\"")).collect();
    // The index does not split Chinese into words.
    let chinese: Vec<String> = away::CHINESE_AWAY
        .iter()
        .map(|w| format!("instr(text, '{w}')>0"))
        .collect();
    let rows: Vec<i64> = db.read_sql(|c| {
        c.prepare(&format!(
            "SELECT rowid FROM search WHERE search MATCH ?1
             UNION SELECT rowid FROM search WHERE {} ORDER BY 1 DESC LIMIT 2000",
            chinese.join(" OR ")
        ))?
        .query_map([english.join(" OR ")], |r| r.get(0))?
        .collect()
    })?;
    let which = format!(
        "o.type='message' AND o.at>={} AND o.at<=?1 AND o.seq IN (SELECT value FROM json_each(?2))",
        now.0 - TOLD.0
    );
    let mut events = standing(db, &which, json!(rows).to_string(), now)?;
    events.sort_by_key(|e| std::cmp::Reverse(e.at));
    let handles = Handles::of_world(w);
    for e in events {
        let text = |name: &str| e.fields.get(name).and_then(Field::as_text);
        let sender = text("sender_id").and_then(|handle| handles.owner(handle));
        let Some((person, name)) = sender.and_then(|id| names.get_key_value(id)) else {
            continue;
        };
        let told = all.days.entry((*person).clone()).or_default();
        let words = sources::files::words_of(&e).unwrap_or_default();
        let words = format!("{}\n{words}", text("subject").unwrap_or_default());
        // Of days told twice, the newer words count, also once those days are over.
        let newer = told.len();
        let read = |when| away(&words, name, e.at, when, &zone);
        let mut days: Vec<_> = [now, e.at].into_iter().filter_map(read).collect();
        days.dedup();
        // The message may name others after the next.
        while let Some(last) = days.iter().map(|d| d.until).max()
            && let Some(later) = read(clock::start_of_next(&zone, last)).filter(|d| d.from > last)
        {
            days.push(later);
        }
        for days in days {
            if !told[..newer]
                .iter()
                .any(|(t, _)| t.from <= days.until && days.from <= t.until)
            {
                told.push((days, e.clone()));
            }
        }
    }
    Ok(all)
}

/// Messages with a sentence that shares enough of the words that tell what `ask` is about,
/// when few others have them. What a message quotes, and what a program wrote, is not read.
fn said(s: &Shared, w: &World, handles: &Handles, of: &Practised, ask: &str) -> Result<Vec<Fact>> {
    let (db, now) = (s.db(), s.now());
    let mut about = telling(ask);
    // Whom you write to is not what you write about.
    let names = telling(&situations::display_name(db, w, &of.person)?);
    about.retain(|start| !names.contains(start));
    if about.len() < 2 {
        return Ok(Vec::new());
    }
    let (all, having) = db.read_sql(|c| {
        let all: i64 = c.query_row("SELECT count(*) FROM observed", [], |r| r.get(0))?;
        let mut having: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
        for start in &about {
            // The index does not split Chinese into words.
            let chinese = start
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            let (which, with) = if chinese {
                ("text LIKE ?1", format!("%{start}%"))
            } else {
                ("search MATCH ?1", format!("\"{start}\"*"))
            };
            let mut q = c.prepare(&format!(
                "SELECT rowid FROM search WHERE {which} ORDER BY rowid DESC LIMIT 2000"
            ))?;
            let found = q
                .query_map([with], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            having.insert(start, found);
        }
        Ok((all as usize, having))
    })?;
    let weight: BTreeMap<&str, f64> = having
        .iter()
        .map(|(start, found)| (*start, rarity(all.max(found.len()), found.len())))
        .collect();
    let mut found: BTreeMap<i64, (usize, f64)> = BTreeMap::new();
    for (start, rows) in &having {
        for row in rows {
            let sum = found.entry(*row).or_default();
            *sum = (sum.0 + 1, sum.1 + weight[start]);
        }
    }
    // Two words say little of a long text.
    let enough = about.len().div_ceil(PART).clamp(2, WORDS);
    let mut rows: Vec<(f64, i64)> = found
        .into_iter()
        .filter(|(_, (words, sum))| *words >= enough && *sum >= SAME)
        .map(|(row, (_, sum))| (sum, row))
        .collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    rows.truncate(READ);
    let rows: Vec<i64> = rows.into_iter().map(|(_, row)| row).collect();

    struct Same {
        sum: f64,
        shares: Vec<String>,
        text: String,
        e: Event,
    }
    let which = "o.type='message' AND o.at<=?1 AND o.seq IN (SELECT value FROM json_each(?2))";
    let mut same: Vec<Same> = Vec::new();
    for e in standing(db, which, json!(rows).to_string(), now)? {
        let text = |name: &str| {
            e.fields
                .get(name)
                .and_then(Field::as_text)
                .unwrap_or_default()
        };
        let by_program = e.fields.get("automated") == Some(&Field::Bool(true))
            || sources::files::by_program(text("subject"), text("body_text"));
        let Some(words) = sources::files::words_of(&e).filter(|_| !by_program) else {
            continue;
        };
        // The ask itself, also as it came by another way, and your answer once it is sent.
        let repeats = |ask: &str| !ask.trim().is_empty() && words.contains(ask.trim());
        let known = [&of.asked.theirs, &of.asked.yours]
            .into_iter()
            .chain(&of.draft);
        if of.asked.record.as_ref() == Some(&e.id) || known.into_iter().any(|k| repeats(k)) {
            continue;
        }
        let (text, shared) = passage(&words, &crate::map::topic(&e), &about);
        let sum: f64 = shared.iter().map(|start| weight[start]).sum();
        if shared.len() < enough || sum < SAME {
            continue;
        }
        same.push(Same {
            sum,
            shares: written(ask, &shared),
            text,
            e,
        });
    }
    // Of one conversation the newest: what was said before it may not hold any more.
    same.sort_by_key(|m| std::cmp::Reverse(m.e.at));
    let mut threads = BTreeSet::new();
    same.retain(
        |m| match m.e.fields.get("thread_id").and_then(Field::as_text) {
            Some(thread) => threads.insert(thread.to_owned()),
            None => true,
        },
    );
    same.sort_by(|a, b| b.sum.total_cmp(&a.sum).then(b.e.at.cmp(&a.e.at)));
    same.truncate(SAID);
    same.into_iter()
        .map(|m| {
            let mut source = citation::observed(&m.e);
            if !scoring::observe::is_from_self(&m.e) {
                source["from"] = json!(name(s, w, handles, &m.e)?);
            }
            Ok(Fact::Said {
                shares: m.shares,
                text: m.text,
                source,
            })
        })
        .collect()
}

/// The sender's name: the one on their card, or the one the message gives.
fn name(s: &Shared, w: &World, handles: &Handles, e: &Event) -> Result<Option<String>> {
    let text = |name: &str| e.fields.get(name).and_then(Field::as_text);
    let sender = text("sender_id");
    if let Some(person) = sender.and_then(|handle| handles.owner(handle)) {
        return Ok(Some(situations::display_name(s.db(), w, person)?));
    }
    let given = text("sender_name").filter(|name| !name.trim().is_empty());
    Ok(given.or(sender).map(str::to_owned))
}

/// How many words a line has at least that is a sentence with no mark at its end. A shorter
/// one is a heading or an entry of a list.
const LINE: usize = 8;

/// Where a message says it, and the words at hand it has there: all of a short message, and
/// of a longer one the sentence with most of them. Its subject stands before it when that
/// has others.
fn passage<'a>(
    words: &str,
    topic: &str,
    about: &'a BTreeSet<String>,
) -> (String, BTreeSet<&'a str>) {
    let shares = |text: &str| -> BTreeSet<&'a str> {
        let own = telling(text);
        let shared = about.iter().filter(|start| own.contains(*start));
        shared.map(String::as_str).collect()
    };
    let words = words.trim();
    let mut best = (words.to_owned(), shares(words));
    if words.chars().count() > citation::QUOTED && !best.1.is_empty() {
        let whole = |s: &String| {
            s.ends_with(['.', '?', '!', ':', '。', '？', '！', '：'])
                || s.split_whitespace().count() >= LINE
        };
        let of = sentences(words).into_iter().filter(whole);
        // The first of those with as many.
        let most = of.map(|s| (shares(&s), s)).rev();
        let most = most.max_by_key(|(shared, _)| shared.len());
        best = most.map(|(shared, s)| (s, shared)).unwrap_or_default();
    }
    let (mut text, mut shared) = best;
    let titled = shares(topic);
    if !titled.is_subset(&shared) {
        text = format!("{topic}: {text}");
        shared.extend(titled);
    }
    (crate::map::excerpt(&text, citation::QUOTED), shared)
}

/// What you owe them and they owe you, by the lists of Today.
fn between(s: &Shared, handles: &Handles, person: &EntityId) -> Result<Vec<(Way, Item)>> {
    if !commitments::present(s.db())? {
        return Ok(Vec::new());
    }
    let all = Commitments::open(s.db())?;
    let between: BTreeSet<String> = all
        .between(person, handles)?
        .into_iter()
        .map(|b| b.item)
        .collect();
    if between.is_empty() {
        return Ok(Vec::new());
    }
    let lists = all.lists(&wire::yours(&s.settings()), s.now())?;
    let you = lists.you_owe.into_iter().map(|i| (Way::YouOwe, i.item));
    let they = lists
        .owed_to_you
        .into_iter()
        .map(|i| (Way::OwedToYou, i.item));
    Ok(you
        .chain(they)
        .filter(|(_, i)| between.contains(&i.id))
        .collect())
}

/// Their newest ask on your list, in the words of its message.
pub(crate) fn newest_ask(s: &Shared, w: &World, person: &EntityId) -> Result<Asked> {
    let open = between(s, &Handles::of_world(w), person)?;
    let asks = open.iter().filter(|(way, _)| *way == Way::YouOwe);
    match asks.max_by_key(|(_, i)| i.found_at) {
        Some((_, i)) => Asked::item(s.db(), i.record.as_str(), &i.sentence, s.now()),
        None => Ok(Asked::default()),
    }
}

/// What else is open between you, the next date first.
fn open(s: &Shared, handles: &Handles, of: &Practised) -> Result<Vec<Fact>> {
    let mut open = between(s, handles, &of.person)?;
    let same = |i: &Item| {
        of.item.as_ref() == Some(&i.id)
            || of.asked.record.as_ref() == Some(&i.record)
            || of.asked.theirs.contains(&i.sentence)
    };
    open.retain(|(_, i)| !same(i));
    open.sort_by_key(|(_, i)| (i.due.is_none(), i.due, std::cmp::Reverse(i.found_at)));
    // Asked again in the same words, it is one thing.
    let mut seen = BTreeSet::new();
    open.retain(|(way, i)| seen.insert((*way == Way::YouOwe, i.what.clone())));
    open.truncate(OPEN);
    Ok(open
        .into_iter()
        .map(|(way, i)| Fact::Open {
            way,
            what: i.what,
            due: i.due,
            item: i.id,
        })
        .collect())
}

/// The message that a decision about somebody answers, in their words: the one that raised
/// it or, for a decision you put in your own words, an ask of theirs that is still open or a
/// message of theirs on the same thing. None when no record of theirs shares its words.
pub(super) fn answers(s: &Shared, w: &World, sit: &situations::Situation) -> Result<Option<Value>> {
    let asked = Asked::of(s.db(), sit, s.now())?;
    let handles = Handles::of_world(w);
    let theirs = |record: &str, text: Option<&str>| -> Result<Option<Value>> {
        let e = standing(s.db(), "o.at<=?1 AND o.id=?2", record, s.now())?.pop();
        let Some(e) = e.filter(|e| !scoring::observe::is_from_self(e)) else {
            return Ok(None);
        };
        let words = sources::files::words_of(&e).unwrap_or_default();
        let mut source = citation::observed(&e);
        source["from"] = json!(name(s, w, &handles, &e)?);
        let text = text.map_or_else(|| citation::quoted(words), str::to_owned);
        Ok((!text.is_empty()).then(|| json!({"text": text, "source": source})))
    };
    if let Some(record) = &asked.record {
        return theirs(record.as_str(), None);
    }
    let about = telling(&asked.yours);
    let names = telling(&situations::display_name(s.db(), w, &sit.subject)?);
    let shared = |i: &Item| {
        let words = telling(&i.sentence);
        let same = about
            .intersection(&words)
            .filter(|start| !names.contains(*start));
        same.count()
    };
    let open = between(s, &handles, &sit.subject)?;
    let asks = open.iter().filter(|(way, _)| *way == Way::YouOwe);
    let asks = asks
        .map(|(_, i)| (shared(i), i))
        .filter(|(n, _)| *n >= ALIKE);
    if let Some((_, i)) = asks.max_by_key(|(n, i)| (*n, i.found_at))
        && let Some(found) = theirs(i.record.as_str(), None)?
    {
        return Ok(Some(found));
    }
    let of = Practised::deciding(sit, asked);
    let who = situations::display_name(s.db(), w, &sit.subject)?;
    for fact in said(s, w, &handles, &of, &of.asked.yours)? {
        if let Fact::Said { text, source, .. } = &fact
            && source["from"] == json!(who)
            && let Some(record) = source["record"].as_str()
        {
            return theirs(record, Some(text));
        }
    }
    Ok(None)
}

/// The next meeting with a person in the time ahead, and whether they are away then.
pub(crate) fn meets(
    s: &Shared,
    w: &World,
    person: &EntityId,
    ahead: Span,
    told: &Told,
) -> Result<Option<Meets>> {
    let now = s.now();
    let events = standing(s.db(), "o.type=?2", meetings::CALENDAR, now)?;
    let zone = crate::delivery::config(&s.settings()).zone;
    let last = clock::date(&zone, now.plus(ahead));
    let found = meetings::ahead(s.db(), w, &events, &zone, now, last)?;
    let mut with = found.into_iter().filter(|m| m.people.contains(person));
    Ok(with.find_map(|m| {
        let at = m.start?;
        let (from, until) = m.days;
        let away = told.over(person, from, until).map(Days::from);
        Some(Meets {
            title: m.title,
            at,
            away,
        })
    }))
}
