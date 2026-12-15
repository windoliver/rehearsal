//! A user-approved world moves through the same intake path as individual cards.
use serde_json::{Value, json};
use std::process::{Command, Output};
use tempfile::TempDir;

struct Folder(TempDir);
impl Folder {
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .env("REHEARSAL_KEYCHAIN", self.0.path().join("keys"))
            .arg("--data")
            .arg(self.0.path().join("world"))
            .args(args)
            .output()
            .unwrap()
    }
    fn load(&self, data: &Value, apply: bool) -> Result<Value, String> {
        let file = self.0.path().join("input world.json");
        std::fs::write(&file, data.to_string()).unwrap();
        let mut args = vec!["intake", "import", file.to_str().unwrap()];
        if apply {
            args.push("--apply");
        }
        args.push("--json");
        let out = self.run(&args);
        if out.status.success() {
            Ok(serde_json::from_slice(&out.stdout).unwrap())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    }
    fn files(&self) -> usize {
        std::fs::read_dir(self.0.path().join("world/kinds"))
            .map(|i| i.count())
            .unwrap_or_default()
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = self.run(&["down"]);
    }
}
fn example() -> Value {
    json!({
        "kinds":[{"name":"Radio","sentence":"A relay transmits a survey.","event":"Uplink opens","dependencies":"Weather","prediction":"Can it transmit?","source":"Radio log"}],
        "entities":[
            {"mode":"thing","kind":"yours/radio","name":"North Relay","sentence":"A relay at the coast.","event":"Send","dependencies":"Battery","prediction":"Signal strength","source":"Site log"},
            {"mode":"number","kind":"duration","name":"Queue time","sentence":"Minutes in the queue.","measure":"Minutes","low":1,"best":5,"high":10,"confidence":80},
            {"mode":"person","name":"Alex","sentence":"Alex checks the report.","exchange":"I asked for a review.","when":"The report was ready","response":"Sent two corrections","handle":"alex@example.org","source":"Study notes"}
        ],
        "links":[{"from":"north-relay","to":"queue-time","label":"Adds delay","direction":"up","strength":"medium","sentence":"The relay adds delay."}]
    })
}
#[test]
fn preview_apply_reopen_and_reject_repeat_without_overwriting() {
    let f = Folder(tempfile::tempdir().unwrap());
    let plan = f.load(&example(), false).unwrap();
    assert_eq!(plan["applied"], false);
    let slash = f.run(&[
        "/intake",
        "import",
        f.0.path().join("input world.json").to_str().unwrap(),
        "--json",
    ]);
    assert!(slash.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&slash.stdout).unwrap(),
        plan
    );
    assert_eq!(plan["entities"][0]["id"], "north-relay");
    assert_eq!(plan["links"][0]["to"], "queue-time");
    assert_eq!(f.files(), 0);
    assert_eq!(f.load(&example(), true).unwrap()["applied"], true);
    let n = f.files();
    assert!(n >= 5);
    assert!(f.load(&example(), true).is_err());
    assert_eq!(f.files(), n);
    assert!(f.run(&["down"]).status.success());
    let profile = f.run(&["context", "north-relay"]);
    assert!(
        profile.status.success(),
        "{}",
        String::from_utf8_lossy(&profile.stderr)
    );
    assert!(
        std::fs::read_to_string(f.0.path().join("world/kinds/entity-north-relay.yaml"))
            .unwrap()
            .contains("Adds delay")
    );
}
#[test]
fn bad_last_link_and_conflicting_identities_leave_no_partial_world() {
    let f = Folder(tempfile::tempdir().unwrap());
    let mut data = example();
    data["links"][0]["to"] = json!("unknown");
    assert!(f.load(&data, true).unwrap_err().contains("link"));
    assert_eq!(f.files(), 0);
    let mut data = example();
    let mut alias = data["entities"][2].clone();
    alias["name"] = json!("Other name");
    data["entities"].as_array_mut().unwrap().push(alias);
    assert!(f.load(&data, true).unwrap_err().contains("handle"));
    assert_eq!(f.files(), 0);
    let mut data = example();
    data["entities"][1]["kind"] = json!("yours/../secret");
    assert!(f.load(&data, true).is_err());
    assert!(f.load(&json!({"entities":[],"apply":true}), false).is_err());
    assert_eq!(f.files(), 0);
}

#[test]
fn record_identifiers_are_visible_before_import_and_in_the_interview() {
    use std::process::Stdio;
    let f = Folder(tempfile::tempdir().unwrap());
    let mut data = example();
    let entity = &mut data["entities"][0];
    entity["kind"] = json!("work/project");
    entity["identifiers"] = json!([{"field":"channel_id","value":"C-north","source":"Team log"}]);
    let input = f.0.path().join("project.json");
    std::fs::write(&input, data.to_string()).unwrap();
    let preview = f.run(&["intake", "import", input.to_str().unwrap()]);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    assert!(String::from_utf8_lossy(&preview.stdout).contains("channel_id  C-north  Team log"));
    assert_eq!(f.files(), 0);
    data["entities"][0]["identifiers"][0]["field"] = json!("name");
    assert!(f.load(&data, true).is_err());
    assert_eq!(f.files(), 0);

    let answers = f.0.path().join("answers.txt");
    let interview = |text: &str| {
        std::fs::write(&answers, text).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .env("REHEARSAL_KEYCHAIN", f.0.path().join("keys"))
            .arg("--data")
            .arg(f.0.path().join("world"))
            .arg("intake")
            .stdin(Stdio::from(std::fs::File::open(&answers).unwrap()))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let project = interview(
        "Relay at the coast.\nthing\nNorth Relay\nwork/project\nSend\nBattery\nSignal strength\nSite log\nidentifier\nchannel_id\nC-north\nTeam log\nrelay@example.invalid\nyes\n",
    );
    assert!(project.contains("channel_id  C-north  Team log / relay@example.invalid"));
    let meeting = interview(
        "Team review.\nthing\nMonday review\npeople/meeting\nMeet\nTeam\nDuration\nCalendar\nidentifier\nseries\nNorth review\nCalendar\n\nyes\n",
    );
    assert!(meeting.contains("series  North review  Calendar"));
    assert!(!meeting.contains("channel_id"));
    let text =
        std::fs::read_to_string(f.0.path().join("world/kinds/entity-north-relay.yaml")).unwrap();
    assert!(text.contains("C-north") && text.contains("Team log") && text.contains("since"));
}

/// Issue 186. The terminal shows both names with the three choices, in the preview of a
/// file, in an interview and in the list of drafts.
#[test]
fn two_names_for_one_project_are_shown_with_three_choices() {
    let f = Folder(tempfile::tempdir().unwrap());
    let project = |name: &str| {
        json!({"mode":"thing","kind":"work/project","name":name,"sentence":"Move the billing.",
            "event":"It ships","dependencies":"Review","prediction":"Will it ship?","source":"Plan"})
    };
    let long = json!({"entities":[project("Harbor billing migration"), project("Kestrel")]});
    assert_eq!(f.load(&long, true).unwrap()["duplicates"], json!([]));
    let mut short = json!({"entities":[project("Harbor billing")]});
    let refused = f.load(&short, true).unwrap_err();
    assert!(
        refused.contains("Harbor billing may be Harbor billing migration"),
        "{refused}"
    );
    let file = f.0.path().join("input world.json");
    let out = f.run(&["intake", "import", file.to_str().unwrap()]);
    let shown = String::from_utf8_lossy(&out.stdout).into_owned();
    for part in [
        "Harbor billing may be Harbor billing migration",
        r#"Same thing: {"entity":"harbor-billing","same_as":"harbor-billing-migration"}"#,
        r#"Part of: {"entity":"harbor-billing-migration","part_of":"harbor-billing"}"#,
        r#"Different: {"different_from":"harbor-billing-migration","entity":"harbor-billing"}"#,
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    let plan = f.load(&short, false).unwrap();
    short["duplicates"] = json!([plan["duplicates"][0]["choices"]["Part of"]]);
    let applied = f.load(&short, true).unwrap();
    assert_eq!(applied["duplicates"][0]["choice"], "Part of");
    assert_eq!(applied["links"][0]["label"], "part of");
    let card =
        f.0.path()
            .join("world/kinds/entity-harbor-billing-migration.yaml");
    assert!(std::fs::read_to_string(card).unwrap().contains("part of"));

    let interview = |text: &str| {
        let answers = f.0.path().join("answers.txt");
        std::fs::write(&answers, text).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .env("REHEARSAL_KEYCHAIN", f.0.path().join("keys"))
            .arg("--data")
            .arg(f.0.path().join("world"))
            .arg("intake")
            .stdin(std::fs::File::open(&answers).unwrap())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let draft = "A short name.\nthing\nKestrel (K2)\nwork/project\nIt ships\nReview\nWhen?\nChat\n";
    interview(&format!("{draft}keep\n"));
    let listed = f.run(&["intake", "list", "--json"]);
    let drafts: Value = serde_json::from_slice(&listed.stdout).unwrap();
    let pair = drafts[0]["alike"][0]["id"].as_str().unwrap();
    let id = drafts[0]["id"].as_str().unwrap();
    assert!(!f.run(&["intake", "confirm", id]).status.success());
    assert!(f.run(&["intake", "different", pair]).status.success());
    assert!(f.run(&["intake", "confirm", id]).status.success());

    let same = interview(
        "A short name.\nthing\nKestrel app\nwork/project\nIt ships\nReview\nWhen?\nChat\nyes\nsame thing\n",
    );
    assert!(same.contains("Kestrel app may be Kestrel."), "{same}");
    assert!(same.contains("Merged."), "{same}");
    let found = f.run(&["map", "find", "Kestrel app", "--json"]);
    let found: Value = serde_json::from_slice(&found.stdout).unwrap();
    assert_eq!(found["matched"], 1, "{found}");
}
