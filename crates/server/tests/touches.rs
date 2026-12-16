//! Issue 256: who else a choice touches, and whether its comparison's run plays them.
//!
//! The pack is `fixtures/packs/plan`, invented: Maya owns Atlas, Atlas is owned by Maya, and
//! Beacon depends on Atlas, all three stored relations. Setting a date for Atlas is
//! ranked on whether Atlas lands: the milestone reaches Maya through `plan/owns`, her
//! commitment reaches Atlas through `plan/owned_by`, and nothing in that run reacts to the
//! slip that `plan/depends_on` carries. No run calls a model.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ingest::Unwired;
use kernel::nouns::{Entity, EntityId, KindId, Relation, RelationTypeId};
use serde_json::{Value, json};
use server::wire;
use store::Db;
use support::*;

const STATED: &str = "2026-11-25T09:00:00Z";

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

fn entity(id: &str, kind: &str, key: &str, value: &str) -> Entity {
    Entity {
        id: EntityId::new(id),
        kind: KindId::new(kind),
        keys: BTreeMap::from([(key.to_owned(), value.to_owned())]),
        stated: BTreeMap::new(),
    }
}

fn relation(kind: &str, from: &str, to: &str) -> Relation {
    Relation {
        kind: RelationTypeId::new(kind),
        from: EntityId::new(from),
        to: EntityId::new(to),
        since: t("2026-11-01T00:00:00Z"),
        until: None,
    }
}

/// Change one passage of a file, which must hold it.
fn edit(path: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(path).unwrap();
    assert!(text.contains(from), "{from} is not in {}", path.display());
    fs::write(path, text.replacen(from, to, 1)).unwrap();
}

/// A data folder with the plan pack, Atlas, Beacon and Maya, and their three relations.
/// A decision needs a choice that asks first, so this copy of the pack adds one: a
/// question put to the project, which nothing reacts to.
fn plan_folder(name: &str) -> PathBuf {
    let root = folder(name);
    let pack = root.join("packs/plan");
    copy_dir(&fixture("packs/plan"), &pack);
    edit(
        &pack.join("kinds/project.yaml"),
        "events:\n",
        "events:\n  plan/question:\n    version: 1\n    about: a question put to the project's owner\n",
    );
    fs::write(
        pack.join("choices/ask_owner.yaml"),
        "choice: plan/ask_owner\nfor: plan/project\nabout: ask its owner first\n\
         change: {inject: [{event: plan/question}]}\nopens: [plan/lands_within-v1]\n",
    )
    .unwrap();
    edit(
        &pack.join("pack.yaml"),
        "choices: [plan/set_milestone, plan/wait]",
        "choices: [plan/set_milestone, plan/wait, plan/ask_owner]",
    );
    let db = Db::open(&root).unwrap();
    let at = t(STATED);
    for kind in wire::packs(&root).unwrap()[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    for e in [
        entity("atlas", "plan/project", "tracker", "ATL-1"),
        entity("beacon", "plan/project", "tracker", "BCN-1"),
        entity("maya", "plan/person", "email", "maya@example.invalid"),
    ] {
        db.put_entity(&e, at).unwrap();
    }
    for r in [
        relation("plan/owns", "maya", "atlas"),
        relation("plan/owned_by", "atlas", "maya"),
        relation("plan/depends_on", "beacon", "atlas"),
    ] {
        db.put_relation(&r, at).unwrap();
    }
    root
}

#[test]
fn compare_says_which_links_of_its_subject_the_run_plays() {
    let root = plan_folder("touches-played");
    let running = start(options(&root, &clock()).routes(vec![
        server::core_routes(),
        server::situations::routes::<Unwired>(),
        server::touches::routes(),
    ]));
    let file = running.info();
    let asked = json!({"text":"Set a date for Atlas?","about":"atlas","wait_ms":0});
    let (code, reply) = send_json(file, "POST", "/recommend", &asked);
    assert_eq!(code, 200, "{reply}");
    let id = reply["described"].as_str().unwrap().to_owned();
    let (code, v) = send_json(
        file,
        "GET",
        &format!("/view/compare/{id}/touches"),
        &Value::Null,
    );
    assert_eq!(code, 200, "{v}");
    let mut rows: Vec<(&str, &str, bool)> = v["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            let (from, to) = (&l["from"]["id"], &l["to"]["id"]);
            (
                from.as_str().unwrap(),
                to.as_str().unwrap(),
                l["played"] == true,
            )
        })
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        [
            ("atlas", "maya", true),
            ("beacon", "atlas", false),
            ("maya", "atlas", true),
        ],
        "{v}"
    );
    assert_eq!(v["matched"], 3);
    // An unknown situation is refused, and says so.
    let (code, v) = send_json(file, "GET", "/view/compare/nope/touches", &Value::Null);
    assert_eq!(code, 404, "{v}");
    running.stop();
}
