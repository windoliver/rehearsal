//! Keep both logs from one record of a sync to the next, so neither is read again for
//! each. Anything written that this sync did not write reads them again.

use std::cell::RefCell;

use kernel::api::{Cursor, Row};
use kernel::nouns::Time;
use scoring::Logs;
use scoring::observe::Handles;
use store::Db;

/// Compare log positions even within the same recorded second. Erasure is the
/// one in-place change: a connection-local counter catches it on the server's
/// connection, and SQLite's data_version changes for other connections.
#[derive(Clone, Copy, PartialEq)]
struct Heads {
    observed: i64,
    cursors: i64,
    ledger: i64,
    erasures: i64,
    data_version: i64,
}

impl Heads {
    fn read(db: &Db, first: bool) -> Result<Self, String> {
        db.read_sql(|c| {
            if first {
                c.execute_batch(
                    "CREATE TEMP TABLE IF NOT EXISTS settlement_changes AS SELECT 0 AS erasures;
                     CREATE TEMP TRIGGER IF NOT EXISTS settlement_observed AFTER UPDATE ON main.observed
                     BEGIN UPDATE settlement_changes SET erasures = erasures + 1; END;
                     CREATE TEMP TRIGGER IF NOT EXISTS settlement_forecasts AFTER UPDATE ON main.forecasts
                     BEGIN UPDATE settlement_changes SET erasures = erasures + 1; END;",
                )?;
            }
            c.query_row(
                "SELECT coalesce((SELECT max(seq) FROM observed), 0),
                        coalesce((SELECT max(seq) FROM cursors), 0),
                        coalesce((SELECT max(s) FROM (SELECT max(seq) s FROM forecasts
                         UNION ALL SELECT max(seq) FROM resolutions
                         UNION ALL SELECT max(seq) FROM corrections
                         UNION ALL SELECT max(seq) FROM scores)), 0),
                        erasures, data_version FROM temp.settlement_changes, pragma_data_version",
                [],
                |row| Ok(Self {
                    observed: row.get(0)?,
                    cursors: row.get(1)?,
                    ledger: row.get(2)?,
                    erasures: row.get(3)?,
                    data_version: row.get(4)?,
                }),
            )
        })
        .map_err(|e| e.0)
    }
}

/// Both logs, and the log positions they were kept up to.
pub(super) struct Checkpoint {
    heads: Heads,
    pub(super) logs: RefCell<Logs>,
}

impl Checkpoint {
    /// The logs now that `rows` and `cursor` were stored: the ones kept, when nothing else
    /// was written since, or both read again.
    pub(super) fn after<'l>(
        last: &'l mut Option<Self>,
        db: &Db,
        now: Time,
        handles: &Handles,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<&'l mut Self, String> {
        // Read before the logs: a concurrent append the logs include but these do not
        // only makes the next step read them again.
        let heads = Heads::read(db, last.is_none())?;
        let kept = last.take().filter(|kept| {
            let expected = Heads {
                observed: kept.heads.observed + rows.len() as i64,
                cursors: kept.heads.cursors + i64::from(cursor.is_some()),
                ..kept.heads
            };
            heads == expected && kept.logs.borrow().now() == now
        });
        Ok(last.insert(match kept {
            Some(Self { logs, .. }) => {
                logs.borrow_mut()
                    .stored(rows.iter().cloned(), cursor, handles);
                Self { heads, logs }
            }
            None => Self {
                heads,
                logs: RefCell::new(Logs::read(db, now, handles).map_err(|e| e.to_string())?),
            },
        }))
    }

    /// This sync appended `rows` to the ledger. Reading the position again here could
    /// accidentally include a concurrent append that the logs did not see.
    pub(super) fn wrote(&mut self, rows: usize) {
        self.heads.ledger += rows as i64;
    }
}
