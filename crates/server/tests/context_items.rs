//! #67: the contribution shared by the Entity card and context, before either
//! product package is required. Only the reader and the base card are fixtures.

mod support;

use kernel::api::StoreError;
use kernel::nouns::EntityId;
use serde_json::{Value, json};
use server::context_items::{Access, ContextItems, Item, Owner, State};
use store::Db;

fn fixture(db: &Db) {
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE promises (person, speaker, state, sentence);
             INSERT INTO promises VALUES
               ('p17', 'them', 'open',  'I will check the proof.'),
               ('p17', 'you',  'open',  'I will send the sketch.'),
               ('p17', NULL,   'maybe', 'I will find a printer.'),
               ('p17', 'them', 'maybe', 'I might bring samples.'),
               ('p17', 'you',  'done',  'I will book the room.'),
               ('p18', 'you',  'open',  'I will collect the signs.');",
        )
    })
    .unwrap();
}

fn read(db: &Db, _: &EntityId) -> Result<Vec<Item>, StoreError> {
    // Include a different pair too, to catch a contribution leaking across cards.
    db.read_sql(|conn| {
        conn.prepare("SELECT person, speaker, state, sentence FROM promises")?
            .query_map([], |row| {
                Ok(Item {
                    entity: EntityId::new(row.get::<_, String>(0)?),
                    owner: match row.get::<_, Option<String>>(1)?.as_deref() {
                        Some("you") => Owner::You,
                        Some("them") => Owner::Them,
                        None => Owner::Unnamed,
                        _ => unreachable!(),
                    },
                    state: match row.get::<_, String>(2)?.as_str() {
                        "open" => State::Open,
                        "maybe" => State::Maybe,
                        "done" => State::Closed,
                        _ => unreachable!(),
                    },
                    sentence: row.get(3)?,
                })
            })?
            .collect()
    })
}

#[test]
fn both_directions_match_the_entity_card_and_maybe_stays_put() {
    let db = Db::open(&support::folder("contribution")).unwrap();
    fixture(&db);
    let entity = EntityId::new("p17");
    let items = ContextItems::Registered(read);
    let mut card: Value = serde_json::from_str(include_str!(
        "../../../web/public/fixtures/entity/filled.json"
    ))
    .unwrap();
    let rows = items.between(&db, &entity).unwrap();
    assert_eq!(
        json!(rows),
        json!([
            {"label": "You owe", "value": "I will send the sketch."},
            {"label": "Owed to you", "value": "I will check the proof."}
        ])
    );
    card["panels"]["between"]["data"]["figures"]
        .as_array_mut()
        .unwrap()
        .extend(rows.iter().map(|row| json!(row)));
    let schema: Value =
        serde_json::from_str(include_str!("../../../web/schema/entity.schema.json")).unwrap();
    jsonschema::validate(&schema, &card).unwrap();

    let name = card["name"].as_str().unwrap();
    let text = items
        .context(&db, &entity, Access::Text, || Ok(name.into()))
        .unwrap();
    let owed = "You owe  I will send the sketch.\nOwed to you  I will check the proof.";
    assert_eq!(text, format!("{name}\n{owed}"));
    let after = read(&db, &entity).unwrap();
    let unnamed = after
        .iter()
        .find(|item| item.owner == Owner::Unnamed)
        .unwrap();
    assert_eq!(unnamed.state, State::Maybe);
}

#[test]
fn even_an_open_row_cannot_assign_an_unnamed_speaker_to_the_person() {
    let db = Db::open(&support::folder("unnamed")).unwrap();
    let items = ContextItems::Registered(|_, entity| {
        Ok(vec![Item {
            entity: entity.clone(),
            owner: Owner::Unnamed,
            state: State::Open,
            sentence: "I will find a printer.".into(),
        }])
    });
    assert!(items.between(&db, &"p17".into()).unwrap().is_empty());
}

#[test]
fn local_only_short_circuits_both_reads_and_prints_only_the_page_link() {
    let db = Db::open(&support::folder("link-only")).unwrap();
    let items = ContextItems::Registered(|_, _| panic!("read restricted commitments"));
    let link = "http://127.0.0.1:12345/world/person/p17";
    let text = items
        .context(
            &db,
            &"p17".into(),
            Access::LocalOnly(link.parse().unwrap()),
            || panic!("read restricted card"),
        )
        .unwrap();
    assert_eq!(text, link);
}

#[test]
fn the_card_works_before_the_reader_lands_and_read_errors_are_not_empty_lists() {
    let db = Db::open(&support::folder("optional")).unwrap();
    let entity = EntityId::new("p17");
    assert!(
        ContextItems::Absent
            .between(&db, &entity)
            .unwrap()
            .is_empty()
    );
    let base = || Ok("Base card".to_owned());
    assert_eq!(
        ContextItems::Absent
            .context(&db, &entity, Access::Text, base)
            .unwrap(),
        "Base card"
    );
    let broken = ContextItems::Registered(|_, _| Err(StoreError("unavailable".into())));
    assert!(broken.context(&db, &entity, Access::Text, base).is_err());
}
