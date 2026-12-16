//! A pack's full schema holds each pack it uses once, even when two of them use the same
//! pack. Packs load as the server loads them: each with only the packs its manifest names.
//! The packs here are invented: shelves, books and readers.

use std::fs;
use std::path::{Path, PathBuf};

use kernel::schema::{Pack, load_pack};

/// Write a pack folder with one kind file and return its folder.
fn pack(root: &Path, folder: &str, name: &str, uses: &str, kind: &str) -> PathBuf {
    let dir = root.join(folder);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("kinds")).unwrap();
    fs::write(
        dir.join("pack.yaml"),
        format!("pack: {name}\nversion: 0.1.0\nkernel: \">=1.0 <2.0\"\nuses: [{uses}]\n"),
    )
    .unwrap();
    fs::write(dir.join("kinds/kind.yaml"), kind).unwrap();
    dir
}

const SHELF: &str = "kind: a/shelf\nversion: 1\nattributes:\n  books:\n    type: number\n    unit: count\n    observer: {count: {event: a/shelved}}\nevents:\n  a/shelved: {version: 1}\n";
const BOOK: &str =
    "kind: b/book\nversion: 1\nrelations:\n  b/on_shelf: {version: 1, to: a/shelf}\n";
const READER: &str = "kind: c/reader\nversion: 1\nrelations:\n  c/reads: {version: 1, to: b/book}\n  c/visits: {version: 1, to: a/shelf}\n";

fn root(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("uses")
        .join(name)
}

fn load(dir: &Path, uses: &[&Pack]) -> Pack {
    load_pack(dir, uses).unwrap_or_else(|e| panic!("{} does not load: {e}", dir.display()))
}

#[test]
fn a_pack_that_uses_two_packs_sharing_a_third_loads() {
    let root = root("diamond");
    let a = load(&pack(&root, "a", "a", "", SHELF), &[]);
    let b = load(&pack(&root, "b", "b", "a", BOOK), &[&a]);
    let c = load(&pack(&root, "c", "c", "a, b", READER), &[&a, &b]);

    let kinds: Vec<&str> = c.full.kinds.keys().map(|k| k.as_str()).collect();
    assert_eq!(kinds, ["a/shelf", "b/book", "c/reader"]);
    assert!(c.full.event_types.contains_key(&"a/shelved".into()));
    assert_eq!(c.full.relation_types.len(), 3);
}

#[test]
fn two_different_definitions_of_one_name_still_do_not_load() {
    // Two packs both named `a`, with different shelves: c meets one through b and the
    // other directly. That is two definitions of a/shelf, not one pack met twice.
    let root = root("conflict");
    let a = load(&pack(&root, "a", "a", "", SHELF), &[]);
    let other_a = load(
        &pack(
            &root,
            "other_a",
            "a",
            "",
            &SHELF.replace("version: 1\nattributes", "version: 2\nattributes"),
        ),
        &[],
    );
    let b = load(&pack(&root, "b", "b", "a", BOOK), &[&other_a]);
    let dir = pack(&root, "c", "c", "a, b", READER);
    let why = load_pack(&dir, &[&a, &b])
        .expect_err("two definitions of a/shelf do not load")
        .reasons
        .join("\n");
    assert!(why.contains("kind a/shelf is defined twice"), "{why}");
}
