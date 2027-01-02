// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R9a (`contracts/ledger-observer.md` §11.12): what the ledger says of the reclaiming of
//! a run's records, its rows of `ledger_reclaimed_runs`, for the readers that show a run. They tell a
//! step, or what one recognized, that was taken out because its look-back is over from one that was
//! never recorded.
//!
//! - **The format first.** A ledger of format 2 has no such table: only the format's number is read of
//!   it, and nothing is said of any run.
//! - **A row that does not read** (a word or a number no build writes) is `ledger_reclaimed_run_unreadable`
//!   in the run's own answer, beside the rows that read; a table that cannot be read at all is the
//!   failure's own code there. Neither is taken for "nothing was reclaimed", and neither fails the read
//!   the run is shown by.
//! - It only reads, by the table's key, one seek a run.

use super::point_read::reading;
use super::{RECLAIMED_FORMAT_VERSION, SqlRow, decode, format_version, read_rows_bound, views};
use crate::codes::LedgerCode;
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::{Code, CodeStr, IoKind};
use actingcommand_contract::{ReclaimedRecords, ReclaimedRun, RunId, RunReclaimed};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, types::Value as SqlValue};
use serde::de::DeserializeOwned;

// A run's rows, one for each class; the gate holds it to a seek of the table's key.
pub(super) const OF_RUN: &str =
    "SELECT class,state,records,at_unix_ms FROM ledger_reclaimed_runs WHERE run_id=?1";

/// Whether the ledger `connection` reads has the table: its format's number alone is read.
pub(super) fn kept(connection: &Connection) -> GlobalLedgerResult<bool> {
    Ok(format_version(connection)? == RECLAIMED_FORMAT_VERSION)
}

/// What a ledger that has the table ([`kept`]) says of the run `run` (its canonical text), `None` when
/// it says nothing. Only a statement that was interrupted is an error: it is the caller's read that
/// was stopped, and the caller's to answer.
pub(super) fn of_run(
    connection: &Connection,
    run: &str,
) -> GlobalLedgerResult<Option<RunReclaimed>> {
    let key = [SqlValue::Text(run.to_owned())];
    let rows = match read_rows_bound(connection, OF_RUN, &key, None, &mut 0, false) {
        Ok(rows) => rows,
        Err(error) if error.write_failure == Some(IoKind::Interrupted) => return Err(error),
        Err(error) => return Ok(Some(RunReclaimed::unread(code_of(&error)))),
    };
    let mut classes: Vec<ReclaimedRecords> = Vec::new();
    let mut unread_code = None;
    for row in rows {
        match records_of(row) {
            Some(read) if classes.iter().all(|known| known.class != read.class) => {
                classes.push(read);
            }
            _ => unread_code = Some(unreadable()),
        }
    }
    classes.sort_unstable_by_key(|read| read.class);
    Ok(
        (!classes.is_empty() || unread_code.is_some()).then_some(RunReclaimed {
            classes,
            unread_code,
        }),
    )
}

/// What the ledger says of each of `runs` that it says something of, in their order, read in one
/// snapshot on a connection of its own (`GlobalLedger::reclaimed_runs`, and without a writer
/// `GlobalLedger::reclaimed_runs_offline`).
pub(in crate::global) fn of_runs(
    database: &RuntimeDatabase,
    runs: &[RunId],
) -> GlobalLedgerResult<Vec<ReclaimedRun>> {
    reading(database, |connection| {
        if !kept(connection)? {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for run_id in runs {
            if let Some(reclaimed) = of_run(connection, &views::key(run_id)?)? {
                found.push(ReclaimedRun {
                    run_id: *run_id,
                    reclaimed,
                });
            }
        }
        Ok(found)
    })
}

/// A row as it says, `None` for one that does not read: its class and its state are words, its count is
/// a plain number, its time `ordered-u64-v1`.
fn records_of(row: SqlRow) -> Option<ReclaimedRecords> {
    let Ok(
        [
            SqlValue::Text(class),
            SqlValue::Text(state),
            SqlValue::Integer(records),
            SqlValue::Integer(at_unix_ms),
        ],
    ) = <[SqlValue; 4]>::try_from(row)
    else {
        return None;
    };
    Some(ReclaimedRecords {
        class: word(class)?,
        state: word(state)?,
        records: u64::try_from(records).ok()?,
        at_unix_ms: decode(at_unix_ms),
    })
}

/// The member of a closed list that `text` names.
fn word<T: DeserializeOwned>(text: String) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(text)).ok()
}

fn unreadable() -> CodeStr {
    LedgerCode::LedgerReclaimedRunUnreadable.code().into()
}

/// The code of a read that failed.
fn code_of(error: &GlobalLedgerError) -> CodeStr {
    Code::relayed(error.code()).map_or_else(unreadable, CodeStr::from)
}
