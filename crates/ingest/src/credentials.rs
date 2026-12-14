//! Credentials in record text (#129). Real chat and notes sometimes carry one in plain
//! text: a password in a set-up message, a token in a pasted command. At ingest each
//! likely credential is replaced by [`MARKER`] before the record is stored, so the text
//! that model calls, cards, citations, exports and agent tools read never holds it. The
//! raw item a record points at with `raw_ref` keeps the original in `blobs/`, under its
//! source's retention, as before.
//!
//! What is taken for a credential:
//!
//! - a private key block, from its `BEGIN … PRIVATE KEY` line to its `END` line, or to
//!   the end of the text when the block was cut off;
//! - a key in a provider's shape: AWS access key ids; GitHub, GitLab, Slack, Stripe,
//!   Google, npm and Hugging Face tokens; `sk-` API keys; JSON web tokens;
//! - the token after `Bearer`;
//! - the password of a connection string, `scheme://user:password@host`;
//! - the value of a `password: …` pair: a name such as password, pwd, secret, token or
//!   api_key, alone or ending a longer name (`DB_PASSWORD`, `x-api-key`), then `:`, `=`,
//!   `:=` or `=>`, then the value, quoted or up to a space, comma or semicolon.
//!
//! Only the credential goes; the words around it stay. Masking is idempotent: masked text
//! masks to itself, so a record keeps one identity however often it is masked.
//!
//! Records stored before ingest masked are masked once, in place (#147), by [`mask_stored`]: the
//! server runs it at start ([`mask_stored_once`]). Each keeps its id, so whatever cites it
//! still finds it, and takes the text and content key ingest gives the same item today,
//! so adding the item again finds it. The copies other packages keep of its text are
//! masked in the same pass, by each package. Its raw item stays in `blobs/`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;

use kernel::nouns::{Event, EventId, Time, Value};
use regex::Regex;
use store::rusqlite::{OptionalExtension, params};
use store::{Db, Masked};

use crate::{IngestError, Result};

/// What a credential is replaced by.
pub const MARKER: &str = "[masked credential]";

/// The record field that counts the credentials masked in it. Ingest sets it; Sources
/// counts the records that have it.
pub const FIELD: &str = "credentials_masked";

/// The envelope's own bookkeeping: never text from the source. `series_id` is the id of
/// another record, as that record's `seen_via` has it, and must stay equal to it.
const BOOKKEEPING: [&str; 3] = ["seen_via", "raw_ref", "series_id"];

/// One kind of credential. `groups` names the capture groups that hold the credential,
/// first match wins; with none, the whole match is the credential.
struct Pattern {
    re: Regex,
    groups: &'static [&'static str],
}

/// The patterns, in the order they are applied. A key block goes first, so a `key:` pair
/// in front of one cannot take only its first line; pairs go last, so a value another
/// pattern masked reads as the marker.
fn patterns(fold: bool) -> Vec<Pattern> {
    // Provider shapes are matched in their own case, except in a content key, whose
    // parts may be lower-cased (`fold`).
    let case = if fold { "(?i)" } else { "" };
    let marker = regex::escape(MARKER);
    let names = r"(?:[a-z0-9]+[_.-])*(?:password|passwd|passphrase|pwd|secret|token|api[_-]?key|apikey|access[_-]?key|secret[_-]?key|private[_-]?key)";
    let p = |re: String, groups| Pattern {
        re: Regex::new(&re).expect("a credential pattern compiles"),
        groups,
    };
    vec![
        p(
            r"(?is)-----BEGIN[ A-Z0-9]*PRIVATE KEY(?: BLOCK)?-----.*?(?:-----END[ A-Z0-9]*PRIVATE KEY(?: BLOCK)?-----|\z)".into(),
            &[],
        ),
        p(
            format!(
                r"{case}\b(?:(?:AKIA|ASIA|ABIA|ACCA)[0-9A-Z]{{16,}}|gh[pousr]_[A-Za-z0-9]{{36,}}|github_pat_[A-Za-z0-9_]{{22,}}|glpat-[A-Za-z0-9_-]{{20,}}|xox[abposr]-[A-Za-z0-9-]{{10,}}|sk-[A-Za-z0-9_-]{{20,}}|[sr]k_(?:live|test)_[A-Za-z0-9]{{16,}}|AIza[0-9A-Za-z_-]{{35,}}|npm_[A-Za-z0-9]{{36,}}|hf_[A-Za-z0-9]{{30,}}|eyJ[A-Za-z0-9_-]{{10,}}\.eyJ[A-Za-z0-9_-]{{10,}}\.[A-Za-z0-9_-]{{10,}})"
            ),
            &[],
        ),
        p(
            r"(?i)\bbearer[ \t]+(?P<token>[a-z0-9._~+/-]{20,}=*)".into(),
            &["token"],
        ),
        p(
            r"(?i)\b[a-z][a-z0-9+.-]*://[^\s:/@]*:(?P<password>[^\s/]+)@".into(),
            &["password"],
        ),
        // A bare value runs over a marker an earlier pattern left in it.
        p(
            format!(
                r#"(?i)\b{names}["'*]*[ \t]*(?::=|=>|[:=])\**[ \t]*(?:"(?P<double>[^"\r\n]+)"|'(?P<single>[^'\r\n]+)'|`(?P<tick>[^`\r\n]+)`|(?P<bare>(?:{marker}|[^\s"'`,;])+))"#
            ),
            &["double", "single", "tick", "bare"],
        ),
    ]
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| patterns(false));
static FOLDED: LazyLock<Vec<Pattern>> = LazyLock::new(|| patterns(true));

/// `text` with every likely credential replaced by [`MARKER`], and how many were. A
/// credential that already holds a marker was counted when it was made, and is not
/// counted again.
pub fn mask(text: &str) -> (String, usize) {
    mask_with(&PATTERNS, text)
}

/// The patterns are applied until the text stops changing: a marker can open a word
/// boundary a key behind it needed (`AKIA…ghp_…`). Each change replaces text that is not
/// the marker, or several markers by one, so the loop ends.
fn mask_with(patterns: &[Pattern], text: &str) -> (String, usize) {
    let mut text = text.to_owned();
    let mut found = 0;
    loop {
        let (next, n) = pass(patterns, &text);
        found += n;
        if next == text {
            return (text, found);
        }
        text = next;
    }
}

fn pass(patterns: &[Pattern], text: &str) -> (String, usize) {
    let mut text = text.to_owned();
    let mut found = 0;
    for pattern in patterns {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for caps in pattern.re.captures_iter(&text) {
            let m = if pattern.groups.is_empty() {
                caps.get(0)
            } else {
                pattern.groups.iter().find_map(|g| caps.name(g))
            };
            let Some(m) = m else { continue };
            out.push_str(&text[last..m.start()]);
            out.push_str(MARKER);
            if !m.as_str().contains(MARKER) {
                found += 1;
            }
            last = m.end();
        }
        if last > 0 {
            out.push_str(&text[last..]);
            text = out;
        }
    }
    (text, found)
}

/// Mask the credentials in every text field of a record, and in its content key when any
/// were found, so its identity is the hash of the masked key. Sets [`FIELD`] to how many
/// were masked. Returns that count; a record with none is left as it is.
pub fn mask_record(e: &mut Event) -> usize {
    let mut found = 0;
    for (name, value) in &mut e.fields {
        if BOOKKEEPING.contains(&name.as_str()) {
            continue;
        }
        if let Value::Text(text) = value {
            let (masked, n) = mask(text);
            if n > 0 {
                *text = masked;
                found += n;
            }
        }
    }
    if found > 0 {
        if let Some(key) = &mut e.content_key {
            *key = mask_key(key);
        }
        e.fields.insert(FIELD.into(), Value::Number(found as f64));
    }
    found
}

/// A content key is a JSON array of parts (section 10): mask each part's text and write
/// the array again. A key that is not one is masked as text.
fn mask_key(key: &str) -> String {
    fn parts(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::String(s) => *s = mask_with(&FOLDED, s).0,
            serde_json::Value::Array(xs) => xs.iter_mut().for_each(parts),
            _ => {}
        }
    }
    match serde_json::from_str::<serde_json::Value>(key) {
        Ok(mut v @ serde_json::Value::Array(_)) => {
            parts(&mut v);
            v.to_string()
        }
        _ => mask_with(&FOLDED, key).0,
    }
}

/// Mask the credentials in records stored before ingest masked them. Each live record is
/// masked as ingest masks a new one ([`mask_record`]), newest first, so of records that
/// mask to the same content key the newest keeps it; [`FIELD`] adds what was found to
/// what was counted before. The store rewrites each in place, in every copy of its text
/// and in the `snapshots` given ([`Db::mask`]). A record with nothing to mask is left as
/// it is, so running this again changes nothing.
pub fn mask_stored(db: &Db, snapshots: &[PathBuf]) -> Result<Masked> {
    // The fields as stored: a read through the store shows evidence retention
    // redirected, which is not the record's own provenance.
    let rows: Vec<(String, String, Option<String>)> = db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT id, fields, content_key FROM observed WHERE erased = 0 ORDER BY seq DESC",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect()
    })?;
    let mut masked = Vec::new();
    for (id, fields, content_key) in rows {
        let fields: BTreeMap<String, Value> = serde_json::from_str(&fields)
            .map_err(|e| IngestError::Store(format!("record {id}: {e}")))?;
        let mut e = Event::draft("", Time::EARLIEST, Vec::new(), fields);
        e.id = EventId::new(id);
        e.content_key = content_key;
        let before = e.number(FIELD).unwrap_or(0.0);
        let found = mask_record(&mut e);
        if found > 0 {
            e.fields
                .insert(FIELD.into(), Value::Number(before + found as f64));
            masked.push(e);
        }
    }
    Ok(db.mask(&masked, snapshots)?)
}

/// The name [`mask_stored`] is kept under once it has run on a folder. A change to what
/// is taken for a credential takes a new name, so folders are masked again with it.
const PASS: &str = "credentials masked in stored records and their copies (#147)";

/// What [`mask_stored_once`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    pub records: Masked,
    /// Snapshots left as they were, and why. Each may still hold a credential, until the
    /// daily snapshot drops it as the oldest.
    pub left: Vec<(PathBuf, String)>,
}

/// [`mask_stored`], then `copies`, once per data folder: the server runs it at start,
/// before it serves. `copies` masks the text other packages copied from records, in the
/// snapshots and with the masker it is given. What was done, or `None` when it had run
/// already. One that stops part way runs again from the start. A snapshot that cannot be
/// rewritten does not stop it: the server must start beside a damaged one.
pub fn mask_stored_once(
    db: &Db,
    now: Time,
    copies: impl FnOnce(&[PathBuf], &dyn Fn(&str) -> String) -> std::result::Result<(), String>,
) -> Result<Option<Pass>> {
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS ingest_passes (
                name TEXT PRIMARY KEY,
                done_at INTEGER NOT NULL
            ) STRICT;",
        )
    })?;
    let done: Option<i64> = db.read_sql(|c| {
        c.query_row(
            "SELECT done_at FROM ingest_passes WHERE name = ?1",
            [PASS],
            |r| r.get(0),
        )
        .optional()
    })?;
    if done.is_some() {
        return Ok(None);
    }
    let snapshots = db.check_snapshots()?;
    let records = mask_stored(db, &snapshots.sound)?;
    copies(&snapshots.sound, &|text| mask(text).0).map_err(IngestError::Store)?;
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO ingest_passes (name, done_at) VALUES (?1, ?2)",
            params![PASS, now.0],
        )
    })?;
    Ok(Some(Pass {
        records,
        left: snapshots.unusable,
    }))
}
