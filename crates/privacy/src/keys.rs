//! The data folder's key (design §04 "Where everything is kept", §15 "Losing the one
//! file"; package 6.3, builds 1 and 9). It lives in the system keychain: Keychain
//! Services on macOS, the Credential Manager on Windows, the Secret Service elsewhere.
//! With `$REHEARSAL_KEYCHAIN` set, it is a file in that folder instead.
//!
//! The key is shown once, as a recovery phrase of 24 words, when it is made. A key made
//! with no terminal to show it on (an agent started the server) waits, and the first
//! `rehearsal up` in a terminal shows it, or Today does until you say you wrote it down. A folder whose key is not in the keychain is
//! never given a new one over its data: it opens again only with its phrase.

use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use store::key::{self, Key};
use store::{Db, Encrypted, OpenError};
use zeroize::Zeroizing;

/// The keychain item's service. Its account is the folder's id.
pub const SERVICE: &str = "Rehearsal data folder";

/// Beside the database while the phrase of a key made with no terminal has not been
/// shown. It holds no secret.
pub const UNSHOWN: &str = "key.unshown";

/// Look in the system keychain when a folder's key is needed. The binary calls this once
/// at its start.
pub fn install() {
    key::set_lookup(keychain_lookup);
}

fn keychain_lookup(id: &str) -> Result<Option<Key>, String> {
    let entry = keyring::Entry::new(SERVICE, id).map_err(|e| keychain_error(&e))?;
    match entry.get_password() {
        Ok(hex) => {
            let hex = Zeroizing::new(hex);
            Key::from_hex(&hex)
                .map(Some)
                .ok_or_else(|| "the keychain item for this folder is not a key".into())
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(keychain_error(&e)),
    }
}

fn keychain_error(e: &keyring::Error) -> String {
    format!(
        "the system keychain could not be used ({e}). On a machine with no keychain, set \
         {} to a folder only you can read",
        key::KEYCHAIN_ENV
    )
}

/// Keep a folder's key: in `$REHEARSAL_KEYCHAIN` if it is set, else the system keychain.
fn save(id: &str, k: &Key) -> Result<(), String> {
    match key::keychain_folder() {
        Some(dir) => key::file::write(&dir, id, k).map_err(|e| format!("{}: {e}", dir.display())),
        None => keyring::Entry::new(SERVICE, id)
            .and_then(|entry| entry.set_password(k.hex().as_str()))
            .map_err(|e| keychain_error(&e)),
    }
}

/// Remove a folder's key from where it is kept (`rehearsal wipe`).
pub fn delete(root: &Path) -> Result<(), String> {
    let Some(id) = key::folder_id(root).map_err(|e| e.to_string())? else {
        return Ok(());
    };
    key::lock(root);
    match key::keychain_folder() {
        Some(dir) => key::file::delete(&dir, &id).map_err(|e| e.to_string()),
        None => match keyring::Entry::new(SERVICE, &id).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(keychain_error(&e)),
        },
    }
}

/// Where the key is kept, in words, for the Sources screen.
pub fn kept_in() -> String {
    match key::keychain_folder() {
        Some(dir) => format!("a key file in {}", dir.display()),
        None => "this computer's keychain".into(),
    }
}

/// The recovery phrase of a key: 24 words from the BIP-39 English list, the last of
/// which carries a checksum.
pub fn phrase(k: &Key) -> Zeroizing<String> {
    let words = bip39::Mnemonic::from_entropy(k.bytes()).expect("32 bytes make 24 words");
    Zeroizing::new(words.to_string())
}

/// The key a recovery phrase gives back. Case and spacing do not matter.
pub fn from_phrase(text: &str) -> Result<Key, String> {
    let words: Zeroizing<String> = Zeroizing::new(
        text.split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
            .join(" "),
    );
    let parsed = bip39::Mnemonic::parse_in_normalized(bip39::Language::English, &words)
        .map_err(|e| format!("that is not a recovery phrase: {e}"))?;
    let (bytes, len) = parsed.to_entropy_array();
    if len != 32 {
        return Err("a recovery phrase has 24 words".into());
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes[..32]);
    let k = Key::from_bytes(out);
    out.fill(0);
    Ok(k)
}

/// What [`prepare`] found and did.
pub enum Prepared {
    /// The folder has its key and its phrase was shown before.
    Ready { encrypted: Encrypted },
    /// Show this phrase now: it will not be shown again.
    Show {
        phrase: Zeroizing<String>,
        encrypted: Encrypted,
    },
    /// A phrase waits for a terminal to be shown on.
    Waiting { encrypted: Encrypted },
}

impl fmt::Debug for Prepared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Prepared::Ready { encrypted } => write!(f, "Ready({encrypted:?})"),
            Prepared::Show { encrypted, .. } => write!(f, "Show(.., {encrypted:?})"),
            Prepared::Waiting { encrypted } => write!(f, "Waiting({encrypted:?})"),
        }
    }
}

#[derive(Debug)]
pub enum PrepareError {
    /// The folder's data is encrypted and its key is not where keys are kept.
    Locked,
    Failed(String),
}

impl fmt::Display for PrepareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PrepareError::Locked => f.write_str(
                "this folder's data is encrypted and its key is not in this computer's \
                 keychain; it opens again only with its recovery phrase",
            ),
            PrepareError::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for PrepareError {}

fn failed(e: impl fmt::Display) -> PrepareError {
    PrepareError::Failed(e.to_string())
}

/// Before a server starts on a folder: give it a key if it has none, encrypt in place
/// what was written before encryption, and say whether a phrase is to be shown. The
/// caller holds the folder lock. `terminal` is whether a person can see the phrase now.
pub fn prepare(root: &Path, terminal: bool) -> Result<Prepared, PrepareError> {
    fs::create_dir_all(root).map_err(failed)?;
    let id = key::make_folder_id(root).map_err(failed)?;
    let k = match key::find(root).map_err(PrepareError::Failed)? {
        Some(k) => k,
        None => {
            if holds_encrypted_data(root).map_err(failed)? {
                return Err(PrepareError::Locked);
            }
            let k = Key::generate().map_err(failed)?;
            save(&id, &k).map_err(PrepareError::Failed)?;
            key::unlock(root, k.clone());
            mark_unshown(root).map_err(failed)?;
            k
        }
    };
    let encrypted = store::encrypt_in_place(root, &k).map_err(|e| failed(e.0))?;
    if !phrase_waiting(root) {
        return Ok(Prepared::Ready { encrypted });
    }
    if !terminal {
        return Ok(Prepared::Waiting { encrypted });
    }
    let shown = phrase(&k);
    fs::remove_file(root.join(UNSHOWN)).map_err(failed)?;
    Ok(Prepared::Show {
        phrase: shown,
        encrypted,
    })
}

/// Whether a phrase waits to be shown.
pub fn phrase_waiting(root: &Path) -> bool {
    root.join(UNSHOWN).is_file()
}

/// The phrase of a key made with no terminal to show it on, once: after this, it is not
/// shown again.
pub fn take_waiting_phrase(root: &Path) -> Result<Option<Zeroizing<String>>, String> {
    let shown = waiting_phrase(root)?;
    if shown.is_some() {
        phrase_written(root)?;
    }
    Ok(shown)
}

/// The phrase that waits to be shown, left waiting: Today shows it until you say you wrote
/// it down ([`phrase_written`]), so a reload does not lose it.
pub fn waiting_phrase(root: &Path) -> Result<Option<Zeroizing<String>>, String> {
    if !phrase_waiting(root) {
        return Ok(None);
    }
    Ok(key::find(root)?.map(|k| phrase(&k)))
}

/// You wrote the phrase down: neither the page nor `rehearsal up` shows it again.
pub fn phrase_written(root: &Path) -> Result<(), String> {
    match fs::remove_file(root.join(UNSHOWN)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Whether the folder holds encrypted data whose key is not to be found: it opens again
/// only with its recovery phrase ([`restore`]).
pub fn is_locked(root: &Path) -> bool {
    matches!(key::find(root), Ok(None)) && holds_encrypted_data(root).unwrap_or(false)
}

fn mark_unshown(root: &Path) -> io::Result<()> {
    fs::write(
        root.join(UNSHOWN),
        "The recovery phrase of this folder's key has not been shown yet. Run \
         `rehearsal up` in a terminal to see it, once.\n",
    )
}

/// Whether the folder holds a database or snapshot that is encrypted.
fn holds_encrypted_data(root: &Path) -> io::Result<bool> {
    let mut files = vec![root.join(store::folder::DB_FILE)];
    if let Ok(entries) = fs::read_dir(root.join(store::folder::SNAPSHOTS)) {
        files.extend(entries.filter_map(|e| e.ok().map(|e| e.path())));
    }
    for file in files {
        if file.extension().is_none_or(|x| x != "db") {
            continue;
        }
        // A database, encrypted or not, is whole pages of 512 bytes at the least: a file
        // of another length is not one.
        if fs::metadata(&file).is_ok_and(|m| m.len() % 512 != 0) {
            continue;
        }
        let mut bytes = Vec::with_capacity(16);
        let Ok(f) = fs::File::open(&file) else {
            continue;
        };
        if io::Read::take(f, 16).read_to_end(&mut bytes).is_err() {
            continue;
        }
        if !bytes.is_empty() && !b"SQLite format 3\0".starts_with(&bytes) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Put a folder's key back in the keychain from its recovery phrase. The phrase must
/// open the folder's database; another folder's phrase is refused and nothing is kept.
pub fn restore(root: &Path, text: &str) -> Result<(), String> {
    let k = from_phrase(text)?;
    let id = key::make_folder_id(root).map_err(|e| e.to_string())?;
    key::unlock(root, k.clone());
    match Db::open(root) {
        Ok(_) => {}
        Err(OpenError::Locked(_)) => {
            key::lock(root);
            return Err("that phrase does not open this folder's data".into());
        }
        Err(e) => {
            key::lock(root);
            return Err(e.to_string());
        }
    }
    save(&id, &k)
}
