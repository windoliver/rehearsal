//! A row that most people in your data are held to says nothing particular about one of
//! them, so it is not saved. It is refused before anything is written: a card that was
//! half saved kept the whole folder from opening.
use intake::{Intake, Interview, world_import::WorldImport};
use kernel::nouns::Time;
use kernel::schema::Schema;
use memory::Memory;
use serde_json::{Value, json};
use std::fs;
use store::Db;

fn open(db: &Db) -> anyhow::Result<Intake<'_>> {
    Intake::open(db, Schema::default(), Time(100))
}

const WHEN: &str = "When I asked a direct question";
const THEN: &str = "Replied the same day";

fn person(name: &str, when: &str, then: &str) -> Value {
    let email = format!("{}@example.org", name.to_lowercase());
    json!({"mode":"person","name":name,"sentence":format!("{name} works with me"),
        "exchange":"They answered a question of mine.","when":when,"response":then,
        "handle":email,"source":"team mail"})
}

fn interview(name: &str) -> Interview {
    let p = person(name, WHEN, THEN);
    serde_json::from_value(json!({"mode":"person","kind":"person","name":name,
        "sentence":p["sentence"],
        "answers":[p["exchange"],WHEN,THEN,p["handle"],p["source"]]}))
    .unwrap()
}

fn import(people: &[Value]) -> WorldImport {
    serde_json::from_value(json!({"entities":people})).unwrap()
}

/// The rows memory holds about a person.
fn rows(db: &Db, id: &str) -> Vec<String> {
    let memory = Memory::open(db).unwrap();
    let beliefs = memory.beliefs(&id.into(), Time(200)).unwrap();
    beliefs.into_iter().map(|b| b.claim.behaviour).collect()
}

#[test]
fn a_card_refused_for_shared_words_leaves_no_file_and_the_folder_opens() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = open(&db).unwrap();
    let names = ["Maya", "Dan", "Ines", "Ravi"];
    let drafts: Vec<_> = names.map(|n| i.propose(interview(n)).unwrap().id).into();
    for id in &drafts[..3] {
        i.confirm(id).unwrap();
    }
    let refused = i.confirm(&drafts[3]).unwrap_err().to_string();
    // It says who, which words, how many share them and what to write instead.
    assert_eq!(
        refused,
        "“When I asked a direct question → Replied the same day” fits 3 of the 3 other \
         people in your data, so it says nothing particular about Ravi. Write what Ravi \
         does that they do not."
    );
    assert!(!dir.path().join("kinds/entity-ravi.yaml").exists());
    // A new draft with the same words is refused too, while the form is still open.
    assert!(i.propose(interview("Lena")).is_err());
    let next = open(&db).unwrap();
    assert!(next.profiles.contains_key("maya") && !next.profiles.contains_key("ravi"));
}

#[test]
fn an_import_names_every_shared_row_and_saves_none_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let names = ["Maya", "Dan", "Ines", "Ravi", "Lena"];
    let same: Vec<_> = names.iter().map(|n| person(n, WHEN, THEN)).collect();
    for apply in [false, true] {
        let mut i = open(&db).unwrap();
        let refused = i.import_world(import(&same), apply).unwrap_err();
        let said = format!("{refused:#}");
        assert!(
            said.contains("about Ravi") && said.contains("about Lena"),
            "{said}"
        );
        assert!(!said.contains("about Maya"), "{said}");
        assert_eq!(fs::read_dir(dir.path().join("kinds")).unwrap().count(), 0);
        assert!(open(&db).unwrap().profiles.is_empty());
    }
    // With words of their own for those two, the same file goes in whole.
    let mut fixed = same;
    fixed[3] = person("Ravi", "When the budget moved", "Sent a new table");
    fixed[4] = person("Lena", "When a date was close", "Asked for one more day");
    let mut i = open(&db).unwrap();
    i.import_world(import(&fixed), true).unwrap();
    assert_eq!(open(&db).unwrap().profiles.len(), 5);
    assert_eq!(rows(&db, "ines"), [THEN]);
    assert_eq!(rows(&db, "ravi"), ["Sent a new table"]);
}

#[test]
fn a_folder_with_a_shared_row_in_a_file_opens_without_that_row() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut i = open(&db).unwrap();
    for n in ["Maya", "Dan", "Ines"] {
        let id = i.propose(interview(n)).unwrap().id;
        i.confirm(&id).unwrap();
    }
    // What an earlier version left on disk, or what you wrote by hand.
    let of = |n: &str| dir.path().join(format!("kinds/entity-{n}.yaml"));
    let maya = fs::read_to_string(of("maya")).unwrap();
    let ravi = maya.replace("Maya", "Ravi").replace("maya", "ravi");
    fs::write(of("ravi"), ravi).unwrap();
    for _ in 0..2 {
        let next = open(&db).unwrap();
        assert_eq!(next.profiles["ravi"].name, "Ravi");
        assert_eq!(rows(&db, "maya"), [THEN]);
        assert!(rows(&db, "ravi").is_empty());
    }
    let saved = |id: &str| {
        db.read_sql(|c| {
            c.query_row(
                "SELECT count(*) FROM intake_versions WHERE object=?1",
                [format!("entity:{id}")],
                |r| r.get::<_, i64>(0),
            )
        })
        .unwrap()
    };
    // Reading the file again saves no new version of the card.
    let before = saved("ravi");
    open(&db).unwrap();
    assert_eq!(saved("ravi"), before);
}
