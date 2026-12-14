//! `rehearsal add <file>` (sentence 9): one file read through an importer of package 1.2
//! and stored as one sync of its source. The file is kept by hash for an unrestricted
//! source. For a restricted one each permitted record has its own blob (7, 10). A session
//! log is not kept at all: it holds tool calls and their output, which are never imported
//! (issue 135).
//!
//! A file handed in for a source not yet added adds it, reading everyone in the file:
//! you chose the file. Its scope can then be narrowed with `rehearsal scope`.

use std::path::PathBuf;

use kernel::nouns::{SourceId, Time};
use privacy::{Book, Route};
use sources::files::{FileSource, Format, Options, Receipt};
use store::Db;

use crate::commit::Counts;
use crate::job::{self, Claim};
use crate::stage::Raw;
use crate::{Hooks, Ingest, IngestError, Result};

/// One file to add.
#[derive(Clone, Debug, PartialEq)]
pub struct AddFile {
    pub path: PathBuf,
    pub format: Format,
    pub options: Options,
    pub source: SourceId,
}

/// What adding a file did.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub receipt: Receipt,
    pub counts: Counts,
    /// Whether the source was added for this file.
    pub source_added: bool,
    /// Whether an uploader may retain a separate copy of the original.
    pub may_keep_archive: bool,
}

/// Read a file and store its records. A file that cannot be read stores nothing, and
/// the error carries the receipt's account of what was not read.
pub fn add_file(db: &Db, add: &AddFile, hooks: &dyn Hooks, now: Time) -> Result<Added> {
    let ingest = Ingest::open(db)?;
    let book = Book::open(db)?;
    let scope = book.get(&add.source)?;
    if let Some(scope) = &scope {
        scope
            .may_read(Route::Direct)
            .map_err(IngestError::Refused)?;
    }
    let reader = FileSource::new(add.source.clone(), &add.path, add.format.clone(), now)
        .with_options(add.options.clone());
    let receipt = reader
        .import()
        .map_err(|receipt| IngestError::Invalid(receipt.to_string()))?
        .receipt;
    // FileSource rechecks the file on each page. Stage the already parsed
    // archive as one page, including when resuming from a saved cursor.
    let reader = reader.with_page_size(receipt.read);
    let source_added = scope.is_none() && book.add_export(&add.source, now)?;
    let lease = match job::claim(db, &add.source, now)? {
        Claim::Taken(lease) => lease,
        Claim::Busy => {
            return Err(IngestError::Refused(format!(
                "a sync of {} is running; add the file again when it ends",
                add.source
            )));
        }
    };
    let result = (|| {
        // A file you add is staged whole, from its first record, wherever an earlier
        // read of the same file stopped: what is already held then counts as unchanged
        // instead of going unmentioned. The watermark is kept.
        let mut cursor = ingest.cursor(&add.source)?;
        cursor.position.clear();
        let mut part = ingest.read_page(&add.source, &reader, &cursor, now)?;
        let expected = format!("blob://{}", receipt.sha256);
        for s in &mut part.staged {
            if !add.format.keeps_original() {
                continue;
            }
            if s.record
                .fields
                .get("raw_ref")
                .and_then(kernel::nouns::Value::as_text)
                != Some(expected.as_str())
            {
                return Err(IngestError::Invalid(
                    "the file changed during import".into(),
                ));
            }
            s.raw = Raw::File {
                path: add.path.clone(),
                hash: receipt.sha256.clone(),
            };
        }
        ingest.derive(&mut part, hooks, now);
        let batch = ingest.batch(vec![part])?;
        let committed = ingest.commit(&batch, hooks, now)?;
        Ok((
            committed,
            batch.may_keep_archive && add.format.keeps_original(),
        ))
    })();
    job::finish(
        db,
        lease,
        result.as_ref().map(|_| ()).map_err(ToString::to_string),
        now,
    )?;
    let (committed, may_keep_archive) = result?;
    Ok(Added {
        receipt,
        counts: committed
            .counts
            .get(&add.source)
            .copied()
            .unwrap_or_default(),
        source_added,
        may_keep_archive,
    })
}
