//! #28. Guidance can be scored, but cannot manufacture evidence.
#[path = "../../learn/tests/support/mod.rs"]
mod support;
use intake::methods::{Compiled, Library, Origin, Source, State};
use kernel::api::{Cut, LogId, Row, Store};
use kernel::schema::{Grounding, load_pack};
use scoring::ledger::PAST_FREQUENCY;
use support::*;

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
    let packs = [load_pack(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people"),
        &[],
    )
    .unwrap()];
    let catalog = intake::methods::Catalog::from_packs(&packs);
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
    let catalog = intake::methods::Catalog::from_packs(&[load_pack(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people"),
        &[],
    )
    .unwrap()]);
    lib.accept(&s.id, &catalog, None).unwrap();
    assert!(lib.used(&s.id, &f.id).is_err());
    lib.set_tie(
        &s.id,
        &catalog,
        Some(intake::methods::ClaimTie::Kind(kernel::nouns::KindId::new(
            PERSON,
        ))),
    )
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
