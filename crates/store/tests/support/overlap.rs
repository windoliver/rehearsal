//! A snapshot asked for in the middle of an erasure, at a point the erasure itself
//! reaches. Shared by the store's, the memory library's and the privacy crate's tests.
//!
//! SQLite calls an auto-extension on the thread that opens a database, as it opens. An
//! erasure opens each snapshot it rewrites: by then it has listed the snapshots, and the
//! database still holds what goes. From there another thread asks for a snapshot, and the
//! erasure goes on only once that one is taken or waits for it. So the two always
//! overlap, however fast or slow either is.
#![allow(dead_code)]

use std::cell::RefCell;
use std::ffi::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Once};
use std::thread::{self, JoinHandle};

use kernel::nouns::{Span, Time};
use store::rusqlite::auto_extension::{init_auto_extension, register_auto_extension};
use store::rusqlite::ffi;
use store::{Db, folder};

type Opened = Box<dyn FnMut(&Path)>;

thread_local! {
    /// What to do when this thread opens a snapshot.
    static OPENED: RefCell<Option<Opened>> = const { RefCell::new(None) };
}

unsafe extern "C" fn opened(
    db: *mut ffi::sqlite3,
    error: *mut *mut c_char,
    _: *const ffi::sqlite3_api_routines,
) -> c_int {
    // SAFETY: the arguments are SQLite's own, passed on as they came. What runs here
    // neither closes `db` nor opens a database on this thread.
    unsafe {
        init_auto_extension(db, error, |conn| {
            let path = PathBuf::from(conn.path().unwrap_or_default());
            if path
                .parent()
                .is_some_and(|d| d.ends_with(folder::SNAPSHOTS))
            {
                OPENED.with_borrow_mut(|then| {
                    if let Some(then) = then {
                        then(&path);
                    }
                });
            }
            Ok(())
        })
    }
}

/// Run `erase` on this thread. Each time it comes to the oldest snapshot, so once in
/// every walk over them, another is asked for on a thread of its own, unless the one
/// before still waits. The first is named by `at`. Returns what `erase` did and the
/// snapshots that were taken, all of them by now.
pub fn asking_for_snapshots<T>(
    db: &Arc<Db>,
    at: Time,
    erase: impl FnOnce() -> T,
) -> (T, Vec<PathBuf>) {
    static REGISTERED: Once = Once::new();
    // SAFETY: registered once for this process and never removed; see `opened`.
    REGISTERED.call_once(|| unsafe { register_auto_extension(opened) }.unwrap());

    let oldest = db.snapshots().unwrap().remove(0);
    let asked: Rc<RefCell<Vec<JoinHandle<PathBuf>>>> = Rc::default();
    let then: Opened = {
        let (db, asked) = (db.clone(), asked.clone());
        Box::new(move |path| {
            if path.file_name() != oldest.file_name() {
                return;
            }
            let mut asked = asked.borrow_mut();
            // Taken, or waiting: nothing else lets the erasure go on.
            let settled = |one: &JoinHandle<PathBuf>| {
                while !one.is_finished() && !db.snapshot_waits() {
                    thread::yield_now();
                }
                one.is_finished()
            };
            if asked.last().is_none_or(settled) {
                let at = at.plus(Span(asked.len() as i64));
                let taking = db.clone();
                asked.push(thread::spawn(move || taking.snapshot(at).unwrap()));
                settled(&asked[asked.len() - 1]);
            }
        })
    };
    OPENED.set(Some(then));
    let done = erase();
    OPENED.set(None);
    let taken: Vec<PathBuf> = asked
        .take()
        .into_iter()
        .map(|one| one.join().expect("the snapshot is taken"))
        .collect();
    assert!(!taken.is_empty(), "the erasure opened a snapshot");
    (done, taken)
}
