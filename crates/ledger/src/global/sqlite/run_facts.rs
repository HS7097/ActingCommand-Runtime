// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #468 S1 (`contracts/ledger-observer.md` §11.9): the run index `ledger_run_facts`, the
//! records that tell a contained run's history by key, so that a later read finds a policy task's
//! or a package's runs without reading every run of a window.
//!
//! - **The rows.** [`run_fact`] is a pure function of a record: at most one row, naming the run and
//!   the instance its links name, a kind, a key and a code.
//!   - `policy.dispatch_intent` linked to a run and an instance: `dispatch`, the key its policy
//!     task id;
//!   - a run's main admission (the semantic `package_admitted`, `task.requested`): `admitted`, the
//!     key its `package_label`;
//!   - a run's terminal (the semantic `terminal_committed`, `task.completed`, `task.failed` or
//!     `task.cancelled`): `completed`, `failed` or `cancelled`, the code its outcome's code (the
//!     run status's `failure_code`), none for a run that succeeded.
//!
//!   A task record gives its row only as a run listing lists it: a semantic fact that links an
//!   instance and its run's whole identity (request, correlation, task, run). A record of no
//!   instance (a Lab debug run's), a task record that is no semantic fact and a dispatch intent
//!   without a run link give none, and neither do the entry layers (the preflight, the way home,
//!   the interrupts).
//! - **Written** by the writer in the transaction of the record's batch, right after the frame
//!   index (the append, the synthetic appender, the segment import), so no producer changes and a
//!   future producer is covered by construction.
//! - **The extent.** `ledger_run_facts_extent` holds the sequences `from_sequence..=
//!   through_sequence` whose records' rows are all written; a row outside it is never trusted. A
//!   batch writes its rows and moves `through_sequence` to its last sequence, under a savepoint of
//!   its own, only when the extent ends right before the batch. Otherwise, or when a statement of
//!   the index fails, the savepoint takes the batch's rows back, the extent stays and the batch
//!   commits as always: the appender gets no error, no run fails and nothing is held.
//! - **At the writer open** the tables a root lacks are created. An extent that is missing on an
//!   existing table, untrusted (past the head, malformed) or behind the head is reset to
//!   `head + 1..=head`, and every row goes. Nothing is filled back here: the backfill reads far
//!   more records than the frame index's, and the open's deadline also bounds the steps after it,
//!   so a later slice fills it in the background. The open never fails for the index; what it
//!   reset is one line of actingd ([`LedgerRunFactsReset`]).
//!
//! Nothing reads the rows yet. No name starts with `ledger_view_`, and the table count stays at the
//! four ledger tables, so an older build opens, writes and scrubs the database unchanged.

use super::super::retention::LedgerRunFactsReset;
use super::{
    decode, encode, failure, increment_sequence, optional_text, read_rows_bound, sql_error, views,
};
use crate::PersistedEvent;
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::LedgerEventRead;
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::{CodeStr, Location};
use actingcommand_contract::{
    EventPayload, PolicyPayload, TaskOutcome, TaskPayload, TaskRunIdentity, TaskSemanticFact,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior, params_from_iter, types::Value as SqlValue};
use std::path::Path;

/// The tables and their indexes, as `schema.sql` declares them for a new root; the writer open of
/// an older root creates them (`IF NOT EXISTS`).
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS ledger_run_facts (sequence INTEGER PRIMARY KEY, run_id TEXT NOT NULL, instance_id TEXT NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('dispatch', 'admitted', 'completed', 'failed', 'cancelled')), key TEXT, code TEXT, timestamp_unix_ms INTEGER NOT NULL) STRICT; CREATE INDEX IF NOT EXISTS ledger_run_facts_run ON ledger_run_facts(run_id, sequence); CREATE INDEX IF NOT EXISTS ledger_run_facts_instance ON ledger_run_facts(instance_id, sequence); CREATE INDEX IF NOT EXISTS ledger_run_facts_key ON ledger_run_facts(kind, key, sequence); CREATE TABLE IF NOT EXISTS ledger_run_facts_extent (singleton INTEGER PRIMARY KEY CHECK (singleton = 1), from_sequence INTEGER NOT NULL, through_sequence INTEGER NOT NULL) STRICT;";

// Kinds.
const DISPATCH: &str = "dispatch";
const ADMITTED: &str = "admitted";
const COMPLETED: &str = "completed";
const FAILED: &str = "failed";
const CANCELLED: &str = "cancelled";

// The statements; each is held to the plan rule (`plan_check`) by the gate.
const INSERT_FACT: &str = "INSERT INTO ledger_run_facts (sequence,run_id,instance_id,kind,key,code,timestamp_unix_ms) VALUES (?1,?2,?3,?4,?5,?6,?7)";
const READ_EXTENT: &str =
    "SELECT from_sequence,through_sequence FROM ledger_run_facts_extent WHERE singleton=1";
const MOVE_EXTENT: &str = "UPDATE ledger_run_facts_extent SET through_sequence=?1 WHERE singleton=1 AND through_sequence=?2";
const INSERT_EXTENT: &str = "INSERT INTO ledger_run_facts_extent (singleton,from_sequence,through_sequence) VALUES (1,?1,?2)";
const DELETE_EXTENT: &str = "DELETE FROM ledger_run_facts_extent WHERE singleton=1";
// The reset's: no WHERE, so SQLite clears the table's pages instead of deleting row by row.
const DELETE_ALL: &str = "DELETE FROM ledger_run_facts";
const DELETE_BELOW: &str = "DELETE FROM ledger_run_facts WHERE sequence<?1";
const DELETE_ABOVE: &str = "DELETE FROM ledger_run_facts WHERE sequence>?1";
const EXTENT_TABLE: &str =
    "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='ledger_run_facts_extent'";

/// Tests: every statement of the index, for the plan check.
#[cfg(test)]
pub(super) const STATEMENTS: [&str; 9] = [
    INSERT_FACT,
    READ_EXTENT,
    MOVE_EXTENT,
    INSERT_EXTENT,
    DELETE_EXTENT,
    DELETE_ALL,
    DELETE_BELOW,
    DELETE_ABOVE,
    EXTENT_TABLE,
];

/// One row of `ledger_run_facts` without its sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunFactRow {
    /// The canonical texts of the run and the instance the record links.
    pub(super) run_id: String,
    pub(super) instance_id: String,
    /// `dispatch`, `admitted`, `completed`, `failed` or `cancelled`.
    pub(super) kind: &'static str,
    /// A dispatch intent's policy task id, an admission's `package_label`; none for a terminal.
    pub(super) key: Option<String>,
    /// A terminal's outcome code; none otherwise, and for a run that succeeded. It becomes text
    /// only in the statement that writes the row.
    pub(super) code: Option<CodeStr>,
    /// The record's own time: for showing and narrowing only, never what drives a statement.
    pub(super) timestamp_unix_ms: u64,
}

/// The row of `event`, if it gives one (see the module's list). A record gives at most one; it
/// never panics, and an identifier that has no canonical text is an error the caller handles.
pub(super) fn run_fact<E: LedgerEventRead>(event: &E) -> GlobalLedgerResult<Option<RunFactRow>> {
    let payload = event.payload();
    let links = event.links();
    let (kind, key, code) = match payload {
        EventPayload::Policy(PolicyPayload::DispatchIntent(intent)) => {
            (DISPATCH, Some(intent.task_id().to_owned()), None)
        }
        EventPayload::Task(TaskPayload::Semantic(semantic)) => {
            // As a run listing lists a fact: a semantic fact of an instance and of its run's whole
            // identity.
            if TaskRunIdentity::from_semantic_event(payload, links).is_none() {
                return Ok(None);
            }
            match semantic.fact() {
                TaskSemanticFact::PackageAdmitted { package_label, .. } => {
                    (ADMITTED, Some(package_label.clone()), None)
                }
                TaskSemanticFact::TerminalCommitted {
                    task_result,
                    outcome,
                    ..
                } => (
                    match task_result {
                        TaskOutcome::Success => COMPLETED,
                        TaskOutcome::Failure => FAILED,
                        TaskOutcome::Cancelled => CANCELLED,
                    },
                    None,
                    outcome.as_ref().map(|outcome| outcome.code().clone()),
                ),
                _ => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    let (Some(run), Some(instance)) = (links.run_id(), links.instance_id()) else {
        return Ok(None);
    };
    Ok(Some(RunFactRow {
        run_id: views::key(run)?,
        instance_id: views::key(instance)?,
        kind,
        key,
        code,
        timestamp_unix_ms: event.timestamp_unix_ms(),
    }))
}

/// `ledger_index_mismatch` of `operation`, with `key=value` tokens naming the table and where.
fn mismatch(operation: Location, detail: String) -> GlobalLedgerError {
    failure(LedgerCode::LedgerIndexMismatch.code(), operation).with_detail(detail)
}

fn integer(value: u64) -> SqlValue {
    SqlValue::Integer(encode(value))
}

/// The row of one record, in its batch's transaction.
fn insert_fact(
    connection: &Connection,
    sequence: u64,
    fact: &RunFactRow,
) -> GlobalLedgerResult<()> {
    let operation = LedgerLocation::WriteLedgerRunFacts.location();
    let mut statement = connection
        .prepare_cached(INSERT_FACT)
        .map_err(|error| sql_error(error, operation))?;
    let changed = statement
        .execute(params_from_iter([
            integer(sequence),
            SqlValue::Text(fact.run_id.clone()),
            SqlValue::Text(fact.instance_id.clone()),
            SqlValue::Text(fact.kind.to_owned()),
            optional_text(fact.key.as_deref()),
            optional_text(fact.code.as_ref().map(CodeStr::as_str)),
            integer(fact.timestamp_unix_ms),
        ]))
        .map_err(|error| sql_error(error, operation))?;
    if changed != 1 {
        return Err(failure(
            LedgerCode::LedgerInsertIncomplete.code(),
            operation,
        ));
    }
    Ok(())
}

/// The row of `event`, if any, in the caller's transaction (the segment import writes its records
/// one by one).
pub(super) fn write_record(
    connection: &Connection,
    event: &PersistedEvent,
) -> GlobalLedgerResult<()> {
    match run_fact(event)? {
        Some(fact) => insert_fact(connection, event.sequence(), &fact),
        None => Ok(()),
    }
}

/// The extent row of a new root (`from..=through`), in its creating transaction.
pub(super) fn insert_extent(
    connection: &Connection,
    from: u64,
    through: u64,
) -> GlobalLedgerResult<()> {
    let operation = LedgerLocation::WriteLedgerRunFacts.location();
    let changed = connection
        .execute(
            INSERT_EXTENT,
            params_from_iter([integer(from), integer(through)]),
        )
        .map_err(|error| sql_error(error, operation))?;
    if changed != 1 {
        return Err(failure(
            LedgerCode::LedgerInsertIncomplete.code(),
            operation,
        ));
    }
    Ok(())
}

/// The rows of a batch (consecutive records) in its transaction, and the extent moved from the
/// sequence before the batch to its last, when the extent ends right before the batch. Otherwise,
/// or when a statement of the index or the row of a record fails, the batch's rows are not written
/// (the savepoint takes back what was written), the extent stays and the batch goes on; this slice
/// fills no gap (the next writer open resets the extent). Only a savepoint that cannot be taken
/// back (the batch's own transaction is gone, as on a full disk) returns its error, which the
/// batch's commit would meet anyway.
pub(super) fn write_batch(
    database: &RuntimeDatabase,
    connection: &Connection,
    events: &[PersistedEvent],
) -> GlobalLedgerResult<()> {
    let (Some(first), Some(last)) = (events.first(), events.last()) else {
        return Ok(());
    };
    if skipped(database.root()) {
        return Ok(());
    }
    let before = first.sequence().saturating_sub(1);
    // The extent must end right before the batch; any other state of the index leaves it be.
    if !matches!(read_extent(connection), Ok(Some((_, through))) if through == before) {
        return Ok(());
    }
    let operation = LedgerLocation::WriteLedgerRunFacts.location();
    if connection
        .execute_batch("SAVEPOINT ledger_run_facts")
        .is_err()
    {
        return Ok(());
    }
    let written = (|| -> GlobalLedgerResult<()> {
        for event in events {
            write_record(connection, event)?;
        }
        let changed = connection
            .execute(
                MOVE_EXTENT,
                params_from_iter([integer(last.sequence()), integer(before)]),
            )
            .map_err(|error| sql_error(error, operation))?;
        if changed != 1 {
            return Err(mismatch(
                operation,
                format!("table=ledger_run_facts_extent through_sequence={before}"),
            ));
        }
        Ok(())
    })();
    let closed = if written.is_ok() {
        "RELEASE ledger_run_facts"
    } else {
        "ROLLBACK TO ledger_run_facts; RELEASE ledger_run_facts"
    };
    connection
        .execute_batch(closed)
        .map_err(|error| sql_error(error, operation))
}

/// The extent row, when there is one (`from_sequence`, `through_sequence`).
pub(super) fn read_extent(connection: &Connection) -> GlobalLedgerResult<Option<(u64, u64)>> {
    let malformed = || {
        mismatch(
            LedgerLocation::VerifyLedgerRunFacts.location(),
            "table=ledger_run_facts_extent".to_owned(),
        )
    };
    let rows = read_rows_bound(connection, READ_EXTENT, &[], None, &mut 0, false)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => match row.as_slice() {
            [SqlValue::Integer(from), SqlValue::Integer(through)] => {
                Ok(Some((decode(*from), decode(*through))))
            }
            _ => Err(malformed()),
        },
        _ => Err(malformed()),
    }
}

/// An extent is `1 <= from <= through + 1` and ends at or before the head.
fn extent_fits((from, through): (u64, u64), head: u64) -> bool {
    from != 0 && through <= head && from <= through.saturating_add(1)
}

/// The writer open's step (§11.9), after the views and indexes exist and before any record is
/// appended; `head` is the head the open verified. It never fails: it returns what it reset, or
/// the failure that stopped it, for actingd's one line ([`LedgerRunFactsReset`]).
///
/// It creates the tables a root lacks. An extent that ends at the head is kept, and only rows
/// outside it are removed. Any other extent (behind the head, past it, malformed, or missing on a
/// table that exists) is reset to `head + 1..=head` and every row goes; so is a table this open
/// created, without a line. Nothing is filled back. A failure leaves the index as it was: a batch
/// writes its rows only after an extent that ends right before it.
pub(super) fn complete(database: &RuntimeDatabase, head: u64) -> Option<LedgerRunFactsReset> {
    let mut found = None;
    match open_index(database, head, &mut found) {
        Ok(()) => found,
        Err(error) => Some(LedgerRunFactsReset {
            stage: LedgerLocation::BuildLedgerRunFacts,
            sequence: None,
            head,
            cause: Some((error.code(), error.operation())),
        }),
    }
}

/// [`complete`]'s work: `found` gets what was reset.
fn open_index(
    database: &RuntimeDatabase,
    head: u64,
    found: &mut Option<LedgerRunFactsReset>,
) -> GlobalLedgerResult<()> {
    let operation = LedgerLocation::BuildLedgerRunFacts.location();
    let mut connection = database.connection(operation)?;
    let existed: i64 = connection
        .query_row(EXTENT_TABLE, [], |row| row.get(0))
        .map_err(|error| sql_error(error, operation))?;
    connection
        .execute_batch(SCHEMA)
        .map_err(|error| sql_error(error, operation))?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, operation))?;
    match settle_extent(&transaction, head, existed != 0, found) {
        Ok(()) => transaction
            .commit()
            .map_err(|error| sql_error(error, operation)),
        Err(error) => Err(error.with_close_result(
            transaction
                .rollback()
                .map_err(|error| sql_error(error, operation)),
        )),
    }
}

/// The extent kept or reset, and the rows outside it removed, in the open's transaction.
fn settle_extent(
    connection: &Connection,
    head: u64,
    existed: bool,
    found: &mut Option<LedgerRunFactsReset>,
) -> GlobalLedgerResult<()> {
    let operation = LedgerLocation::BuildLedgerRunFacts.location();
    let (from, through) = match read_extent(connection) {
        Ok(Some(extent)) if extent_fits(extent, head) && extent.1 == head => extent,
        stored => {
            // Behind the head (records an older build appended, or batches whose index failed),
            // untrusted (past the head, malformed) or missing on a table that exists: the rows
            // go, and the index starts after the head. A table this open created starts so too,
            // without a line.
            let stage = match &stored {
                Ok(Some(extent)) if extent_fits(*extent, head) => {
                    Some(LedgerLocation::WriteLedgerRunFacts)
                }
                Ok(None) if !existed => None,
                _ => Some(LedgerLocation::VerifyLedgerRunFacts),
            };
            if let Some(stage) = stage {
                *found = Some(LedgerRunFactsReset {
                    stage,
                    sequence: match &stored {
                        Ok(Some((_, through))) => Some(*through),
                        _ => None,
                    },
                    head,
                    cause: None,
                });
            }
            // Every row at once, as the frame index's reset: a delete with no WHERE is SQLite's
            // truncation, where a range would remove each row and its index entries one by one.
            for sql in [DELETE_ALL, DELETE_EXTENT] {
                connection
                    .execute(sql, [])
                    .map_err(|error| sql_error(error, operation))?;
            }
            let top = increment_sequence(head)?;
            insert_extent(connection, top, head)?;
            (top, head)
        }
    };
    // Rows outside the extent are never trusted; each statement is one range of the table's key.
    for (sql, bound) in [(DELETE_BELOW, from), (DELETE_ABOVE, through)] {
        connection
            .execute(sql, params_from_iter([integer(bound)]))
            .map_err(|error| sql_error(error, operation))?;
    }
    Ok(())
}

/// Tests: the roots whose writers write no run index, as an older build's writer does.
#[cfg(test)]
fn skipping_roots() -> &'static std::sync::Mutex<Vec<std::path::PathBuf>> {
    static ROOTS: std::sync::OnceLock<std::sync::Mutex<Vec<std::path::PathBuf>>> =
        std::sync::OnceLock::new();
    ROOTS.get_or_init(Default::default)
}

#[cfg(test)]
fn skipped(root: &Path) -> bool {
    skipping_roots()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|skipping| skipping == root)
}

#[cfg(not(test))]
fn skipped(_root: &Path) -> bool {
    false
}

/// Tests: while armed for a state root, every batch the writer (or the synthetic appender) commits
/// there writes no run index row and leaves the extent where it is, as an older build does.
#[cfg(test)]
pub(crate) struct LedgerRunFactsSkipGate {
    root: std::path::PathBuf,
}

#[cfg(test)]
impl LedgerRunFactsSkipGate {
    /// Arms the gate for `state_root`, an existing directory.
    pub(crate) fn arm(state_root: &Path) -> std::io::Result<Self> {
        let root = state_root.canonicalize()?;
        skipping_roots()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(root.clone());
        Ok(Self { root })
    }
}

#[cfg(test)]
impl Drop for LedgerRunFactsSkipGate {
    fn drop(&mut self) {
        let mut roots = skipping_roots()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(position) = roots.iter().position(|root| *root == self.root) {
            roots.remove(position);
        }
    }
}
