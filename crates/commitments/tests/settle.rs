//! Whether a promise was kept (Builds 5 and 9; Done when 1 and 4). It settles by rule
//! where a record shows it; otherwise the judge of 3.3 reads later records against the
//! rubric this package writes. An item past its date and grace ends broken only when its
//! source was read past that and every later record was read; with no record and no
//! rubric it stays unobserved, and the judge is never asked to guess.

mod support;

use commitments::extract::{Extraction, FoundKind, NoPeople};
use commitments::records::Texts;
use commitments::view::Lists;
use commitments::{Commitments, Found, Reader, State, kept};
use judge::Judge;
use kernel::nouns::{Time, Value};
use scoring::calendar::WorkingHours;
use support::*;

/// Store one message and keep what it states.
fn says(
    c: &Commitments<'_>,
    id: &str,
    at: Time,
    from: &str,
    to: &str,
    thread: &str,
    found: &[Found],
) -> Vec<String> {
    let body = found
        .first()
        .map_or("An invented note.".to_owned(), |f| f.sentence.clone());
    let e = message(id, at, MAIL, from, &[to], thread, &body);
    put(c.db(), &e, at);
    let record = record_of(c.db(), &e.id);
    c.apply(
        &record,
        &Extraction {
            found: found.to_vec(),
            label: String::new(),
        },
        &NoPeople,
        at,
    )
    .unwrap()
    .items
}

/// Maya's promise to send the report by Friday 9 January.
fn report() -> Found {
    promise(
        "I'll send the report by Friday.",
        "send the report",
        "author",
        "recipient",
        Some("2026-01-09"),
        0.9,
    )
}

/// The end of Friday 9 January and its 3 days of grace.
fn end() -> Time {
    t("2026-01-12T23:59:59Z")
}

fn utc() -> WorkingHours {
    WorkingHours::office(jiff::tz::TimeZone::UTC)
}

#[test]
fn a_promise_only_to_write_back_is_kept_by_rule_when_its_owner_writes() {
    let folder = Folder::graduated("settle-rule");
    let model = Stored::default();
    let c = folder.commitments();
    let reply = Found {
        kind: FoundKind::Reply,
        ..promise(
            "I'll get back to you by Thursday.",
            "get back to you",
            "author",
            "recipient",
            Some("2026-01-08"),
            0.9,
        )
    };
    let id = says(&c, "m1", start(), MAYA, YOU, "q", &[reply]).remove(0);
    says(&c, "m2", start().plus(days(1)), YOU, MAYA, "q", &[]);
    says(&c, "m3", start().plus(days(2)), MAYA, YOU, "q", &[]);
    let read = c.read(None, start().plus(days(2))).unwrap();
    assert_eq!((read.by_rule, read.by_judge, read.done), (1, 0, 1));
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!((item.state, item.kept), (State::Done, Some(true)));
    assert_eq!(model.calls().len(), 0, "no model call");
}

/// Issue #234: an automatic reply is not its owner writing back. Your word on the sender
/// stands over the mark.
#[test]
fn an_automatic_reply_keeps_no_promise_to_write_back() {
    let folder = Folder::graduated("settle-automatic");
    let c = folder.commitments();
    let reply = Found {
        kind: FoundKind::Reply,
        ..promise(
            "I'll get back to you by Thursday.",
            "get back to you",
            "author",
            "recipient",
            Some("2026-01-08"),
            0.9,
        )
    };
    let id = says(&c, "m1", start(), MAYA, YOU, "q", &[reply]).remove(0);
    let at = start().plus(days(1));
    let mut away = message("m2", at, MAIL, MAYA, &[YOU], "q", "I am away until Monday.");
    away.fields.insert("automated".into(), Value::Bool(true));
    put(c.db(), &away, at);
    let state = || c.item(&id).unwrap().unwrap().state;

    let read = c.read(None, at).unwrap();
    assert_eq!((read.done, read.unread), (0, 0), "{read:?}");
    assert_eq!(state(), State::Open);
    c.read(None, at).unwrap();
    assert_eq!(state(), State::Open, "read again, it is still no answer");

    ingest::Senders::open(c.db())
        .unwrap()
        .overrule(MAYA, Some(false), at)
        .unwrap();
    assert_eq!(c.read(None, at).unwrap().done, 1);
    assert_eq!(state(), State::Done);
}

#[test]
fn the_judge_reads_a_later_record_as_done_or_released() {
    let folder = Folder::graduated("settle-judge");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let c = folder.commitments();

    let sent = says(&c, "a1", start(), MAYA, YOU, "a", &[report()]).remove(0);
    let let_off = says(&c, "b1", start(), MAYA, YOU, "b", &[report()]).remove(0);
    model.judges("a2", "neither");
    model.judges("a3", "done");
    model.judges("b2", "released");
    says(&c, "a2", t("2026-01-08T09:00:00Z"), MAYA, YOU, "a", &[]);
    says(&c, "b2", t("2026-01-08T10:00:00Z"), YOU, MAYA, "b", &[]);
    says(&c, "a3", t("2026-01-10T09:00:00Z"), MAYA, YOU, "a", &[]);
    let read = c.read(Some(reader), t("2026-01-10T10:00:00Z")).unwrap();
    assert_eq!((read.by_judge, read.done, read.released), (3, 1, 1));

    let sent = c.item(&sent).unwrap().unwrap();
    assert_eq!(
        (sent.state, sent.kept),
        (State::Done, Some(false)),
        "done, a day late"
    );
    assert_eq!(c.item(&let_off).unwrap().unwrap().state, State::Released);

    // The judge was given the later record and the promise's own record, for each item.
    let asked: Vec<String> = model
        .calls()
        .iter()
        .filter_map(|call| first_record(&call.prompt).map(str::to_owned))
        .collect();
    assert!(asked.iter().any(|r| r.starts_with("a3~")));
    let a3 = model
        .calls()
        .into_iter()
        .find(|call| first_record(&call.prompt).is_some_and(|r| r.starts_with("a3~")))
        .unwrap();
    assert!(
        a3.prompt.contains("I'll send the report by Friday."),
        "the promise's sentence is read with it"
    );
}

/// A day was kept until its last second in UTC, so what was due that day was late from
/// 16:00 in California, and in Tokyo not before 09:00 the next morning.
#[test]
fn a_day_ends_where_you_are_before_an_item_is_late() {
    let folder = Folder::graduated("settle-late");
    let c = folder.commitments();
    says(&c, "d1", start(), MAYA, YOU, "d", &[report()]);
    let late = |zone: &str, now: &str| {
        let hours = WorkingHours::office(jiff::tz::TimeZone::get(zone).unwrap());
        c.lists(&hours, t(now)).unwrap().owed_to_you[0].late
    };
    // Friday 9 January: the last minute of it, and the minute after, on each clock.
    for (zone, last, next) in [
        ("UTC", "2026-01-09T23:59:00Z", "2026-01-10T00:00:00Z"),
        (
            "America/Los_Angeles",
            "2026-01-10T07:59:00Z",
            "2026-01-10T08:00:00Z",
        ),
        ("Asia/Tokyo", "2026-01-09T14:59:00Z", "2026-01-09T15:00:00Z"),
    ] {
        assert_eq!(
            (late(zone, last), late(zone, next)),
            (false, true),
            "{zone}"
        );
    }
}

#[test]
fn past_date_and_grace_with_its_source_read_past_and_every_record_read_it_is_broken() {
    let folder = Folder::graduated("settle-broken");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let c = folder.commitments();

    let read = says(&c, "a1", start(), MAYA, YOU, "a", &[report()]).remove(0);
    let unread = says(&c, "b1", start(), MAYA, YOU, "b", &[report()]).remove(0);
    model.judges("a2", "neither");
    says(&c, "a2", t("2026-01-08T09:00:00Z"), MAYA, YOU, "a", &[]);
    let after = end().plus(hours(1));

    // Inside the grace: late, not ended.
    let friday_night = t("2026-01-10T09:00:00Z");
    c.review(Some(reader), friday_night).unwrap();
    let lists: Lists = c.lists(&utc(), friday_night).unwrap();
    let shown = lists
        .owed_to_you
        .iter()
        .find(|s| s.item.id == read)
        .unwrap();
    assert!(shown.late);
    assert_eq!(shown.item.state, State::Open);

    // Past the grace, the source is read only to before the end: no one can say.
    read_to(&folder, MAIL, end().plus(hours(-2)), after);
    c.review(Some(reader), after).unwrap();
    assert_eq!(
        c.item(&read).unwrap().unwrap().state,
        State::Open,
        "not yet: the source was not read past the end"
    );
    let unread_item = c.item(&unread).unwrap().unwrap();
    assert_eq!(unread_item.state, State::Open);

    // Read past the end, and the one later record was read as neither: broken.
    let later = after.plus(hours(1));
    read_to(&folder, MAIL, end().plus(hours(1)), later);
    let reviewed = c.review(Some(reader), later.plus(hours(1))).unwrap();
    assert_eq!(c.item(&read).unwrap().unwrap().state, State::Broken);
    // The other promise had no later record at all, and its source was read: broken too.
    assert_eq!(c.item(&unread).unwrap().unwrap().state, State::Broken);
    assert_eq!(reviewed.broken, 2);
}

#[test]
fn with_no_record_and_no_rubric_it_stays_unobserved_and_the_judge_never_guesses() {
    let folder = Folder::graduated("settle-unobserved");
    let model = Stored::default();
    let _gateway = gateway(folder.db.clone(), &model);
    let c = folder.commitments();

    // No rubric to read with: a later record, and its source read past the end.
    let no_rubric = says(&c, "a1", start(), MAYA, YOU, "a", &[report()]).remove(0);
    // No record at all.
    let no_record = says(&c, "b1", start(), MAYA, YOU, "b", &[report()]).remove(0);
    says(&c, "a2", t("2026-01-08T09:00:00Z"), MAYA, YOU, "a", &[]);

    // Both sources read past the end.
    let after = end().plus(hours(2));
    read_to(&folder, MAIL, after, after);
    c.review(None, after).unwrap();
    assert_eq!(
        c.item(&no_rubric).unwrap().unwrap().state,
        State::Unobserved,
        "a source read, no rubric"
    );
    assert_eq!(
        c.item(&no_record).unwrap().unwrap().state,
        State::Unobserved,
        "no record, no rubric"
    );
    assert_eq!(
        model.calls().len(),
        0,
        "without a rubric the judge is never asked"
    );
}

#[test]
fn a_record_the_judge_cannot_read_is_not_taken_as_not_done() {
    let folder = Folder::graduated("settle-unread");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let c = folder.commitments();

    // No reply is stored for the later record: the judge reads nothing in it.
    let id = says(&c, "c1", start(), MAYA, YOU, "c", &[report()]).remove(0);
    says(&c, "c2", t("2026-01-08T09:00:00Z"), MAYA, YOU, "c", &[]);
    let after = end().plus(hours(2));
    read_to(&folder, MAIL, after, after);
    c.review(Some(reader), after).unwrap();
    assert_eq!(
        c.item(&id).unwrap().unwrap().state,
        State::Open,
        "it waits for the record to be read"
    );
    assert!(model.judge_calls() > 0, "the judge was asked");

    c.review(Some(reader), end().plus(days(3)).plus(hours(1)))
        .unwrap();
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!(
        (item.state, item.kept),
        (State::Unobserved, None),
        "then unobserved, never broken"
    );
}

#[test]
fn an_item_with_no_date_ends_unobserved_at_its_review_date() {
    let folder = Folder::graduated("settle-undated");
    let c = folder.commitments();
    let undated = promise(
        "I'll look into the invoice.",
        "look into the invoice",
        "author",
        "recipient",
        None,
        0.9,
    );
    let id = says(&c, "m1", start(), MAYA, YOU, "inv", &[undated]).remove(0);
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!(item.review_at, Some(start().plus(days(14))));
    read_to(
        &folder,
        MAIL,
        start().plus(days(20)),
        start().plus(days(20)),
    );
    c.review(None, start().plus(days(14))).unwrap();
    assert_eq!(
        c.item(&id).unwrap().unwrap().state,
        State::Open,
        "on the review date"
    );
    c.review(None, start().plus(days(14)).plus(kernel::nouns::Span(1)))
        .unwrap();
    assert_eq!(
        c.item(&id).unwrap().unwrap().state,
        State::Unobserved,
        "after it"
    );
}

#[test]
fn at_risk_when_the_forecast_is_under_half_with_two_working_days_or_fewer_left() {
    let folder = Folder::graduated("settle-risk");
    let model = Stored::default();
    let gateway = gateway(folder.db.clone(), &model);
    let texts = Texts { db: &folder.db };
    let rubric = kept::rubric();
    let judge = Judge::new(&gateway, &folder.db, &texts, vec![rubric.clone()]).unwrap();
    let reader = Reader {
        rubric: &rubric,
        verdict: &judge,
    };
    let c = folder.commitments();

    // Maya broke a dated promise before.
    says(
        &c,
        "old",
        t("2025-12-01T09:00:00Z"),
        MAYA,
        YOU,
        "old",
        &[promise(
            "I'll send the plan by Friday.",
            "send the plan",
            "author",
            "recipient",
            Some("2025-12-05"),
            0.9,
        )],
    );
    read_to(
        &folder,
        MAIL,
        t("2025-12-10T00:00:00Z"),
        t("2025-12-10T00:00:00Z"),
    );
    c.review(Some(reader), t("2025-12-10T00:00:00Z")).unwrap();
    assert_eq!(
        c.kept_rate(MAYA, start()).unwrap(),
        kept::KeptRate { kept: 0, of: 1 }
    );

    // Monday morning: one promise due Tuesday, one due the Friday after next.
    let soon = says(
        &c,
        "s1",
        start(),
        MAYA,
        YOU,
        "s",
        &[promise(
            "Tuesday.",
            "send the budget",
            "author",
            "recipient",
            Some("2026-01-06"),
            0.9,
        )],
    )
    .remove(0);
    let far = says(
        &c,
        "f1",
        start(),
        MAYA,
        YOU,
        "f",
        &[promise(
            "Next Friday.",
            "send the slides",
            "author",
            "recipient",
            Some("2026-01-16"),
            0.9,
        )],
    )
    .remove(0);
    let lists = c.lists(&utc(), start()).unwrap();
    let shown = |id: &str| {
        lists
            .owed_to_you
            .iter()
            .find(|s| s.item.id == id)
            .unwrap()
            .clone()
    };
    let (soon, far) = (shown(&soon), shown(&far));
    assert!(soon.item.p_kept.unwrap() < 0.5, "{:?}", soon.item.p_kept);
    assert!(soon.at_risk, "under half, two working days or fewer left");
    assert!(
        !far.at_risk,
        "under half, but more than two working days left"
    );
    assert_eq!(soon.record_of_owner, kept::KeptRate { kept: 0, of: 1 });
}
