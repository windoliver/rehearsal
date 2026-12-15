//! Issue 186: two names for one thing are shown as a pair, and nothing joins them but
//! your choice. Real store and real intake. All names are invented.
use intake::alike::{Choice, New, alike};
use intake::world_import::WorldImport;
use intake::{Intake, Interview, Profile};
use kernel::nouns::Time;
use kernel::schema::Schema;
use serde_json::{Value, json};
use store::Db;

const LONG: &str = "harbor-billing-migration";
const SHORT: &str = "harbor-billing";

fn open(db: &Db, now: i64) -> Intake<'_> {
    Intake::open(db, Schema::default(), Time(now)).unwrap()
}

fn thing(kind: &str, name: &str) -> Value {
    json!({"mode":"thing","kind":kind,"name":name,"sentence":"Invented work.","event":"It ships",
        "dependencies":"Review","prediction":"Will it ship?","source":"Plan"})
}

fn world(entities: &[Value], duplicates: Value) -> WorldImport {
    serde_json::from_value(json!({"entities":entities,"duplicates":duplicates})).unwrap()
}

/// A folder that has Harbor billing migration.
fn harbor(db: &Db) -> Intake<'_> {
    let mut i = open(db, 100);
    let first = [thing("project", "Harbor billing migration")];
    i.import_world(world(&first, json!([])), true).unwrap();
    i
}

#[test]
fn names_are_alike_past_case_punctuation_and_a_trailing_acronym_or_one_inside_the_other() {
    for (a, b) in [
        ("Harbor billing", "Harbor billing migration"),
        ("Billing migration", "Harbor billing migration"),
        ("HARBOR-billing", "Harbor billing"),
        ("HarborBilling", "Harbor billing"),
        ("Harbor Billing Migration (HBM)", "harbor billing migration"),
        ("Harbor billing migration HBM", "Harbor billing-migration"),
        ("Harbor billing (HB)", "Harbor billing migration"),
        ("Statement of Work (SOW)", "statement of work"),
    ] {
        assert!(alike(a, b).is_some(), "{a} / {b}");
        assert_eq!(alike(a, b), alike(b, a), "{a} / {b}");
    }
    for (a, b) in [
        ("Harbor", "Kestrel"),
        // Part of a word is not a name inside another.
        ("Harbor", "Harborview"),
        ("Harbor billing", "Harbor survey"),
        ("Harbor billing", "Harbor old billing"),
        // A last word in capitals that does not shorten the name is part of it.
        ("Harbor API", "Harbor UI"),
        // Two numbers are not one.
        ("Release 1.2", "Release 12"),
        // A change on a code host is known by its project and number (#233).
        ("cold/web2!1", "cold/web!21"),
        ("cold/atlas!42", "north/cold/atlas!42"),
        ("cold/atlas#42", "north/cold/atlas#42"),
        ("***", "---"),
    ] {
        assert_eq!(alike(a, b), None, "{a} / {b}");
    }
}

#[test]
fn a_preview_shows_both_names_and_nothing_is_applied_without_a_choice() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = harbor(&db);
    let short = [thing("project", "Harbor billing")];
    let plan = i.import_world(world(&short, json!([])), false).unwrap();
    let pairs = plan["duplicates"].as_array().unwrap();
    assert_eq!(pairs.len(), 1, "{plan}");
    assert_eq!(pairs[0]["name"], "Harbor billing");
    assert_eq!(pairs[0]["other_name"], "Harbor billing migration");
    assert_eq!(pairs[0]["choice"], Value::Null);
    assert_eq!(
        pairs[0]["choices"],
        json!({
            "Same thing": {"entity":SHORT,"same_as":LONG},
            // The longer name is the piece of work inside the shorter one.
            "Part of": {"entity":LONG,"part_of":SHORT},
            "Different": {"entity":SHORT,"different_from":LONG}
        })
    );
    let refused = i.import_world(world(&short, json!([])), true).unwrap_err();
    assert!(refused.to_string().contains("Harbor billing migration"));
    assert!(!i.profiles.contains_key(SHORT));
    // Each choice the preview offers is one the file takes back as it is.
    for (label, answer) in pairs[0]["choices"].as_object().unwrap() {
        let again = i.import_world(world(&short, json!([answer])), false);
        assert_eq!(again.unwrap()["duplicates"][0]["choice"], json!(label));
    }

    // Another kind, another name and a person are not asked about.
    let person = |name: &str, handle: &str| {
        json!({"mode":"person","name":name,"sentence":"A colleague.","exchange":"We met.",
            "when":"A plan was late","response":"Sent a new date","handle":handle,"source":"Notes"})
    };
    let rest = [
        thing("team", "Harbor billing"),
        thing("project", "Kestrel"),
        person("Maya", "maya@example.test"),
        person("Maya Chen", "chen@example.test"),
    ];
    let plan = i.import_world(world(&rest, json!([])), true).unwrap();
    assert_eq!(plan["duplicates"], json!([]));
}

#[test]
fn two_new_names_in_one_file_are_compared_with_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = open(&db, 100);
    let both = [
        thing("project", "Harbor billing migration"),
        thing("project", "Harbor billing"),
    ];
    let plan = i.import_world(world(&both, json!([])), false).unwrap();
    assert_eq!(plan["duplicates"].as_array().unwrap().len(), 1);
    assert!(i.import_world(world(&both, json!([])), true).is_err());
    assert!(i.profiles.is_empty());
}

#[test]
fn a_name_that_differs_only_in_case_is_offered_the_same_choices() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = harbor(&db);
    let shouted = [thing("project", "HARBOR billing-migration")];
    let plan = i.import_world(world(&shouted, json!([])), false).unwrap();
    let id = plan["entities"][0]["id"].as_str().unwrap().to_owned();
    assert_ne!(id, LONG);
    assert_eq!(plan["duplicates"][0]["other"], LONG);
    let same = json!([{"entity":id,"same_as":LONG}]);
    i.import_world(world(&shouted, same), true).unwrap();
    assert_eq!(i.profiles[LONG].name, "Harbor billing migration");
    assert_eq!(i.world().entities.len(), 1);
    // The very same name is still the entry you have.
    let repeat = [thing("project", "Harbor billing migration")];
    assert!(i.import_world(world(&repeat, json!([])), false).is_err());
}

#[test]
fn same_thing_keeps_one_entity_with_the_other_name_and_can_be_undone() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    harbor(&db);
    let mut i = open(&db, 200);
    let short = [thing("project", "Harbor billing")];
    let same = json!([{"entity":SHORT,"same_as":LONG}]);
    i.import_world(world(&short, same), true).unwrap();

    let i = open(&db, 300);
    let entities = i.world().entities;
    assert_eq!(entities.len(), 1);
    let kept = &entities[&LONG.into()];
    assert!(kept.keys.values().any(|name| name == "Harbor billing"));
    let alias = i.identifiers_of(LONG);
    assert_eq!(alias.len(), 1);
    assert_eq!(alias[0].key.field, "name");
    assert_eq!(alias[0].key.value, "Harbor billing");
    assert_eq!(alias[0].since, Time(200));
    assert!(i.alike(&[]).unwrap().is_empty());

    // A second name joins the same entity, and undoing one leaves the other.
    let mut i = open(&db, 400);
    let third = [thing("project", "Harbor Billing Migration (HBM)")];
    let id = "harbor-billing-migration-hbm";
    let same = json!([{"entity":id,"same_as":LONG}]);
    i.import_world(world(&third, same), true).unwrap();
    assert_eq!(i.world().entities.len(), 1);
    let merges = i.merges().unwrap();
    let first = merges.iter().find(|m| m.from == SHORT).unwrap();
    assert!(first.active);
    i.undo(&first.id).unwrap();
    let names = |db: &Db| -> String {
        db.read_sql(|c| c.query_row("SELECT keys FROM entities WHERE id=?", [LONG], |r| r.get(0)))
            .unwrap()
    };
    assert!(names(&db).contains("(HBM)"), "{}", names(&db));
    assert!(!names(&db).contains("\"Harbor billing\""));
    let i = open(&db, 500);
    assert_eq!(i.world().entities.len(), 2);
    assert_eq!(i.identifiers_of(SHORT).len(), 0);
    // You have said what this pair is. It is not asked again.
    assert!(i.alike(&[]).unwrap().is_empty());
}

#[test]
fn part_of_adds_one_confirmed_link_and_different_keeps_both() {
    for (answer, links) in [
        (json!({"entity":LONG,"part_of":SHORT}), 1),
        (json!({"entity":SHORT,"different_from":LONG}), 0),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::create(dir.path()).unwrap();
        let mut i = harbor(&db);
        let short = [thing("project", "Harbor billing")];
        i.import_world(world(&short, json!([answer])), true)
            .unwrap();
        let i = open(&db, 200);
        assert_eq!(i.world().entities.len(), 2);
        assert_eq!(i.world().relations.len(), links);
        assert_eq!(i.profiles[LONG].links.len(), links);
        if let Some(link) = i.profiles[LONG].links.first() {
            assert_eq!((link.to.as_str(), link.label.as_str()), (SHORT, "part of"));
        }
        assert!(i.alike(&[]).unwrap().is_empty());
    }
}

#[test]
fn a_choice_names_one_pair_the_preview_showed() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = harbor(&db);
    let short = [thing("project", "Harbor billing")];
    for wrong in [
        json!({"entity":SHORT}),
        json!({"entity":SHORT,"same_as":LONG,"different_from":LONG}),
        json!({"entity":SHORT,"same_as":"kestrel"}),
        json!({"entity":SHORT,"same_as":SHORT}),
    ] {
        let answers = json!([wrong]);
        assert!(
            i.import_world(world(&short, answers), false).is_err(),
            "{wrong}"
        );
    }
    let twice = json!([
        {"entity":SHORT,"same_as":LONG},
        {"entity":LONG,"different_from":SHORT}
    ]);
    assert!(i.import_world(world(&short, twice), false).is_err());
    assert_eq!(i.profiles.len(), 1);
}

#[test]
fn a_draft_waits_for_the_choice_and_each_choice_settles_it() {
    let input = || -> Interview {
        serde_json::from_value(json!({"mode":"thing","name":"Harbor billing","kind":"project",
            "sentence":"A short name in chat.","answers":["It ships","Review","Will it ship?","Plan"]}))
        .unwrap()
    };
    for (choice, entities, pending, links) in [
        (Choice::Same, 1, 0, 0),
        (Choice::PartOf, 2, 0, 1),
        (Choice::Different, 1, 1, 0),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::create(dir.path()).unwrap();
        let mut i = harbor(&db);
        let draft = i.propose(input()).unwrap();
        let pairs = i.alike(&i.waiting().unwrap()).unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].draft.as_ref(), Some(&draft.id));
        assert!(i.confirm(&draft.id).is_err());
        assert!(!i.profiles.contains_key(SHORT));

        i.settle(&pairs[0].id, choice).unwrap();
        assert!(i.settle(&pairs[0].id, choice).is_err());
        assert_eq!(i.world().entities.len(), entities, "{choice:?}");
        assert_eq!(i.drafts().unwrap().len(), pending);
        assert_eq!(i.profiles[LONG].links.len(), links);
        if choice == Choice::Different {
            // Two things, so the draft is an ordinary one now.
            i.confirm(&draft.id).unwrap();
            assert_eq!(i.world().entities.len(), 2);
        }
        assert!(i.alike(&i.waiting().unwrap()).unwrap().is_empty());
    }
}

/// Another package can draft its own way (#184), so the check is not on one kind of draft:
/// what would be added is shown as a pair, and it is not saved before you choose.
#[test]
fn an_entity_from_any_draft_is_shown_and_is_not_saved_past_the_choice() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = harbor(&db);
    let kind = i.profiles[LONG].entity.kind.clone();
    let card = |id: &str, name: &str| -> Profile {
        serde_json::from_value(json!({"name":name,
            "entity":{"id":id,"kind":kind,"keys":{},"stated":{}}}))
        .unwrap()
    };
    let new = |id: &str, name: &str| New {
        draft: format!("draft-{id}"),
        entity: id.into(),
        kind: kind.clone(),
        name: name.into(),
    };
    let drafts = [new(SHORT, "Harbor billing"), new("kestrel", "Kestrel")];
    let pairs = i.alike(&drafts).unwrap();
    assert_eq!(pairs.len(), 1, "{pairs:?}");
    assert_eq!(pairs[0].draft.as_deref(), Some("draft-harbor-billing"));
    assert_eq!(pairs[0].other, LONG);

    let refused = i.save_profile(card(SHORT, "Harbor billing")).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("Choose Same thing, Part of or Different"),
        "{refused}"
    );
    assert!(!i.profiles.contains_key(SHORT));
    i.save_profile(card("kestrel", "Kestrel")).unwrap();

    // A card that is in World already can be changed while its pair waits.
    let file = dir.path().join("kinds/kestrel-dashboard.yaml");
    let by_hand =
        format!("name: Kestrel dashboard\nentity:\n  id: kestrel-dashboard\n  kind: {kind}\n");
    std::fs::write(file, by_hand).unwrap();
    let mut i = open(&db, 200);
    assert_eq!(i.alike(&[]).unwrap().len(), 1);
    let mut changed = i.profiles["kestrel-dashboard"].clone();
    changed.description = "Where the numbers are read.".into();
    i.save_profile(changed).unwrap();
}

/// A draft that may be either of two is added by the first choice, and the other pair is
/// asked about next.
#[test]
fn a_draft_like_two_entities_is_asked_about_one_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = harbor(&db);
    let survey = [thing("project", "Harbor billing survey")];
    i.import_world(world(&survey, json!([])), true).unwrap();
    i.propose(
        serde_json::from_value(json!({"mode":"thing","name":"Harbor billing","kind":"project",
            "sentence":"A short name in chat.","answers":["It ships","Review","Will it ship?","Plan"]}))
        .unwrap(),
    )
    .unwrap();
    let pairs = i.alike(&i.waiting().unwrap()).unwrap();
    assert_eq!(pairs.len(), 2);
    i.settle(&pairs[0].id, Choice::PartOf).unwrap();
    assert!(i.profiles.contains_key(SHORT));
    let left = i.alike(&i.waiting().unwrap()).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!((&left[0].id, &left[0].draft), (&pairs[1].id, &None));
}

/// One answer is enough to apply a file: a name that became another's is not refused for
/// the second entity it is like. World asks about those two next.
#[test]
fn a_file_merges_a_name_that_is_like_two_entities_with_one_choice() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = harbor(&db);
    let survey = [thing("project", "Harbor billing survey")];
    i.import_world(world(&survey, json!([])), true).unwrap();

    let same = json!([{"entity":SHORT,"same_as":LONG}]);
    let short = [thing("project", "Harbor billing")];
    i.import_world(world(&short, same), true).unwrap();
    assert_eq!(i.merged[SHORT], LONG);
    assert_eq!(i.world().entities.len(), 2);
    let left = i.alike(&[]).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        [&left[0].entity, &left[0].other].contains(&&"harbor-billing-survey".to_owned()),
        "{left:?}"
    );
}
