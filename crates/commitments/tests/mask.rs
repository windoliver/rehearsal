//! Masking a credential in stored promises (#147): an item and its mentions quote the
//! record a promise was read from, and a record stored before ingest masked credentials
//! (#129) was quoted with them. Afterwards no text of an item holds the credential, and a
//! restatement read from a masked record still finds the item.
//!
//! The credential and every text here are invented.

mod support;

use std::fs;
use std::path::PathBuf;

use commitments::extract::{Extraction, NoPeople};
use commitments::records::Record;
use commitments::{Commitments, mask_sentences};
use store::Db;
use support::*;

const SECRET: &str = "marmalade-glockenspiel-fake";
const MARKER: &str = "[masked credential]";

fn masker(text: &str) -> String {
    text.replace(SECRET, MARKER)
}

/// Maya's promise with `credential` in it, read from the record `id`.
fn reset(c: &Commitments<'_>, id: &str, hour: i64, credential: &str) -> (usize, usize) {
    let at = start().plus(hours(hour));
    let record = Record::of(hour, message(id, at, MAIL, MAYA, &[YOU], "wifi", "A note."));
    let found = promise(
        &format!("I'll reset the wifi password: {credential} tonight."),
        &format!("Reset the wifi password: {credential} tonight"),
        "author",
        "recipient",
        None,
        0.9,
    );
    let extraction = Extraction {
        found: vec![found],
        label: String::new(),
    };
    let done = c.apply(&record, &extraction, &NoPeople, at).unwrap();
    (done.items.len(), done.mentions)
}

/// The database and every snapshot, with its bytes.
fn files(db: &Db) -> Vec<(PathBuf, Vec<u8>)> {
    let mut paths = vec![db.db_path()];
    paths.extend(db.snapshots().unwrap());
    paths
        .into_iter()
        .map(|p| (p.clone(), fs::read(p).unwrap()))
        .collect()
}

/// Whether a file holds a word of the credential, which the key an item is matched by
/// keeps in plain words.
fn holds(bytes: &[u8]) -> bool {
    let word = b"glockenspiel";
    bytes.windows(word.len()).any(|w| w == word)
}

#[test]
fn masking_a_promise_rewrites_its_item_its_mentions_its_key_and_every_snapshot() {
    let folder = Folder::new("mask");
    let c = folder.commitments();
    assert_eq!(reset(&c, "m1", 0, SECRET), (1, 0));
    assert_eq!(reset(&c, "m2", 1, SECRET), (0, 1), "said again: a mention");
    let other = Extraction {
        found: vec![promise(
            "I'll send the sketch.",
            "Send the sketch",
            "author",
            "recipient",
            None,
            0.9,
        )],
        label: String::new(),
    };
    let dan = message("m3", start(), MAIL, DAN, &[YOU], "sketch", "A note.");
    c.apply(&Record::of(3, dan), &other, &NoPeople, start())
        .unwrap();
    folder.snapshot(start().plus(days(1))).unwrap();
    let before = c.all().unwrap();
    assert_eq!(files(&folder).len(), 2, "the database and a snapshot");
    assert!(files(&folder).iter().all(|(_, bytes)| holds(bytes)));

    assert_eq!(
        mask_sentences(&folder, &folder.snapshots().unwrap(), masker).unwrap(),
        1,
        "one item"
    );

    for (path, bytes) in files(&folder) {
        assert!(!holds(&bytes), "left in {}", path.display());
    }
    let mut expected = before;
    for item in &mut expected {
        item.sentence = masker(&item.sentence);
        item.what = masker(&item.what);
    }
    assert_eq!(
        c.all().unwrap(),
        expected,
        "nothing else of an item changed"
    );
    let mentions: Vec<String> = folder
        .read_sql(|c| {
            let mut q = c.prepare("SELECT sentence FROM commitments_mentions ORDER BY record")?;
            q.query_map([], |r| r.get(0))?.collect()
        })
        .unwrap();
    let said = format!("I'll reset the wifi password: {MARKER} tonight.");
    assert_eq!(mentions, [&said, &said, "I'll send the sketch."]);

    // Said once more, read from a record ingest masked: the same promise, not a new one.
    assert_eq!(reset(&c, "m4", 2, MARKER), (0, 1));

    // Masking again changes nothing.
    let once = files(&folder);
    assert_eq!(
        mask_sentences(&folder, &folder.snapshots().unwrap(), masker).unwrap(),
        0
    );
    assert!(files(&folder) == once, "every file is as it was");
}

#[test]
fn a_folder_without_promises_is_left_without_them() {
    let folder = Folder::new("mask-none");
    assert_eq!(
        mask_sentences(&folder, &folder.snapshots().unwrap(), masker).unwrap(),
        0
    );
    assert!(!commitments::present(&folder).unwrap());
}
