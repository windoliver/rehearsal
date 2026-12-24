//! #28. Guidance can be scored, but cannot manufacture evidence.
#[path = "../../learn/tests/support/mod.rs"]
mod support;
use intake::methods::{Catalog, ClaimTie, Compiled, Library, Origin, Source, State, Statement};
use kernel::api::{Cut, LogId, Row, Store};
use kernel::schema::{Grounding, load_pack};
use scoring::ledger::PAST_FREQUENCY;
use support::*;

fn people_catalog() -> Catalog {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    Catalog::from_packs(&[load_pack(&path, &[]).unwrap()])
}

#[test]
fn only_verbatim_passages_are_records_and_claims_never_supply_evidence() {
    let db = folder("passages");
    let now = t("2026-12-02T08:00:00Z");
    let lib = Library::new(&db, now);
    let text = "Claim: Earlier warnings help.\nMove: Ask for time.\nCue: No reply.\nMeasure: Days to reply?";
    let draft = lib
        .draft(Source {
            name: "Planning notes".into(),
            origin: Origin::Given,
            text: text.into(),
        })
        .unwrap();
    assert_eq!(draft.len(), 4);
    assert!(draft.iter().all(|s| s.state == State::Draft
        && s.passage.as_ref().is_some_and(|p| text.contains(p))
        && s.compiled.is_none()));
    let catalog = people_catalog();
    let claim = lib.accept(&draft[0].id, &catalog, None).unwrap();
    assert_eq!(claim.state, State::Note);
    let Some(Compiled::Claim(b)) = claim.compiled else {
        panic!()
    };
    assert_eq!(b.grounding, Grounding::Assumed);
    assert!(b.of.contains("Planning notes") && b.evidence.is_empty());
    assert!(lib.accept(&draft[0].id, &catalog, None).is_err());
    assert!(matches!(
        lib.accept(&draft[1].id, &catalog, Some("people/person_ask_them"))
            .unwrap()
            .compiled,
        Some(Compiled::Move(_))
    ));
    assert!(matches!(
        lib.accept(&draft[2].id, &catalog, Some("people/no_reply-v1"))
            .unwrap()
            .compiled,
        Some(Compiled::Cue(_))
    ));
    assert!(matches!(
        lib.accept(&draft[3].id, &catalog, Some("people/replies_within-v1"))
            .unwrap()
            .compiled,
        Some(Compiled::Measure(_))
    ));
    for origin in [Origin::Named, Origin::Model] {
        let draft = lib
            .draft(Source {
                name: "A handbook".into(),
                origin,
                text: "Move: Do a new thing.\nAvoid delay.".into(),
            })
            .unwrap();
        assert!(
            draft
                .iter()
                .all(|s| s.passage.is_none() && s.source_label().contains("recalled"))
        );
        assert_eq!(
            lib.accept(&draft[0].id, &catalog, None).unwrap().state,
            State::Note
        );
        lib.reject(&draft[1].id).unwrap();
    }
    let records = db.read(LogId::Observed, &Cut { recorded_at: now }).unwrap();
    assert_eq!(records.rows.len(), 1);
    assert!(
        matches!(&records.rows[0],Row::Event(e) if e.kind.as_str()=="methods/document" && e.entities.is_empty() && e.fields["document"].as_text()==Some(text))
    );
    assert_eq!(
        lib.statements()
            .unwrap()
            .iter()
            .filter(|s| s.state == State::Rejected)
            .count(),
        2
    );
}

#[test]
fn a_use_counts_once_at_settlement_and_the_tenth_can_retire_a_statement() {
    let db = folder("method-ledger");
    let now = t("2026-12-02T08:00:00Z");
    let lib = Library::new(&db, now);
    let s = lib
        .draft(Source {
            name: "Trials".into(),
            origin: Origin::Model,
            text: "Claim: Ranges help.".into(),
        })
        .unwrap()
        .remove(0);
    let f = forecast(REPLY, MAYA, now, now.plus(days(1)), yes_no(0.5), vec![]);
    assert!(lib.used(&s.id, &f.id).is_err());
    let catalog = people_catalog();
    lib.accept(&s.id, &catalog, None).unwrap();
    assert!(lib.used(&s.id, &f.id).is_err());
    lib.set_tie(&s.id, &catalog, Some(ClaimTie::Kind(PERSON.into())))
        .unwrap();
    for i in 1..=10 {
        let at = now.plus(days(i));
        let f = forecast(REPLY, MAYA, now, at, yes_no(0.5), vec![]);
        let lib = Library::new(&db, at);
        lib.used(&s.id, &f.id).unwrap();
        lib.used(&s.id, &f.id).unwrap();
        append(
            &db,
            at,
            scored(
                &f,
                yes(),
                at,
                if i <= 3 { 0.1 } else { 0.6 },
                &[(PAST_FREQUENCY, 0.4)],
            ),
        );
        let row = lib.statements().unwrap().remove(0);
        assert_eq!(row.helped + row.harmed, i as usize);
        assert_eq!(
            row.state,
            if i < 10 { State::InUse } else { State::Retired }
        );
    }
    let lib = Library::new(&db, now.plus(days(11)));
    assert!(lib.used(&s.id, &f.id).is_err());
    assert!(lib.set_tie(&s.id, &catalog, None).is_err());
    let s = lib.statements().unwrap().remove(0);
    assert_eq!((s.helped, s.harmed), (3, 7));
}

#[test]
fn recalling_a_title_or_topic_cannot_invent_a_passage() {
    let db = std::sync::Arc::new(folder("method-recall"));
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let model = Fixed::new(r#"{"guidance":"Measure: Response within 1.5 days?"}"#);
    let gateway = gateway(
        db.clone(),
        model.clone(),
        false,
        vec![intake::methods::recall_prompt()],
    );
    for origin in [Origin::Named, Origin::Model] {
        let source = Source {
            name: "Planning".into(),
            origin,
            text: String::new(),
        };
        let rows = lib.draft(source.recall(&gateway).unwrap()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "Response within 1.5 days?");
        assert!(rows[0].passage.is_none() && rows[0].source_label().contains("recalled"));
    }
    assert_eq!(model.calls().len(), 2);
    assert!(
        Source {
            name: "My guide".into(),
            origin: Origin::Given,
            text: String::new()
        }
        .recall(&gateway)
        .is_err()
    );
}

#[test]
fn a_long_guide_yields_a_short_review_with_whole_exercises_and_verbatim_sources() {
    use intake::methods::Kind;
    let db = folder("outline");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let text = format!(
        "{}\nDia 1, o horário. Observe o prazo. Anote a hora.\nDia 2, a pergunta. Qual foi o atraso?\nDia 3, o pedido. Peça um exemplo.\nFim.",
        "Uma história. ".repeat(90)
    );
    let rows = lib
        .draft(Source {
            name: "Prática".into(),
            origin: Origin::Given,
            text: text.clone(),
        })
        .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0].passage.as_deref(),
        Some("Dia 1, o horário. Observe o prazo. Anote a hora.")
    );
    assert_eq!(rows[0].kind, Kind::Measure);
    assert_eq!(rows[2].kind, Kind::Move);
    assert!(
        rows.iter()
            .all(|r| r.state == State::Draft && text.contains(r.passage.as_ref().unwrap()))
    );
    let prose = format!(
        "{}\nWhen a sample arrives, check the log.\nTrack the elapsed time.",
        "A long history. ".repeat(100)
    );
    let points = lib
        .draft(Source {
            name: "Guide".into(),
            origin: Origin::Given,
            text: prose,
        })
        .unwrap();
    assert!(points.len() <= 7);
    assert!(points.iter().any(|r| r.kind == Kind::Cue));
    assert!(points.iter().any(|r| r.kind == Kind::Measure));
}

fn guide(text: &str) -> Source {
    Source {
        name: "Shift handbook".into(),
        origin: Origin::Given,
        text: text.into(),
    }
}

#[test]
fn html_guide_keeps_the_nine_sections_of_each_chapter_and_only_visible_text() {
    let db = folder("chapters");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let html = include_str!("fixtures/shift-guide.html");
    let rows = lib.draft(guide(html)).unwrap();
    assert_eq!(rows.len(), 27);
    for (group, title) in rows
        .chunks(9)
        .zip(["Intake & triage", "Handoff", "Closeout"])
    {
        for (row, section) in group.iter().zip([
            "The idea",
            "How to do it",
            "Typical situations",
            "Worked example",
            "Evidence",
            "Limits",
            "Mistakes",
            "Practice",
            "Sources",
        ]) {
            assert_eq!(row.chapter.as_deref(), Some(title));
            assert_eq!(row.section.as_deref(), Some(section));
            for text in [&row.text, row.passage.as_ref().unwrap()] {
                assert!(
                    !text.contains('<') && !text.contains("&gt;") && !text.contains("&amp;"),
                    "{text}"
                );
                assert!(
                    !text.contains("would you") && !text.contains("answer"),
                    "{text}"
                );
            }
        }
        assert_eq!(group[4].kind, intake::methods::Kind::Measure);
    }
    assert_eq!(
        rows[0].passage.as_deref(),
        Some("Claim: A clear owner saves time.")
    );
    assert_eq!(rows[3].text, "New -> assigned.");
    assert_eq!(rows[8].text, "See the queue log.");
}

#[test]
fn section_limits_leave_room_for_late_chapters_and_keep_document_order() {
    let db = folder("limits");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let chapter = |i| {
        format!(
            "# Round {i}\n## Plan\n{}",
            (1..=10)
                .map(|j| format!("- **Ask** for [update](link) `{i}-{j}`.\n"))
                .collect::<String>()
        )
    };
    let small = (1..=3).map(chapter).collect::<String>();
    let rows = lib.draft(guide(&small)).unwrap();
    assert_eq!(rows.len(), 21);
    assert_eq!(rows[7].text, "Ask for update 2-1.");
    let big = (1..=40).map(chapter).collect::<String>();
    let rows = lib.draft(guide(&big)).unwrap();
    assert_eq!(rows.len(), 200);
    assert_eq!(rows[199].text, "Ask for update 40-5.");
}

/// #190, point 2: a guide with more sections than one review takes still drafts points in
/// every chapter, also when the chapters sit under the parts of a book.
#[test]
fn a_guide_with_more_than_200_sections_drafts_points_in_every_chapter() {
    const CHAPTERS: usize = 30;
    for parts in [0, 3] {
        let db = folder("every-chapter");
        let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
        let level = if parts > 0 { "##" } else { "#" };
        let mut text = String::new();
        for c in 0..CHAPTERS {
            if parts > 0 && c % (CHAPTERS / parts) == 0 {
                text += &format!("# Part {c}\n");
            }
            text += &format!("{level} Round {c}\n");
            for s in 1..=9 {
                text += &format!("{level}# Step {s}\nAsk for update {c}-{s}.\n");
            }
        }
        let rows = lib.draft(guide(&text)).unwrap();
        assert_eq!(rows.len(), 200, "{parts} parts");
        let drafted: Vec<(usize, usize)> = rows
            .iter()
            .map(|r| r.text.strip_prefix("Ask for update ").unwrap())
            .map(|r| r.trim_end_matches('.').split_once('-').unwrap())
            .map(|(c, s)| (c.parse().unwrap(), s.parse().unwrap()))
            .collect();
        assert!(drafted.is_sorted(), "{parts} parts: the document's order");
        for c in 0..CHAPTERS {
            let points = drafted.iter().filter(|(round, _)| *round == c).count();
            assert!(
                (6..=7).contains(&points),
                "{parts} parts, round {c}: {points}"
            );
        }
    }
}

/// #190, points 1 and 2: a web page has headings of its own beside the title of the guide.
/// The chapters are the headings under that title, as they are when it stands alone. The
/// menu and the title's own line come before the chapters with repeated sections, so they
/// are front matter and give no draft.
#[test]
fn the_title_of_a_guide_is_not_a_chapter_when_the_page_has_other_headings() {
    let db = folder("page-title");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let mut text = "# Menu\nAsk for a map.\n# Handbook\nAsk for a copy.\n".to_owned();
    for c in 1..=3 {
        text += &format!("## Round {c}\nAsk who leads {c}.\n");
        for s in 1..=4 {
            text += &format!("### Step {s}\nAsk for update {c}-{s}.\n");
        }
    }
    text += "# Contact\nAsk for a call.";
    let rows = lib.draft(guide(&text)).unwrap();
    let at = |r: &Statement| (r.chapter.clone().unwrap(), r.section.clone());
    assert_eq!(rows.len(), 16);
    assert_eq!(at(&rows[0]), ("Round 1".into(), None));
    assert_eq!(at(&rows[14]), ("Round 3".into(), Some("Step 4".into())));
    assert_eq!(at(&rows[15]), ("Contact".into(), None));
    // Chapters of their own keep their names, however their sections nest.
    let chapters =
        "# Calls\n## Plan\n### First\nAsk once.\n# Notes\n## Plan\n### First\nAsk twice.";
    let rows = lib.draft(guide(chapters)).unwrap();
    assert_eq!(at(&rows[0]), ("Calls".into(), Some("Plan / First".into())));
    assert_eq!(at(&rows[1]), ("Notes".into(), Some("Plan / First".into())));
}

#[test]
fn questions_need_a_count_or_a_resolution_rule_even_with_a_measure_label() {
    use intake::methods::Kind;
    let db = folder("questions");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let rows = lib
        .draft(guide(
            "How do you answer?\nMeasure: What feels right?\nWhat do you mean by trust?\n\
             Do you remember the first day?\nWhat was the reply rate?\n\
             How many tickets closed?\nDid the call end by noon?\nCount replies.\n\
             Was it delivered? Resolve yes if the receipt is signed.\nRecord your thoughts.",
        ))
        .unwrap();
    let measures = rows
        .iter()
        .filter(|r| r.kind == Kind::Measure)
        .map(|r| r.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        measures,
        [
            "What was the reply rate?",
            "How many tickets closed?",
            "Did the call end by noon?",
            "Count replies.",
            "Was it delivered? Resolve yes if the receipt is signed."
        ]
    );
}

#[test]
fn agent_excerpts_must_match_the_named_section_and_limits_before_any_write() {
    use serde_json::{from_value, json};
    let db = folder("section-handoff");
    let now = t("2026-12-02T08:00:00Z");
    let lib = Library::new(&db, now);
    let source = || {
        guide(
            "# First\n## Practice\nAsk **once**. Offer a date. Check the log. Call back.\n\
         Pick a day. Confirm it. Record it. Keep a copy. How do you answer?\n\
         ## Evidence\nCheck the receipt.\n# Last\n## Practice\nAsk twice.",
        )
    };
    let point = |chapter: &str, section: &str, passage: &str| json!({"chapter":chapter, "section":section, "passage":passage, "text":passage, "kind":"move"});
    let practice = |passage: &str| point("First", "Practice", passage);
    let mut valid = [
        "Ask once.",
        "Offer a date.",
        "Check the log.",
        "Call back.",
        "Pick a day.",
        "Confirm it.",
        "Record it.",
    ]
    .map(practice)
    .to_vec();
    let draft = |batch| lib.draft_points(source(), Some(from_value(batch).unwrap()));
    let mut too_many = valid.clone();
    too_many.push(practice("Keep a copy."));
    for bad in [
        json!([valid[0], practice("Ask twice.")]),
        json!([practice("Check the receipt.")]),
        json!([practice("**once**")]),
        json!([{"passage":"Ask once.","kind":"move","text":"Check."}]),
        json!([{"chapter":"First","section":"Practice","passage":"How do you answer?","kind":"measure","text":"How do you answer?"}]),
        json!([{"chapter":"First","section":"Practice","passage":"Ask once.","kind":"move","text":"Ask once.","stance":{"on":"channel","way":"sideways"}}]),
        json!(too_many),
    ] {
        assert!(draft(bad).is_err());
    }
    assert!(
        draft(json!(vec![valid[0].clone(); 201]))
            .unwrap_err()
            .to_string()
            .contains("200")
    );
    assert!(lib.statements().unwrap().is_empty());
    assert!(
        db.read(LogId::Observed, &Cut { recorded_at: now })
            .unwrap()
            .rows
            .is_empty()
    );
    valid.push(point("First", "Evidence", "Check the receipt."));
    valid.push(point("Last", "Practice", "Ask twice."));
    let rows = draft(json!(valid)).unwrap();
    assert_eq!(rows.len(), 9);
    assert_eq!(rows[7].section.as_deref(), Some("Evidence"));
    assert_eq!(rows[8].chapter.as_deref(), Some("Last"));
}

#[test]
fn revised_guides_keep_reviewed_wording_and_notes_but_replace_obsolete_guidance() {
    let db = folder("revision");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let old = lib
        .draft(guide(
            "# Calls\n## First\nClaim: Names help.\nAsk once.\nClaim: Wait a week.\nOld draft.",
        ))
        .unwrap();
    let cat = people_catalog();
    lib.accept_review(
        &old[0].id,
        &cat,
        None,
        None,
        Some("Use a name."),
        Some(ClaimTie::Kind(PERSON.into())),
    )
    .unwrap();
    lib.accept(&old[1].id, &cat, None).unwrap();
    lib.accept(&old[2].id, &cat, None).unwrap();
    let changed = "# Calls\n## Next\nClaim: Wait two days.\nAsk once.\nClaim: **Names** help.";
    lib.draft(guide(changed)).unwrap();
    let rows = lib.statements().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].state, State::Draft);
    assert_eq!(rows[0].text, "Wait two days.");
    assert_eq!(rows[1].id, old[1].id);
    assert_eq!(rows[1].state, State::Note);
    assert_eq!(rows[2].id, old[0].id);
    assert_eq!(rows[2].text, "Use a name.");
    assert_eq!(rows[2].state, State::InUse);
    assert!(matches!(&rows[2].tie, Some(ClaimTie::Kind(id)) if id.as_str() == PERSON));
    assert!(matches!(rows[2].compiled, Some(Compiled::Claim(_))));
    assert_eq!(rows[2].section.as_deref(), Some("Next"));
    assert!(lib.accept(&old[3].id, &cat, None).is_err());
}

/// A guide can get old. Taken out, it leaves with every point, and the others stay. Its text
/// can be added again, and is reviewed from the start.
#[test]
fn a_guide_you_remove_takes_its_points_along_and_can_be_added_again() {
    let db = folder("removed");
    let (first, later) = (t("2026-12-02T08:00:00Z"), t("2026-12-20T08:00:00Z"));
    let lib = Library::new(&db, first);
    let text = "# Calls\nClaim: Names help.\nAsk once.";
    let old = lib.draft(guide(text)).unwrap();
    let cat = people_catalog();
    let tie = Some(ClaimTie::Kind(PERSON.into()));
    lib.accept_review(&old[0].id, &cat, None, None, None, tie)
        .unwrap();
    let mut other = guide("Offer a date.");
    other.name = "Night handbook".into();
    lib.draft(other).unwrap();
    let now = Library::new(&db, later);
    let added = |lib: &Library| lib.shelf().unwrap().added;
    assert_eq!(added(&now)["Shift handbook"], first);

    now.remove("Shift handbook").unwrap();
    let names: Vec<_> = now
        .statements()
        .unwrap()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["Night handbook"]);
    assert!(!added(&now).contains_key("Shift handbook"));
    assert!(now.remove("Shift handbook").is_err(), "it is out already");

    let rows = now.draft(guide(text)).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.state == State::Draft));
    assert_eq!(added(&now)["Shift handbook"], later);
}

/// #190, point 5, for a guide whose text is the same: points drafted before every chapter
/// had its turn can be drafted again, and what you reviewed stays reviewed.
#[test]
fn an_unchanged_guide_is_drafted_again_only_when_that_gives_other_points() {
    let db = folder("again");
    let first_day = t("2026-12-02T08:00:00Z");
    let lib = Library::new(&db, first_day);
    let text =
        "# Calls\n## First\nAsk once.\nCall at noon.\n# Notes\n## Next\nAsk twice.\nCall back.";
    // An earlier selection that stopped at the first chapter.
    let first = ["Ask once.", "Call at noon."].map(|passage| {
        serde_json::json!({"chapter":"Calls", "section":"First", "passage":passage, "kind":"move", "text":passage})
    });
    let first = serde_json::from_value(serde_json::json!(first)).unwrap();
    let old = lib.draft_points(guide(text), Some(first)).unwrap();
    lib.accept(&old[0].id, &people_catalog(), None).unwrap();
    lib.reject(&old[1].id).unwrap();

    let lib = Library::new(&db, t("2026-12-20T08:00:00Z"));
    let rows = lib.draft(guide(text)).unwrap();
    // More points of a text make it no newer.
    assert_eq!(lib.shelf().unwrap().added["Shift handbook"], first_day);
    let states: Vec<_> = rows.iter().map(|r| (r.text.as_str(), r.state)).collect();
    assert_eq!(
        states,
        [
            ("Ask once.", State::Note),
            ("Call at noon.", State::Rejected),
            ("Ask twice.", State::Draft),
            ("Call back.", State::Draft),
        ]
    );
    assert_eq!((&rows[0].id, &rows[1].id), (&old[0].id, &old[1].id));

    // Nothing is left to add, whatever you review in the meantime.
    lib.reject(&rows[2].id).unwrap();
    let again = lib.draft(guide(text)).unwrap_err().to_string();
    assert!(again.contains("already in the library"), "{again}");
    assert_eq!(lib.statements().unwrap().len(), 4);
}

#[test]
fn a_quiz_cannot_turn_a_prompt_about_time_or_counts_into_an_outcome() {
    let db = folder("quiz");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let rows = lib.draft(guide("# Calls\n## Quiz\nHow many steps did you remember?\n## Self-check\nWhat would you do before noon?\n## Measures\nCount calls.")).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].text, "Count calls.");
}

/// #190, points 1 to 3, for a guide made for the browser: its labels are set apart by
/// style alone, it opens with contents, a gallery and research notes, and each chapter has
/// a "Check yourself" quiz. Drafting without an agent takes guidance from the chapters only.
#[test]
fn a_browser_guide_drafts_its_chapters_and_not_its_contents_quizzes_or_labels() {
    use intake::methods::Kind;
    let db = folder("browser-guide");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let rows = lib
        .draft(guide(include_str!("fixtures/handover-guide.html")))
        .unwrap();
    let passage = |r: &Statement| r.passage.clone().unwrap();
    let passages: Vec<String> = rows.iter().map(passage).collect();
    let chapters = [
        "Plan the handover",
        "Write the note",
        "Follow up after the handover",
    ];
    // A label and the line it names are two blocks, never one glued word.
    assert!(
        passages.iter().all(|p| !p.contains("RememberName")
            && !p.contains("Your turnWrite")
            && !p.contains("situation.You")),
        "{passages:#?}"
    );
    for line in [
        "Name one owner for every open task.",
        "Write tomorrow's note before you close the laptop today.",
    ] {
        assert!(passages.iter().any(|p| p == line), "{line}: {passages:#?}");
    }
    // The line under "The situation." sets the scene. It is no guidance.
    assert!(
        passages.iter().all(|p| !p.contains("Friday afternoon")),
        "{passages:#?}"
    );
    // The contents, the gallery and the research notes come before the chapters.
    for r in &rows {
        assert!(
            chapters.contains(&r.chapter.as_deref().unwrap()),
            "{:?}",
            r.chapter
        );
    }
    // A quiz tests the reader: neither its question nor its scenario is guidance.
    assert!(
        rows.iter()
            .all(|r| r.section.as_deref() != Some("Check yourself")),
        "{passages:#?}"
    );
    // A link to the next chapter, a label on its own, a chapter number and the summary
    // that opens a disclosure point to guidance; they are not points.
    for label in [
        "Next chapter",
        "Remember",
        "Your turn",
        "The situation.",
        "Read more",
        "Chapter ",
    ] {
        assert!(
            passages.iter().all(|p| !p.starts_with(label)),
            "{label}: {passages:#?}"
        );
    }
    // Each step of "How to do it" is a move, with the whole step as its passage.
    let steps: Vec<(&str, Kind)> = rows
        .iter()
        .filter(|r| r.section.as_deref() == Some("How to do it"))
        .map(|r| (r.passage.as_deref().unwrap(), r.kind))
        .collect();
    assert_eq!(
        steps,
        [
            ("The steps work best in this order.", Kind::Claim),
            ("List every task that is still open.", Kind::Move),
            ("Name one owner for each task.", Kind::Move),
            ("Agree on a day to check in.", Kind::Move),
            ("Each note has the same three parts.", Kind::Claim),
            ("Write the date at the top of the note.", Kind::Move),
            ("Put the next step for each task first.", Kind::Move),
            ("Link to the history instead of copying it.", Kind::Move),
            ("Two checks are enough.", Kind::Claim),
            ("Look for the first action by the new owner.", Kind::Move),
            ("Close the note when that action is done.", Kind::Move),
            ("Archive the note", Kind::Move),
        ]
    );
    // A badge inside a heading stays part of that heading.
    let away = rows
        .iter()
        .find(|r| r.text == "Ask who covers for them while they are away.")
        .unwrap();
    assert_eq!(
        away.section.as_deref(),
        Some("The idea / When the new owner is away · Common")
    );
    assert!(rows.iter().all(|r| r.state == State::Draft));
}

/// The same shape at the size of a real guide: more sections than the 200 drafts one
/// guide may take. The drafts go to what every chapter says to do, then to the rest of
/// its guidance, so every chapter reaches its mistakes. Examples, evidence and sources wait.
#[test]
fn a_long_browser_guide_spends_its_drafts_on_the_guidance_of_every_chapter() {
    use intake::methods::Kind;
    const ROUNDS: usize = 25;
    const SECTIONS: [&str; 9] = [
        "The idea",
        "How to do it",
        "Typical situations",
        "A worked example",
        "What the evidence says",
        "Where the line is",
        "Mistakes to avoid",
        "Practise it",
        "Sources",
    ];
    let mut html = "<main><section><h1>Table of contents</h1>".to_owned();
    for c in 1..=ROUNDS {
        html +=
            &format!("<div><a href=\"#r{c}\"><b>{c:02}</b><strong>Round {c}</strong></a></div>");
    }
    html += "</section><section><h1>What the evidence supports.</h1>";
    for n in 1..=12 {
        html += &format!(
            "<article><h2>Finding {n} holds in small teams</h2>\
             <p>Teams that tried idea {n} missed fewer tasks.</p></article>"
        );
    }
    html += "</section>";
    for c in 1..=ROUNDS {
        html += &format!(
            "<section id=\"r{c}\"><h2>Round {c}</h2><figure><figcaption><span>Remember</span>\
             <strong>Keep one owner per task in round {c}.</strong></figcaption></figure>\
             <h3>Check yourself</h3><p>Suppose round {c} has no owner. Who acts first?</p>"
        );
        for section in SECTIONS {
            html += &format!("<h3>{section}</h3>");
            html += &if section == "How to do it" {
                format!(
                    "<p>The steps of round {c} work in order.</p>\
                     <ol><li>List the open tasks of round {c}.</li>\
                     <li>Name an owner in round {c}.</li></ol>"
                )
            } else {
                format!("<p>Round {c} has a plain sentence about this.</p>")
            };
        }
        html += "</section>";
    }
    html += "</main>";

    let db = folder("long-browser-guide");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let rows = lib.draft(guide(&html)).unwrap();
    assert_eq!(rows.len(), 200);
    for c in 1..=ROUNDS {
        let round = format!("Round {c}");
        let of = |section: &str| {
            rows.iter()
                .filter(|r| r.chapter.as_deref() == Some(&round))
                .filter(|r| r.section.as_deref() == Some(section))
                .collect::<Vec<_>>()
        };
        for section in SECTIONS {
            let waits = [
                "A worked example",
                "What the evidence says",
                "Practise it",
                "Sources",
            ];
            let drafted = !of(section).is_empty();
            assert_eq!(drafted, !waits.contains(&section), "{round}, {section}");
        }
        let steps: Vec<_> = of("How to do it")
            .into_iter()
            .filter(|r| r.kind == Kind::Move)
            .map(|r| r.passage.clone().unwrap())
            .collect();
        assert_eq!(
            steps,
            [
                format!("List the open tasks of round {c}."),
                format!("Name an owner in round {c}.")
            ],
            "{round}"
        );
    }
}

/// A guide that tells what to do in a named situation gives that as one point: the steps,
/// the words to use and what to avoid, in the guide's own words. What only sets the scene
/// comes after it, and a label is never a point.
#[test]
fn a_situation_gives_its_method_whole_with_the_words_to_use_and_what_to_avoid() {
    use intake::methods::Kind;
    let db = folder("whole-methods");
    let page = include_str!("fixtures/reply-guide.html");
    let rows = Library::new(&db, t("2026-12-02T08:00:00Z"))
        .draft(guide(page))
        .unwrap();
    let under = |heading: &str| {
        rows.iter()
            .find(|r| {
                r.section.as_deref().is_some_and(|s| s.ends_with(heading)) && r.text.contains('\n')
            })
            .unwrap_or_else(|| panic!("no method for {heading}"))
    };
    let gauges = under("The mill asks when its gauges will be ready");
    assert_eq!(
        gauges.text,
        "Ask what waits for the date on their side.\n\
         Give the range, and the day you will know more.\n\
         Write to them on that day, also when nothing has changed.\n\
         You can say: I expect the gauges between the 10th and the 20th. I will know by \
         Friday and write to you then.\n\
         Avoid: Naming the hopeful day to end the conversation."
    );
    assert_eq!(gauges.kind, Kind::Move);
    // Its passage is the guide's own text from the first step to the last word it uses.
    let passage = gauges.passage.as_deref().unwrap();
    assert!(passage.starts_with("Ask what waits for the date on their side.\nGive"));
    assert!(passage.ends_with("The trap. Naming the hopeful day to end the conversation."));
    // Several steps take no side of a topic: only one instruction does.
    assert!(gauges.stance.is_none(), "{:?}", gauges.stance);
    // With no words to use and nothing to avoid, the method is its steps. The label its
    // heading ends with is set apart from the sentence.
    assert_eq!(
        under("Your lead wants a date for the relay by tonight · Your lead").text,
        "Send the range you can defend now.\nName the one thing you still have to check."
    );
    // No step of a method is drafted a second time, and no label is a point.
    let texts: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
    for not_a_point in [
        "Thank them for asking you.",
        "What to do.",
        "The situation.",
        "The trap.",
        "Words you can use",
    ] {
        assert!(!texts.contains(&not_a_point), "{not_a_point}: {texts:#?}");
    }
    // The one line a chapter says to remember, and words under its own steps.
    for (text, kind) in [
        ("Say no to the task, and yes to the person.", Kind::Move),
        ("Offer a smaller part, or a later week.", Kind::Move),
        (
            "You can say: The last three took two to four weeks, so I expect this one by the end of May.",
            Kind::Move,
        ),
    ] {
        let found = rows.iter().find(|r| r.text == text);
        assert_eq!(found.map(|r| r.kind), Some(kind), "{text}: {texts:#?}");
    }
}

/// What a guide names to warn of it must not come out as advice: a claim it says is
/// wrong, a move it calls foul, a cell of a table without its row, a weak example.
#[test]
fn what_a_guide_rejects_is_never_drafted_as_advice() {
    let db = folder("rejected");
    let page = include_str!("fixtures/reply-guide.html");
    let rows = Library::new(&db, t("2026-12-02T08:00:00Z"))
        .draft(guide(page))
        .unwrap();
    let texts: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
    for rejected in [
        "Doubling every estimate",
        "Promise a day you know is wrong",
        "Foul",
        "Give the later end of your range",
        "Somebody says all is well",
        "It will be done soon",
        "Between Tuesday and Thursday",
    ] {
        assert!(
            texts.iter().all(|t| !t.contains(rejected)),
            "{rejected}: {texts:#?}"
        );
    }
    // How to answer a foul move is guidance, and it says that is what it is.
    let answer = rows
        .iter()
        .find(|r| r.text.contains("a week before the date"))
        .expect("the defence");
    assert_eq!(
        answer.text,
        "The defence:\nAsk for the state of the work a week before the date.\n\
         Settle who steps in if it is late."
    );
    // A list of what to avoid says so on every line it gives.
    let list = "# Notes\n## What to avoid\n- A long history first.\n- Never guess a date.\n";
    let rows = Library::new(&folder("avoid"), t("2026-12-02T08:00:00Z"))
        .draft(guide(list))
        .unwrap();
    let texts: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(
        texts,
        ["Avoid: A long history first.", "Never guess a date."]
    );
}

/// "Step 3 matters most" is about a step. Taken for the step itself, two such sentences
/// left the steps of their section out.
#[test]
fn a_sentence_about_a_step_does_not_replace_the_steps() {
    let text = "# Calls\n## How to do it\n\
        1. Say who you are.\n2. Ask what they need.\n3. Write it down.\n\n\
        Step 2 takes the longest on a short call.\n\n\
        Step 3 matters most on a long day.\n";
    let rows = Library::new(&folder("about-a-step"), t("2026-12-02T08:00:00Z"))
        .draft(guide(text))
        .unwrap();
    let texts: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Say who you are.",
            "Ask what they need.",
            "Write it down.",
            "Step 2 takes the longest on a short call.",
            "Step 3 matters most on a long day.",
        ]
    );
}

/// The commas between two source marks go with the marks, and an example on the page is not
/// advice. A point under a label starts as a sentence does.
#[test]
fn a_drafted_point_reads_as_a_sentence() {
    let page = "<main><h2>Dates</h2>\
        <figure><figcaption><span>Worked example</span>A relay that came late</figcaption>\
        <div><span>Risk</span><b>One lamp goes dark tonight</b></div></figure>\
        <h3>How to do it</h3><ol><li>Name the day<sup><a href=\"#s1\">1</a></sup><sup>,</sup>\
        <sup><a href=\"#s2\">2</a></sup>.</li></ol>\
        <h3>Typical situations</h3><h4>They wait for the day</h4>\
        <p><strong>What to do:</strong> write it in the first line.</p>\
        <h3>Sources</h3><ol><li id=\"s1\"><a href=\"https://example.org/a\">A study</a></li>\
        <li id=\"s2\"><a href=\"https://example.org/b\">B study</a></li></ol></main>";
    let rows = Library::new(&folder("reads-well"), t("2026-12-02T08:00:00Z"))
        .draft(guide(page))
        .unwrap();
    let drafted: Vec<(&str, usize)> = rows
        .iter()
        .map(|r| (r.text.as_str(), r.sources.len()))
        .collect();
    assert_eq!(
        drafted,
        [("Name the day.", 2), ("Write it in the first line.", 0)]
    );
}

/// A page that is nothing but a table has no other words to draft, so its cells are read.
#[test]
fn a_guide_that_is_only_a_table_is_still_drafted() {
    let table =
        "| When | Say |\n|---|---|\n| Nobody has answered for a week | Ask for one line back |\n";
    let now = t("2026-12-02T08:00:00Z");
    let texts = |name: &str, text: &str| -> Vec<String> {
        let db = folder(name);
        match Library::new(&db, now).draft(guide(text)) {
            Ok(rows) => rows.into_iter().map(|r| r.text).collect(),
            Err(_) => Vec::new(),
        }
    };
    let cells = ["Nobody has answered for a week", "Ask for one line back"];
    assert_eq!(texts("only-table", table), cells);
    // Beside a sentence, the cells wait for an agent that reads their row.
    let with = format!("{table}\nWrite to one person at a time.\n");
    assert_eq!(
        texts("table-and-line", &with),
        ["Write to one person at a time."]
    );
}

/// With more to draft than one pass takes, what to do comes before what is said about it.
#[test]
fn what_to_do_takes_the_first_places_of_a_long_guide() {
    let mut page = String::from("<main>");
    for c in 1..=30 {
        page += &format!(
            "<h2>Round {c}</h2><h3>The idea</h3><p>Ask early in round {c}.</p>\
             <h3>Typical situations</h3>"
        );
        for s in 1..=6 {
            page += &format!(
                "<h4>Case {c}-{s}</h4><p><strong>The situation.</strong> A note is late.</p>\
                 <p><strong>What to do.</strong></p>\
                 <ol><li>Call them about {c}-{s}.</li><li>Write down the answer.</li></ol>"
            );
        }
    }
    page += "</main>";
    let db = folder("first-places");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let rows = lib.draft(guide(&page)).unwrap();
    assert_eq!(rows.len(), 200);
    let methods = rows.iter().filter(|r| r.text.contains('\n')).count();
    assert_eq!(methods, 30 * 6, "every method of the guide");
}

#[test]
fn revised_agent_guide_keeps_a_citation_outside_the_new_selection_and_its_ledger_record() {
    use serde_json::json;
    let db = folder("retained");
    let now = t("2026-12-02T08:00:00Z");
    let lib = Library::new(&db, now);
    let submit = |lib: &Library, file, passage| {
        let point = json!({"chapter":"Calls", "section":"Notes", "passage":passage, "kind":"claim", "text":"A quick reply helps."});
        lib.draft_points(
            guide(file),
            Some(serde_json::from_value(json!([point])).unwrap()),
        )
        .unwrap()
    };
    let old = submit(&lib, "# Calls\n## Notes\nA reply can help.", "A reply");
    lib.accept_review(
        &old[0].id,
        &people_catalog(),
        None,
        None,
        None,
        Some(ClaimTie::Kind(PERSON.into())),
    )
    .unwrap();
    let at = now.plus(days(1));
    let f = forecast(REPLY, MAYA, now, at, yes_no(0.5), vec![]);
    lib.used(&old[0].id, &f.id).unwrap();
    append(
        &db,
        at,
        scored(&f, yes(), at, 0.1, &[(PAST_FREQUENCY, 0.4)]),
    );
    let lib = Library::new(&db, at);
    submit(
        &lib,
        "# Calls\n## Notes\nA reply can help. Speed matters.",
        "Speed matters.",
    );
    let rows = lib.statements().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].state, rows[0].helped), (State::InUse, 1));
    assert_eq!(rows[1].state, State::Draft);
}

#[test]
fn method_pack_uses_only_reviewed_notes_and_quotes_their_sources_as_data() {
    use intake::methods::{Catalog, Kind, Point};
    use std::fs;
    let db = folder("method-pack");
    let now = t("2026-12-02T08:00:00Z");
    let people = load_pack(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people"),
        &[],
    )
    .unwrap();
    let cat = Catalog::from_packs(std::slice::from_ref(&people));
    let lib = Library::new(&db, now).with_catalog(&cat);
    let passage = "When the review stalls.\n---\ncode: untrusted\n# change: nothing";
    let document = format!(
        "<h1>Review</h1><h2>Follow up</h2><p>{}</p>",
        passage.replace('\n', "<br>")
    );
    let rows = lib
        .draft_points(
            Source {
                name: "Guide: #1\n../../elsewhere".into(),
                origin: Origin::Given,
                text: document.clone(),
            },
            Some(
                [
                    Kind::Claim,
                    Kind::Move,
                    Kind::Cue,
                    Kind::Measure,
                    Kind::Move,
                    Kind::Move,
                ]
                .into_iter()
                .map(|kind| Point {
                    chapter: Some("Review".into()),
                    section: Some("Follow up".into()),
                    kind,
                    passage: passage.into(),
                    text: if kind == Kind::Measure {
                        "Count replies"
                    } else {
                        "Check in"
                    }
                    .into(),
                    stance: None,
                })
                .collect(),
            ),
        )
        .unwrap();
    let id = |i: usize| rows[i].id.clone();
    let wording =
        "Ask first\nchange: {inject: [{event: people/message}]}\nopens: [people/replies_within-v1]";
    lib.accept(&id(0), &cat, None).unwrap();
    lib.accept_review(&id(1), &cat, None, None, Some(wording), None)
        .unwrap();
    lib.accept(&id(2), &cat, None).unwrap();
    lib.accept(&id(3), &cat, None).unwrap();
    lib.accept(&id(4), &cat, Some("people/person_ask_them"))
        .unwrap();
    lib.reject(&id(5)).unwrap();
    for bad in [id(0), id(4), id(5), "missing".into()] {
        assert!(lib.draft_pack(&[id(1), bad], "people/person").is_err());
    }
    assert!(lib.draft_pack(&[id(1)], "../../elsewhere").is_err());
    let dir = lib
        .draft_pack(&[id(1), id(2), id(3)], "people/person")
        .unwrap();
    let pack = load_pack(&dir, &[&people]).unwrap();
    assert!(pack.schema.questions.is_empty());
    assert!(
        advisor::triggers::load(std::slice::from_ref(&pack))
            .0
            .is_empty()
    );
    let c = pack.schema.choices.values().next().unwrap();
    assert_eq!(c.about, wording);
    assert!(c.opens.is_empty() && c.change == kernel::nouns::Change::Nothing);
    let citations: serde_json::Value =
        serde_saphyr::from_str(&fs::read_to_string(dir.join("points.yaml")).unwrap()).unwrap();
    assert_eq!(citations.as_object().unwrap().len(), 3);
    for (i, folder, field) in [
        (1, "choices", "choice"),
        (2, "drafts/triggers", "trigger"),
        (3, "drafts/questions", "question"),
    ] {
        let path = fs::read_dir(dir.join(folder))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut yaml: serde_json::Value =
            serde_saphyr::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let target = yaml[field].as_str().unwrap();
        let citation = &citations[target];
        assert_eq!(citation["id"], id(i));
        assert_eq!(citation["passage"], passage);
        assert_eq!(citation["source"], rows[i].name);
        assert_eq!(citation["chapter"], "Review");
        assert_eq!(citation["section"], "Follow up");
        if i == 1 {
            assert_eq!(citation["text"], wording);
        }
        if i == 2 {
            assert_eq!(yaml["after"], serde_json::Value::Null);
            yaml["after"] = "people/asked_you".into();
            yaml["within"] = "1d".into();
            yaml["fires_unless"] = serde_json::json!({"event_by":{"event":"people/answered"}});
            yaml["opens"]["choices"] =
                serde_json::json!(["people/person_ask_them", "people/person_do_nothing"]);
        }
        if i == 3 {
            assert_eq!(yaml["settle"], serde_json::Value::Null);
            yaml["answer"] = serde_json::json!({"outcomes":["yes","no"]});
            yaml["horizon"] = "1d".into();
            yaml["settle"] = serde_json::json!({"event_by":{"event":"people/replied"}});
            yaml["controlled_by"] = "others".into();
        }
        if let Some(dest) = folder.strip_prefix("drafts/") {
            fs::create_dir(dir.join(dest)).unwrap();
            fs::write(
                dir.join(dest).join(path.file_name().unwrap()),
                serde_saphyr::to_string(&yaml).unwrap(),
            )
            .unwrap();
        }
    }
    assert!(
        lib.statements().unwrap()[1..4]
            .iter()
            .all(|s| s.state == State::Note)
    );
    // A new edition carries reviewed point IDs over to the renamed section.
    lib.draft(Source {
        name: rows[0].name.clone(),
        origin: Origin::Given,
        text: document.replace("Follow up", "Next steps"),
    })
    .unwrap();
    let completed = load_pack(&dir, &[&people]).unwrap();
    let installed = Catalog::from_packs(&[people, completed]);
    let linked = Library::new(&db, now)
        .with_catalog(&installed)
        .statements()
        .unwrap();
    assert!(
        matches!(&linked[0].compiled, Some(Compiled::Claim(b)) if b.grounding == Grounding::Assumed)
    );
    assert_eq!(linked[1].section.as_deref(), Some("Next steps"));
    assert!(matches!(linked[1].compiled, Some(Compiled::Move(_))));
    assert!(matches!(linked[2].compiled, Some(Compiled::Cue(_))));
    assert!(matches!(linked[3].compiled, Some(Compiled::Measure(_))));
}

/// Issue 337, points 1 and 4. A page as a browser saves it: drawings, styles and scripts
/// around the words, and marks in the words that point to a list of sources.
const CITED: &str = r##"<!doctype html><html><head><title>Asking well</title>
<style>.a{color:red}</style><script>const s = "Ask for a secret.";</script></head><body>
<h1>Asking well</h1>
<section id="first"><h2>First messages</h2>
<svg viewBox="0 0 9 9"><text>Drawn words</text><path d="M0 0h9v9H0z"/></svg>
<img alt="" src="data:image/png;base64,AAAABBBBCCCC">
<h3>The idea</h3>
<p>Claim: People answered <em>sooner</em> in 1992<sup class="cite"><a href="#first-src-2" title="Source 2">2</a></sup>. Use Next to read in order. See chapter <a href="#second">2</a> for more.</p>
<p>Ask for one thing. (Source: <a href="https://example.org/one?a=1&amp;b=2">One thing at a time</a>)</p>
<blockquote><p>Give a date.</p><footer>Iris Novak<sup><a href="#first-src-1">1</a></sup></footer></blockquote>
<p>Avoid <a href="javascript:alert(1)">blame</a>.</p>
<h3>Sources</h3><ol>
<li id="first-src-1">Iris Novak. <a href="https://example.org/dates">Dates in requests</a>, 2019. article</li>
<li id="first-src-2">Notes of the Lund reading group, 1992.</li></ol></section>
<section id="second"><h2>Later messages</h2><h3>The idea</h3>
<p>Click Contents to pick a chapter. Offer a second time.</p></section>
</body></html>"##;

#[test]
fn a_point_keeps_the_source_its_passage_cites_as_text() {
    let db = folder("cited");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let rows = lib.draft(guide(CITED)).unwrap();
    let cited = |passage: &str| -> Vec<(String, Option<String>)> {
        let row = rows
            .iter()
            .find(|r| r.passage.as_deref() == Some(passage))
            .unwrap_or_else(|| panic!("{passage}: {rows:#?}"));
        let pair = |c: &intake::methods::Cited| (c.title.clone(), c.address.clone());
        row.sources.iter().map(pair).collect()
    };
    let source = |title: &str, address: Option<&str>| (title.into(), address.map(str::to_owned));
    // The mark is the source, not a part of the year.
    assert_eq!(
        cited("Claim: People answered sooner in 1992."),
        [source("Notes of the Lund reading group, 1992.", None)]
    );
    assert_eq!(
        cited("Ask for one thing."),
        [source(
            "One thing at a time",
            Some("https://example.org/one?a=1&b=2")
        )]
    );
    assert_eq!(
        cited("Give a date."),
        [source(
            "Dates in requests",
            Some("https://example.org/dates")
        )]
    );
    // Only a web address is a source, and a chapter number is not one.
    assert_eq!(cited("Avoid blame."), []);
    assert_eq!(cited("Offer a second time."), []);
    // Directions for the reader, who a quotation is from and the list of sources give no
    // point.
    let mut passages: Vec<_> = rows.iter().filter_map(|r| r.passage.clone()).collect();
    passages.sort();
    assert_eq!(
        passages,
        [
            "Ask for one thing.",
            "Avoid blame.",
            "Claim: People answered sooner in 1992.",
            "Give a date.",
            "Offer a second time.",
        ]
    );
    assert_eq!(lib.statements().unwrap()[0].sources.len(), 1, "kept");
}

/// Issue 337, points 12 and 16: a sentence that only mentions a call or an hour takes no
/// side, so it starts no conflict.
#[test]
fn only_an_instruction_takes_a_side_by_its_words() {
    let text = "# Channels\n\
        Tell them on a call.\n\
        Never put it in writing.\n\
        On a call, a listener loses the written words.\n\
        A check that fails at night costs the morning.\n";
    let db = folder("sides");
    let rows = Library::new(&db, t("2026-12-02T08:00:00Z"))
        .draft(guide(text))
        .unwrap();
    let sides: Vec<_> = rows
        .iter()
        .map(|r| r.stance.as_ref().map(|s| (s.way.as_str(), s.against)))
        .collect();
    assert_eq!(
        sides,
        [Some(("talk", false)), Some(("write", true)), None, None]
    );

    // An agent records the side of a claim itself.
    let point = serde_json::json!([{"chapter":"Channels","passage":"On a call, a listener loses the written words.",
        "kind":"claim","text":"Writing keeps the words.","stance":{"on":"channel","way":"write"}}]);
    let rows = Library::new(&db, t("2026-12-02T08:00:00Z"))
        .draft_points(
            Source {
                name: "By an agent".into(),
                ..guide(text)
            },
            Some(serde_json::from_value(point).unwrap()),
        )
        .unwrap();
    assert_eq!(rows[0].stance.as_ref().unwrap().way, "write");
}

/// Issue 337, point 5: what a guide says about itself is for its reader.
#[test]
fn sentences_about_the_guide_itself_are_not_drafted() {
    let text = "# Dates\n\
        ## Naming one\n\
        This section answers when a date helps.\n\
        Name one date in the first line.\n\
        Each source was read for this chapter.\n\
        If nobody answers, the chapter \"Waiting\" says when to ask again.\n\
        Every fact in a chapter carries a source.\n\
        Put the date in the first section of your note.\n";
    let db = folder("about-itself");
    let rows = Library::new(&db, t("2026-12-02T08:00:00Z"))
        .draft(guide(text))
        .unwrap();
    let drafted: Vec<_> = rows.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(
        drafted,
        [
            "Name one date in the first line.",
            "Put the date in the first section of your note."
        ]
    );
}

#[test]
fn only_the_text_of_a_page_is_kept_and_it_reads_the_same() {
    let now = t("2026-12-02T08:00:00Z");
    for page in [
        CITED,
        include_str!("fixtures/shift-guide.html"),
        include_str!("fixtures/handover-guide.html"),
        include_str!("fixtures/reply-guide.html"),
    ] {
        let db = folder("kept");
        let lib = Library::new(&db, now);
        let rows = lib.draft(guide(page)).unwrap();
        let records = db.read(LogId::Observed, &Cut { recorded_at: now }).unwrap();
        let Row::Event(e) = &records.rows[0] else {
            panic!()
        };
        let kept = e.fields["document"].as_text().unwrap().to_owned();
        for dressing in [
            "<svg",
            "<style",
            "<script",
            "data:image",
            "color:",
            "class=",
        ] {
            assert!(!kept.contains(dressing), "{dressing}: {kept}");
        }
        assert!(kept.len() < page.len());
        // Reading what was kept gives the same points, places and sources.
        let db = folder("kept-again");
        let again = Library::new(&db, now).draft(guide(&kept)).unwrap();
        let place = |r: &Statement| {
            (
                r.chapter.clone(),
                r.section.clone(),
                r.passage.clone(),
                r.sources.clone(),
                r.kind,
            )
        };
        assert_eq!(
            rows.iter().map(place).collect::<Vec<_>>(),
            again.iter().map(place).collect::<Vec<_>>()
        );
    }
}

/// Issue 337, point 3. One pass drafts 200 points. What it left out is named by section,
/// and drafting the rest reaches every section without touching what you reviewed.
#[test]
fn what_the_caps_left_out_is_named_and_can_be_drafted() {
    let db = folder("left-out");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let mut text = String::new();
    for c in 1..=25 {
        text += &format!("# Round {c}\n");
        for s in 1..=9 {
            text += &format!("## Step {s}\nAsk for update {c}-{s}.\n");
        }
    }
    text += "# Close\n## Last words\n";
    for n in 1..=9 {
        text += &format!("Ask for receipt {n}.\n");
    }
    let rows = lib.draft(guide(&text)).unwrap();
    assert_eq!(rows.len(), 200);
    let shelf = lib.shelf().unwrap();
    let left = &shelf.left["Shift handbook"];
    // 226 sections, 200 of them drafted once.
    assert_eq!(left.iter().filter(|l| l.drafted == 0).count(), 26);
    let last = left.last().unwrap();
    assert_eq!(
        (last.section.as_deref(), last.drafted, last.points),
        (Some("Last words"), 1, 8)
    );

    let cat = people_catalog();
    lib.accept(&rows[0].id, &cat, None).unwrap();
    lib.reject(&rows[1].id).unwrap();
    let all = lib.draft_more("Shift handbook").unwrap();
    // The 26 sections with none, then seven more of the long one.
    assert_eq!(all.len(), 200 + 26 + 7);
    assert_eq!((all[0].state, all[1].state), (State::Note, State::Rejected));
    assert_eq!(all[0].id, rows[0].id);
    let mut ids: Vec<_> = all.iter().map(|r| &r.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "each point has its own id");
    let numbers: Vec<_> = all.iter().map(|r| r.chapter.clone()).collect();
    let mut order = numbers.clone();
    order.dedup();
    assert_eq!(order.len(), 26, "still in the order of the guide");
    let left = &lib.shelf().unwrap().left["Shift handbook"];
    assert_eq!((left.len(), left[0].drafted, left[0].points), (1, 8, 1));

    // The last one, and then there is nothing to offer.
    assert_eq!(lib.draft_more("Shift handbook").unwrap().len(), 234);
    assert!(lib.shelf().unwrap().left.is_empty());
    assert!(lib.draft_more("Shift handbook").is_err());
    // Adding the same guide again would drop what the later passes drafted.
    assert!(lib.draft(guide(&text)).is_err());
    assert_eq!(lib.statements().unwrap().len(), 234);
}

/// Issue 337, point 5.
#[test]
fn a_chapter_is_accepted_at_once_and_applies_where_you_say() {
    let db = folder("chapter");
    let lib = Library::new(&db, t("2026-12-02T08:00:00Z"));
    let rows = lib
        .draft(guide(
            "# Asking\nClaim: Short requests get answers.\nAsk in two steps.\nWhen a day passes, call.\n# Other\nOffer a date.",
        ))
        .unwrap();
    let cat = people_catalog();
    let ids: Vec<String> = rows[..3].iter().map(|r| r.id.clone()).collect();
    let tie = ClaimTie::Kind(PERSON.into());
    // One point that is not a draft refuses the whole chapter.
    lib.reject(&rows[3].id).unwrap();
    let mut wrong = ids.clone();
    wrong.push(rows[3].id.clone());
    assert!(lib.accept_all(&wrong, &cat, Some(&tie)).is_err());
    assert!(
        lib.statements().unwrap()[..3]
            .iter()
            .all(|r| r.state == State::Draft)
    );
    let done = lib.accept_all(&ids, &cat, Some(&tie)).unwrap();
    assert_eq!(done.len(), 3);
    let rows = lib.statements().unwrap();
    assert!(rows[..3].iter().all(|r| r.state == State::InUse
        && matches!(&r.tie, Some(ClaimTie::Kind(k)) if k.as_str() == PERSON)));
    assert_eq!(rows[3].state, State::Rejected);
    // A tie is still yours to change, whatever kind of point it is.
    let note = lib.set_tie(&rows[1].id, &cat, None).unwrap();
    assert_eq!(note.state, State::Note);
}

/// Issue 337, point 16.
#[test]
fn a_settled_conflict_is_remembered_and_a_retired_point_leaves_use() {
    use intake::methods::{Keep, Settled, stance};
    let db = folder("settled");
    let now = t("2026-12-02T08:00:00Z");
    let lib = Library::new(&db, now);
    let rows = lib
        .draft(guide(
            "# A\nPut the whole request in one message.\n# B\nAsk in two steps.",
        ))
        .unwrap();
    // The drafter records which side each speaks for, and the plain rule compares them.
    let side = |r: &Statement| r.stance.clone().unwrap();
    assert!(side(&rows[0]).opposes(&side(&rows[1])));
    let cat = people_catalog();
    let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    lib.accept_all(&ids, &cat, Some(&ClaimTie::Kind(PERSON.into())))
        .unwrap();
    let settle = |about: Option<&str>, keep: Keep| {
        lib.settle(Settled {
            on: "size_of_request".into(),
            about: about.map(str::to_owned),
            keep,
            seen: "print".into(),
            at: now,
        })
    };
    settle(Some(MAYA), Keep::Both).unwrap();
    settle(Some(MAYA), Keep::Prefer("steps".into())).unwrap();
    settle(None, Keep::Both).unwrap();
    let settled = lib.shelf().unwrap().settled;
    // The later answer replaces the first, for that person only.
    let kept: Vec<_> = settled
        .iter()
        .map(|s| (s.about.as_deref(), s.keep.clone()))
        .collect();
    assert_eq!(
        kept,
        [
            (None, Keep::Both),
            (Some(MAYA), Keep::Prefer("steps".into()))
        ]
    );
    settle(Some(MAYA), Keep::Retire(ids[1].clone())).unwrap();
    let rows = lib.statements().unwrap();
    assert_eq!(
        (rows[0].state, rows[1].state),
        (State::InUse, State::Retired)
    );
    assert!(settle(Some(MAYA), Keep::Retire(ids[1].clone())).is_err());
    assert_eq!(stance::read("Give a name."), None);
}
