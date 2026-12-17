//! Builds 1: an exclusive operating-system lock on the data folder, held for the
//! server's whole life; 127.0.0.1 on a free port; `{port, url, token, version}` in a file
//! only you can read. Builds 11: the store's integrity check runs at start.

mod support;

use std::fs;

use server::{Bind, ServerFile, StartError, folder};
use support::*;

#[test]
fn a_second_server_on_the_same_folder_finds_the_lock_held_until_the_first_is_gone() {
    let root = folder("lock");
    let clock = clock();
    let Bind::Bound(first) = server::bind(options(&root, &clock)).unwrap() else {
        panic!("the first server takes the lock")
    };
    assert!(
        matches!(server::bind(options(&root, &clock)).unwrap(), Bind::Held),
        "the lock is held from binding on, before server.json is written"
    );

    let running = first.publish().unwrap();
    assert!(matches!(
        server::bind(options(&root, &clock)).unwrap(),
        Bind::Held
    ));

    // A crash takes the lock with it, as the operating system drops it when a process ends.
    running.crash();
    let Bind::Bound(second) = server::bind(options(&root, &clock)).unwrap() else {
        panic!("after a crash the lock is free")
    };
    second.publish().unwrap().stop();
}

#[test]
fn server_json_names_the_port_url_token_and_copy_and_only_you_can_read_it() {
    let root = folder("server-json");
    let running = start(options(&root, &clock()));
    let path = root.join(folder::SERVER_FILE);
    let on_disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let keys: Vec<_> = on_disk.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["port", "schema", "token", "url", "version"]);

    let file: ServerFile = serde_json::from_value(on_disk).unwrap();
    assert_eq!(&file, running.info());
    assert_eq!(file.url, format!("http://127.0.0.1:{}/", file.port));
    assert_eq!(file.version, VERSION);
    assert_eq!(file.schema, Some(store::SCHEMA_VERSION));
    assert_eq!(file.token.len(), 64, "32 random bytes, in hex");
    assert!(file.token.bytes().all(|b| b.is_ascii_hexdigit()));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "server.json is readable only by you");
        let lock = fs::metadata(root.join(folder::LOCK_FILE)).unwrap();
        assert_eq!(lock.permissions().mode() & 0o777, 0o600);
    }

    // Loopback only: the port answers on 127.0.0.1, and the token changes at each start.
    assert_eq!(get(&file, "/health").0, 200);
    running.stop();
    assert!(!path.exists(), "a server that stops removes its file");
    // A program that knows the commit it was built from names it.
    let again = start(options(&root, &clock()).build(Some("200-bbb")));
    assert_ne!(again.info().token, file.token);
    let file = folder::read_server_file(&root).unwrap();
    assert_eq!(file.build.as_deref(), Some("200-bbb"));
    again.stop();
}

#[test]
fn a_server_that_stops_frees_the_lock() {
    let root = folder("stop");
    let running = start(options(&root, &clock()));
    assert!(!folder::lock_is_free(&root));
    running.stop();
    assert!(folder::lock_is_free(&root));
}

#[test]
fn a_damaged_database_is_reported_at_start_and_no_server_starts() {
    let root = folder("corrupt");
    let db = root.join(store::folder::DB_FILE);
    let mut bytes = fs::read(&db).unwrap();
    // Overwrite the second page and later ones with noise; the header stays readable.
    for b in bytes.iter_mut().skip(4096) {
        *b = 0x5a;
    }
    fs::write(&db, &bytes).unwrap();

    let err = match server::bind(options(&root, &clock())) {
        Err(err) => err,
        Ok(_) => panic!("a damaged database must stop the start"),
    };
    assert!(matches!(err, StartError::Open(_)), "{err:?}");
    assert!(
        err.to_string().contains("integrity check"),
        "the message says why: {err}"
    );
    assert!(!root.join(folder::SERVER_FILE).exists());
    assert!(folder::lock_is_free(&root), "a failed start keeps no lock");
}

#[test]
fn a_new_data_folder_is_made_at_the_first_start() {
    let root = scratch("first-start");
    let running = start(options(&root, &clock()));
    assert!(root.join(store::folder::DB_FILE).is_file());
    assert!(
        root.join(folder::SETTINGS_FILE).is_file(),
        "a settings file to edit"
    );
    running.stop();
}
