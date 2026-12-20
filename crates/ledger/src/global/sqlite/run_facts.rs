// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #468 S1 (`contracts/ledger-observer.md` §11.9): the run index `ledger_run_facts`, the
//! records that tell a contained run's history by key, so that a later read finds a policy task's
//! or a package's runs without reading every run of a window.
//!
//! - **The rows.** [`run_fact`] is a pure function of a record: at most one row, naming the run and
//!   the instance its links name, a kind, a key and a code.
//!   - `policy.dispatch_intent` linked to a run: `dispatch`, the key its policy task id; its
//!     instance when it links one, none otherwise (Workflow #468 S2c: a policy task's runs are
//!     found by the run link alone, so a reader never narrows by a dispatch row's instance);
//!   - a run's main admission (the semantic `package_admitted`, `task.requested`): `admitted`, the
//!     key its `package_label`;
//!   - a run's terminal (the semantic `terminal_committed`, `task.completed`, `task.failed` or
//!     `task.cancelled`): `completed`, `failed` or `cancelled`, the code its outcome's code (the
//!     run status's `failure_code`), none for a run that succeeded.
//!
//!   A task record gives its row only as a run listing lists it: a semantic fact that links an
//!   instance and its run's whole identity (request, correlation, task, run). A task record of no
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
//!   commits as always: the appender gets no error, no run fails and nothing is held. S2a: the
//!   failure waits for the batch's commit. Once the batch committed, the first since the extent
//!   stopped is one line for actingd (`run_facts=stalled`); the failure of a batch that did not
//!   commit is dropped. Either way the background fill is woken.
//! - **At the writer open** (S2a) no record is read. The tables a root lacks are created. An
//!   extent that fits is kept as it is, also when it ends before the head: its rows are right, and
//!   the gap is the fill's. One that is untrusted (past the head, malformed, or missing on a table
//!   that exists) is reset to `head + 1..=head` and every row goes, with one line of actingd
//!   ([`LedgerRunFactsReset`]); so is a table this open created, without a line. The open never
//!   fails for the index.
//! - **The background fill** (S2a, [`RunFactsThread`]): a thread of the Runtime's writer (one with
//!   a scrub), started once the writer open is done. On a read-only connection of its own it
//!   selects a page of the records that can give a row (the event type index with a sequence
//!   bound, at most `ledger_observer.history_page_rows`), reads and authenticates each, and writes
//!   the page's rows with its end of the extent moved in one short transaction on the writer's
//!   shared connection, in which no record is read. It fills the gap above the extent up to the
//!   head first, then the records below it down to 1. Whether the gap is closed is decided in that
//!   write transaction only: the head read there must equal the new `through_sequence`, and from
//!   then on the batches extend the extent themselves. Its pace is the scrub's rate, in records
//!   looked at, read after each page. What it cannot do is a non-fatal finding, said once per
//!   cause in each direction, and again once that direction has written a page. A read that
//!   fails, also the read of a record's predecessor in its authentication, is tried again; only a
//!   record that does not decode, verify, match its projection or give its row stops its
//!   direction, until the next open or the next reset (S2b). Nothing it meets fails a run, the
//!   writer or the process. The close stops it within one page and joins it after the writer,
//!   within what is left of the close bound.
//! - **The checks** (S2b). The scrub, in each chunk's own read transaction after it authenticated
//!   the chunk's records, reads the head and the extent and compares the rows [`run_fact`] gives
//!   the records inside the extent with the table's rows of that range ([`check_chunk`]). A row
//!   missing, one too many or one not the same, or an extent it cannot read or trust, is a
//!   non-fatal finding (`ledger_index_mismatch` of `verify_ledger_run_facts`), at most one a pass,
//!   handed to actingd through the fill's reports ([`RunFactsShared::scrub_found`]). The scrub
//!   writes nothing here: it hands the reset to the fill and wakes it. A read of the database that
//!   failed in the check (`ledger_sqlite_failed`) is a finding too, but asks for no reset: the
//!   next pass checks again. At its next step the fill resets the index as the open resets an
//!   untrusted extent, in one short transaction on the writer's shared connection that reads the
//!   head, drops a page it read before, and fills from the head down again, also in a direction a
//!   record had stopped; so does an extent the fill itself cannot trust. `ledger-maintenance
//!   verify --full` compares the rows inside the extent its snapshot holds ([`verify_stored`]) and
//!   fails on a difference; it resets nothing.
//!
//! - **The reader** (S4a): `QueryRuns` (`super::query_runs`) reads the extent and the rows inside
//!   it in its own read transaction, to choose the runs a page examines; each row it gives comes
//!   from the run's own records, never from these rows. S4c: a page with a prefix on an extent
//!   that starts at 1 may find its runs by the key index instead, from the rows whose key starts
//!   with the prefix.
//!
//! No name starts with `ledger_view_`, and the table count stays at the four ledger tables, so an
//! older build opens, writes and scrubs the database unchanged.

use super::super::retention::LedgerRunFactsReset;
use super::scrub::{LedgerScrubClock, LedgerScrubPolicy, LedgerScrubStop, process_clock};
use super::{
    ARTIFACT_COLUMNS, EVENT_COLUMNS, LINK_COLUMNS, RowReader, SqlRow, decode, encode, failure,
    increment_sequence, optional_text, read_rows_bound, sql_error, views,
};
use crate::PersistedEvent;
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::LedgerEventRead;
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::{CodeStr, Location};
use actingcommand_contract::{
    EventPayload, EventType, PolicyPayload, TaskOutcome, TaskPayload, TaskRunIdentity,
    TaskSemanticFact,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{
    Connection, InterruptHandle, TransactionBehavior, params_from_iter, types::Value as SqlValue,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The tables and their indexes, as `schema.sql` declares them for a new root; the writer open of
/// an older root creates them (`IF NOT EXISTS`). Only a `dispatch` row may be of no instance
/// (Workflow #468 S2c).
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS ledger_run_facts (sequence INTEGER PRIMARY KEY, run_id TEXT NOT NULL, instance_id TEXT, kind TEXT NOT NULL CHECK (kind IN ('dispatch', 'admitted', 'completed', 'failed', 'cancelled')), key TEXT, code TEXT, timestamp_unix_ms INTEGER NOT NULL, CHECK (kind = 'dispatch' OR instance_id IS NOT NULL)) STRICT; CREATE INDEX IF NOT EXISTS ledger_run_facts_run ON ledger_run_facts(run_id, sequence); CREATE INDEX IF NOT EXISTS ledger_run_facts_instance ON ledger_run_facts(instance_id, sequence); CREATE INDEX IF NOT EXISTS ledger_run_facts_key ON ledger_run_facts(kind, key, sequence); CREATE TABLE IF NOT EXISTS ledger_run_facts_extent (singleton INTEGER PRIMARY KEY CHECK (singleton = 1), from_sequence INTEGER NOT NULL, through_sequence INTEGER NOT NULL) STRICT;";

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

// Workflow #468 S2a: the fill's statements. A page of the records that can give a row, up from
// the extent's end or down from its start, by the event type index with a sequence bound; the
// head; the extent's start moved down.
const SELECT_UP: &str = "SELECT sequence FROM ledger_events INDEXED BY ledger_view_index_type_v1 WHERE event_type=?1 AND sequence>?2 AND sequence<=?3 ORDER BY sequence LIMIT ?4";
const SELECT_DOWN: &str = "SELECT sequence FROM ledger_events INDEXED BY ledger_view_index_type_v1 WHERE event_type=?1 AND sequence>=?2 AND sequence<?3 ORDER BY sequence DESC LIMIT ?4";
const READ_HEAD: &str = "SELECT head_sequence FROM ledger_meta WHERE singleton=1";
const MOVE_FROM: &str =
    "UPDATE ledger_run_facts_extent SET from_sequence=?1 WHERE singleton=1 AND from_sequence=?2";

// Workflow #468 S2b: the rows of a range of sequences (`low < sequence <= high`) by the table's
// key, in the column order of `INSERT_FACT`, for the scrub's check of a chunk and
// `ledger-maintenance verify --full`'s.
const SELECT_FACTS: &str = "SELECT sequence,run_id,instance_id,kind,key,code,timestamp_unix_ms FROM ledger_run_facts WHERE sequence>?1 AND sequence<=?2 ORDER BY sequence";

/// Workflow #468 S2a: the record types whose records can give a row ([`run_fact`]); the fill
/// selects only them.
const RUN_FACT_TYPES: [EventType; 5] = [
    EventType::PolicyDispatchIntent,
    EventType::TaskRequested,
    EventType::TaskCompleted,
    EventType::TaskFailed,
    EventType::TaskCancelled,
];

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

/// Workflow #468 S2a: the fill's reads of a page's records, link rows and artifact rows by
/// sequence; `placeholders` is `?,?,…`, one per record.
fn record_statements(placeholders: &str) -> [String; 3] {
    [
        format!(
            "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence IN ({placeholders}) ORDER BY sequence"
        ),
        format!(
            "SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence IN ({placeholders}) ORDER BY sequence"
        ),
        format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence IN ({placeholders}) ORDER BY sequence,ordinal"
        ),
    ]
}

/// Tests (Workflow #468 S2a): every statement the fill adds, for the plan check; a page of three
/// records reads its records, links and artifacts.
#[cfg(test)]
pub(super) fn fill_statements() -> Vec<String> {
    let mut statements = [SELECT_UP, SELECT_DOWN, READ_HEAD, MOVE_FROM]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    statements.extend(record_statements("?,?,?"));
    statements
}

/// Tests (Workflow #468 S2b): the statement the checks add, for the plan check.
#[cfg(test)]
pub(super) const CHECK_STATEMENTS: [&str; 1] = [SELECT_FACTS];

/// One row of `ledger_run_facts` without its sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RunFactRow {
    /// The canonical texts of the run and the instance the record links; none for a dispatch
    /// intent that links no instance (Workflow #468 S2c), never for another kind.
    pub(super) run_id: String,
    pub(super) instance_id: Option<String>,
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
    let Some(run) = links.run_id() else {
        return Ok(None);
    };
    // Workflow #468 S2c: a dispatch intent needs only its run link, as a policy task's runs are
    // found by it alone; an admission and a terminal need their instance too.
    let instance = links.instance_id();
    if instance.is_none() && kind != DISPATCH {
        return Ok(None);
    }
    Ok(Some(RunFactRow {
        run_id: views::key(run)?,
        instance_id: instance.map(views::key).transpose()?,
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

/// The row of the record at `sequence` as the table stores it, in the column order of
/// `INSERT_FACT` and `SELECT_FACTS`: what the writer writes and the checks (S2b) expect.
fn fact_values(sequence: u64, fact: &RunFactRow) -> SqlRow {
    vec![
        integer(sequence),
        SqlValue::Text(fact.run_id.clone()),
        optional_text(fact.instance_id.as_deref()),
        SqlValue::Text(fact.kind.to_owned()),
        optional_text(fact.key.as_deref()),
        optional_text(fact.code.as_ref().map(CodeStr::as_str)),
        integer(fact.timestamp_unix_ms),
    ]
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
        .execute(params_from_iter(fact_values(sequence, fact)))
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
/// (the savepoint takes back what was written), the extent stays and the batch goes on. Only a
/// savepoint that cannot be taken back (the batch's own transaction is gone, as on a full disk)
/// returns its error, which the batch's commit would meet anyway.
///
/// Workflow #468 S2a: `fill`, the Runtime writer's background fill, learns of every batch that
/// could not write its rows where the extent ended right before it (or could not tell, its extent
/// unreadable). The failure is staged here, in the batch's transaction, and handed out by
/// [`RunFactsShared::batch_ended`] once the batch's commit is known.
pub(super) fn write_batch(
    database: &RuntimeDatabase,
    connection: &Connection,
    events: &[PersistedEvent],
    fill: Option<&RunFactsShared>,
) -> GlobalLedgerResult<()> {
    let (Some(first), Some(last)) = (events.first(), events.last()) else {
        return Ok(());
    };
    if skipped(database.root()) {
        return Ok(());
    }
    let before = first.sequence().saturating_sub(1);
    // The extent must end right before the batch; any other state of the index leaves it be.
    match read_extent(connection) {
        Ok(Some((_, through))) if through == before => {}
        Ok(_) => return Ok(()),
        Err(error) => {
            if let Some(fill) = fill {
                fill.stalled(&error, None);
            }
            return Ok(());
        }
    }
    let operation = LedgerLocation::WriteLedgerRunFacts.location();
    if let Err(error) = connection.execute_batch("SAVEPOINT ledger_run_facts") {
        if let Some(fill) = fill {
            fill.stalled(&sql_error(error, operation), Some(before));
        }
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
    let closed = match &written {
        Ok(()) => "RELEASE ledger_run_facts",
        Err(_) => "ROLLBACK TO ledger_run_facts; RELEASE ledger_run_facts",
    };
    connection
        .execute_batch(closed)
        .map_err(|error| sql_error(error, operation))?;
    if let (Err(error), Some(fill)) = (&written, fill) {
        fill.stalled(error, Some(before));
    }
    Ok(())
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

// ---------------------------------------------------------------------------------------------
// Workflow #468 S4a: the reads of `QueryRuns` (`super::query_runs`), in the page's read
// transaction: the extent it may trust; the rows of a range of sequences, of every instance (by
// the table's key) or of one (by the instance's index) with the dispatch intents' rows of no
// instance (by the same index); a run's dispatch intents and admissions in a range (by the run's
// index). Each reads only rows inside the extent (fix round 2: the instances whose entry facts a
// page reads come from the link rows, `super::query_runs`).

const WINDOW_FACTS: &str = "SELECT sequence,run_id,instance_id,kind,timestamp_unix_ms FROM ledger_run_facts WHERE sequence>=?1 AND sequence<=?2 ORDER BY sequence";
const INSTANCE_WINDOW_FACTS: &str = "SELECT sequence,run_id,instance_id,kind,timestamp_unix_ms FROM ledger_run_facts INDEXED BY ledger_run_facts_instance WHERE instance_id=?1 AND sequence>=?2 AND sequence<=?3 ORDER BY sequence";
// Only a dispatch intent's row may be of no instance (S2c).
const UNPLACED_WINDOW_INTENTS: &str = "SELECT sequence,run_id,instance_id,kind,timestamp_unix_ms FROM ledger_run_facts INDEXED BY ledger_run_facts_instance WHERE instance_id IS NULL AND sequence>=?1 AND sequence<=?2 ORDER BY sequence";
const RUN_KEYS: &str = "SELECT sequence,kind,key FROM ledger_run_facts INDEXED BY ledger_run_facts_run WHERE run_id=?1 AND sequence>=?2 AND sequence<=?3 AND kind IN ('dispatch','admitted') ORDER BY sequence";
// Workflow #468 S4b: how many rows the first three read, by the same keys, for the Runtime's bound
// on a page's window (`super::query_runs::check_window_rows`); no row is read into memory.
const COUNT_WINDOW_FACTS: &str =
    "SELECT count(*) FROM ledger_run_facts WHERE sequence>=?1 AND sequence<=?2";
const COUNT_INSTANCE_WINDOW_FACTS: &str = "SELECT count(*) FROM ledger_run_facts INDEXED BY ledger_run_facts_instance WHERE instance_id=?1 AND sequence>=?2 AND sequence<=?3";
const COUNT_UNPLACED_WINDOW_INTENTS: &str = "SELECT count(*) FROM ledger_run_facts INDEXED BY ledger_run_facts_instance WHERE instance_id IS NULL AND sequence>=?1 AND sequence<=?2";

/// Tests (Workflow #468 S4a): every statement `QueryRuns` adds on the run index, for the plan
/// check (its statements on the link rows: `super::query_runs::link_statements`). Workflow #468
/// S4b: with the counts of the window's rows.
#[cfg(test)]
pub(super) const QUERY_STATEMENTS: [&str; 7] = [
    WINDOW_FACTS,
    INSTANCE_WINDOW_FACTS,
    UNPLACED_WINDOW_INTENTS,
    RUN_KEYS,
    COUNT_WINDOW_FACTS,
    COUNT_INSTANCE_WINDOW_FACTS,
    COUNT_UNPLACED_WINDOW_INTENTS,
];

// Workflow #468 S4c (the coordinator's ruling of 12-20): the key route of a `QueryRuns` page with a
// prefix (`super::query_runs`). The keys of one kind from a prefix on, one seek of the key index
// each (ordered by key; the caller stops at the first that does not start with the prefix); the
// rows of one key in a range of sequences, counted (cut at a bound) or read, by the same index; a
// run's rows of every kind in a range (by the run's index); an instance's rows after a sequence, a
// page at a time (by the instance's index); and the window's rows counted by the keys of
// `COUNT_*` above, cut at a bound.
const FIRST_KEY: &str = "SELECT key FROM ledger_run_facts INDEXED BY ledger_run_facts_key WHERE kind=?1 AND key>=?2 ORDER BY key LIMIT 1";
const NEXT_KEY: &str = "SELECT key FROM ledger_run_facts INDEXED BY ledger_run_facts_key WHERE kind=?1 AND key>?2 ORDER BY key LIMIT 1";
const COUNT_KEY_FACTS: &str = "SELECT count(*) FROM (SELECT 1 FROM ledger_run_facts INDEXED BY ledger_run_facts_key WHERE kind=?1 AND key=?2 AND sequence>=?3 AND sequence<=?4 LIMIT ?5)";
const KEY_FACTS: &str = "SELECT sequence,run_id FROM ledger_run_facts INDEXED BY ledger_run_facts_key WHERE kind=?1 AND key=?2 AND sequence>=?3 AND sequence<=?4 ORDER BY sequence";
const RUN_FACTS: &str = "SELECT sequence,run_id,instance_id,kind,timestamp_unix_ms FROM ledger_run_facts INDEXED BY ledger_run_facts_run WHERE run_id=?1 AND sequence>=?2 AND sequence<=?3 ORDER BY sequence";
const INSTANCE_FACTS_AFTER: &str = "SELECT sequence,run_id,instance_id,kind,timestamp_unix_ms FROM ledger_run_facts INDEXED BY ledger_run_facts_instance WHERE instance_id=?1 AND sequence>?2 AND sequence<=?3 ORDER BY sequence LIMIT ?4";
const COUNT_WINDOW_FACTS_CUT: &str = "SELECT count(*) FROM (SELECT 1 FROM ledger_run_facts WHERE sequence>=?1 AND sequence<=?2 LIMIT ?3)";
const COUNT_INSTANCE_WINDOW_FACTS_CUT: &str = "SELECT count(*) FROM (SELECT 1 FROM ledger_run_facts INDEXED BY ledger_run_facts_instance WHERE instance_id=?1 AND sequence>=?2 AND sequence<=?3 LIMIT ?4)";
const COUNT_UNPLACED_WINDOW_INTENTS_CUT: &str = "SELECT count(*) FROM (SELECT 1 FROM ledger_run_facts INDEXED BY ledger_run_facts_instance WHERE instance_id IS NULL AND sequence>=?1 AND sequence<=?2 LIMIT ?3)";

/// Tests (Workflow #468 S4c): every statement the key route adds on the run index, for the plan
/// check.
#[cfg(test)]
pub(super) const KEYED_STATEMENTS: [&str; 9] = [
    FIRST_KEY,
    NEXT_KEY,
    COUNT_KEY_FACTS,
    KEY_FACTS,
    RUN_FACTS,
    INSTANCE_FACTS_AFTER,
    COUNT_WINDOW_FACTS_CUT,
    COUNT_INSTANCE_WINDOW_FACTS_CUT,
    COUNT_UNPLACED_WINDOW_INTENTS_CUT,
];

/// Workflow #468 S4c: what a prefix of a `QueryRuns` request is matched against: a dispatch
/// intent's policy task id (`task_prefix`) or a main admission's package label
/// (`package_prefix`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyKind {
    Dispatch,
    Admitted,
}

impl KeyKind {
    /// The kind of the rows it keys.
    const fn kind(self) -> &'static str {
        match self {
            Self::Dispatch => DISPATCH,
            Self::Admitted => ADMITTED,
        }
    }
}

/// Workflow #468 S4a: what a row of the index `QueryRuns` chooses its runs by is the row of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IndexedKind {
    /// A dispatch intent's.
    Dispatch,
    /// A main admission's.
    Admitted,
    /// A terminal's (completed, failed or cancelled).
    Terminal,
}

/// Workflow #468 S4a: a row of the index as `QueryRuns` chooses its runs by it: its sequence, its
/// run's and its instance's canonical texts (no instance: a dispatch intent's that links none),
/// what it is the row of, and its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct IndexedFact {
    pub(super) sequence: u64,
    pub(super) run_id: String,
    pub(super) instance_id: Option<String>,
    pub(super) kind: IndexedKind,
    pub(super) timestamp_unix_ms: u64,
}

/// Workflow #468 S4a: what a run's dispatch intent or main admission keys the index by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum IndexedKey {
    /// A dispatch intent's policy task id.
    Dispatch(String),
    /// A main admission's package label.
    Admitted(String),
}

/// `ledger_index_mismatch` of `query_ledger_runs`, not fatal: a row of the index `QueryRuns`
/// cannot read (the index is the scrub's to check and the fill's to reset).
fn unreadable_row(detail: &str) -> GlobalLedgerError {
    GlobalLedgerError::request(
        LedgerCode::LedgerIndexMismatch.code(),
        LedgerLocation::QueryLedgerRuns.location(),
    )
    .with_detail(format!("table=ledger_run_facts {detail}"))
}

/// Workflow #468 S4a: the extent `QueryRuns` may trust, read in its read transaction:
/// `(from_sequence, through_sequence)`; `None` when the tables are missing, the extent row is
/// missing or malformed, or the extent does not fit the database's head (it may end past the
/// page's snapshot: a reader's point can be behind the head).
pub(super) fn read_coverage(connection: &Connection) -> GlobalLedgerResult<Option<(u64, u64)>> {
    let operation = LedgerLocation::QueryLedgerRuns.location();
    let tables: i64 = connection
        .query_row(EXTENT_TABLE, [], |row| row.get(0))
        .map_err(|error| sql_error(error, operation))?;
    if tables == 0 {
        return Ok(None);
    }
    let extent = match read_extent(connection) {
        Ok(extent) => extent,
        Err(error) if error.code() == LedgerCode::LedgerIndexMismatch.as_str() => return Ok(None),
        Err(error) => return Err(error),
    };
    let head = read_head(connection, operation)?;
    Ok(extent.filter(|extent| extent_fits(*extent, head)))
}

/// Workflow #468 S4a: the rows with `low <= sequence <= high`, ascending: of every instance, or of
/// `instance` (its canonical text) together with the dispatch intents' rows of no instance.
pub(super) fn window_facts(
    connection: &Connection,
    instance: Option<&str>,
    (low, high): (u64, u64),
) -> GlobalLedgerResult<Vec<IndexedFact>> {
    let range = [integer(low), integer(high)];
    let rows = match instance {
        Some(instance) => {
            let mut rows = read_rows_bound(
                connection,
                INSTANCE_WINDOW_FACTS,
                &[
                    SqlValue::Text(instance.to_owned()),
                    integer(low),
                    integer(high),
                ],
                None,
                &mut 0,
                false,
            )?;
            rows.extend(read_rows_bound(
                connection,
                UNPLACED_WINDOW_INTENTS,
                &range,
                None,
                &mut 0,
                false,
            )?);
            rows
        }
        None => read_rows_bound(connection, WINDOW_FACTS, &range, None, &mut 0, false)?,
    };
    let mut facts = indexed_facts(rows, "row=window")?;
    facts.sort_by_key(|fact| fact.sequence);
    Ok(facts)
}

/// The rows a statement selected as `WINDOW_FACTS` selects them (`sequence`, `run_id`,
/// `instance_id`, `kind`, `timestamp_unix_ms`), in its order; one of another shape is
/// `ledger_index_mismatch` naming `row`.
fn indexed_facts(rows: Vec<SqlRow>, row: &str) -> GlobalLedgerResult<Vec<IndexedFact>> {
    rows.into_iter()
        .map(|stored| match stored.as_slice() {
            [
                SqlValue::Integer(sequence),
                SqlValue::Text(run_id),
                instance_id,
                SqlValue::Text(kind),
                SqlValue::Integer(timestamp),
            ] => Ok(IndexedFact {
                sequence: decode(*sequence),
                run_id: run_id.clone(),
                instance_id: match instance_id {
                    SqlValue::Text(text) => Some(text.clone()),
                    _ => None,
                },
                kind: match kind.as_str() {
                    DISPATCH => IndexedKind::Dispatch,
                    ADMITTED => IndexedKind::Admitted,
                    COMPLETED | FAILED | CANCELLED => IndexedKind::Terminal,
                    _ => return Err(unreadable_row(row)),
                },
                timestamp_unix_ms: decode(*timestamp),
            }),
            _ => Err(unreadable_row(row)),
        })
        .collect()
}

/// Workflow #468 S4b: how many rows [`window_facts`] reads for the same range and instance,
/// counted by the same keys without reading one into memory.
pub(super) fn count_window_facts(
    connection: &Connection,
    instance: Option<&str>,
    (low, high): (u64, u64),
) -> GlobalLedgerResult<u64> {
    let range = [integer(low), integer(high)];
    match instance {
        Some(instance) => {
            let placed = count_rows(
                connection,
                COUNT_INSTANCE_WINDOW_FACTS,
                &[
                    SqlValue::Text(instance.to_owned()),
                    integer(low),
                    integer(high),
                ],
            )?;
            let unplaced = count_rows(connection, COUNT_UNPLACED_WINDOW_INTENTS, &range)?;
            Ok(placed.saturating_add(unplaced))
        }
        None => count_rows(connection, COUNT_WINDOW_FACTS, &range),
    }
}

/// The one count a `count(*)` statement answers.
fn count_rows(connection: &Connection, sql: &str, values: &[SqlValue]) -> GlobalLedgerResult<u64> {
    let rows = read_rows_bound(connection, sql, values, None, &mut 0, false)?;
    match rows.as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Integer(count)] => {
                u64::try_from(*count).map_err(|_| unreadable_row("row=count"))
            }
            _ => Err(unreadable_row("row=count")),
        },
        _ => Err(unreadable_row("row=count")),
    }
}

/// Workflow #468 S4a: the dispatch intents' and main admissions' rows of `run` (its canonical
/// text) with `low <= sequence <= high`, ascending, with what they are keyed by.
pub(super) fn run_keys(
    connection: &Connection,
    run: &str,
    (low, high): (u64, u64),
) -> GlobalLedgerResult<Vec<(u64, IndexedKey)>> {
    let rows = read_rows_bound(
        connection,
        RUN_KEYS,
        &[SqlValue::Text(run.to_owned()), integer(low), integer(high)],
        None,
        &mut 0,
        false,
    )?;
    rows.into_iter()
        .map(|row| match row.as_slice() {
            [
                SqlValue::Integer(sequence),
                SqlValue::Text(kind),
                SqlValue::Text(key),
            ] if kind == DISPATCH => Ok((decode(*sequence), IndexedKey::Dispatch(key.clone()))),
            [
                SqlValue::Integer(sequence),
                SqlValue::Text(kind),
                SqlValue::Text(key),
            ] if kind == ADMITTED => Ok((decode(*sequence), IndexedKey::Admitted(key.clone()))),
            _ => Err(unreadable_row("row=run")),
        })
        .collect()
}

/// A count of at most `cut` as a statement's `LIMIT`.
fn limit(cut: u64) -> SqlValue {
    SqlValue::Integer(i64::try_from(cut).unwrap_or(i64::MAX))
}

/// The key of `kind` the key index holds first at or after `prefix` (`FIRST_KEY`), or first after
/// `key` (`NEXT_KEY`), whatever its rows' sequences; `None` past the last.
fn key_from(
    connection: &Connection,
    sql: &str,
    kind: KeyKind,
    from: &str,
) -> GlobalLedgerResult<Option<String>> {
    let rows = read_rows_bound(
        connection,
        sql,
        &[
            SqlValue::Text(kind.kind().to_owned()),
            SqlValue::Text(from.to_owned()),
        ],
        None,
        &mut 0,
        false,
    )?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => match row.as_slice() {
            [SqlValue::Text(key)] => Ok(Some(key.clone())),
            _ => Err(unreadable_row("row=key")),
        },
        _ => Err(unreadable_row("row=key")),
    }
}

/// Workflow #468 S4c: how many rows of `kind` with `low <= sequence <= high` have a key that
/// starts with `prefix`, byte for byte, counted up to `limit + 1` (a count past `limit` reads as
/// `limit + 1`), and those keys, ascending, every one of them when the count is at most `limit`.
/// The keys are walked in the key index from the prefix on, one seek each, and the walk ends at
/// the first key that does not start with the prefix (every key that does lies between the
/// prefix and it); each key's rows are counted by the same index with the sequence range.
pub(super) fn count_keyed(
    connection: &Connection,
    kind: KeyKind,
    prefix: &str,
    (low, high): (u64, u64),
    limit_rows: u64,
) -> GlobalLedgerResult<(u64, Vec<String>)> {
    let cut = limit_rows.saturating_add(1);
    let mut keys = Vec::new();
    let mut rows = 0_u64;
    let mut next = key_from(connection, FIRST_KEY, kind, prefix)?;
    while let Some(key) = next {
        if !key.starts_with(prefix) {
            break;
        }
        let counted = count_rows(
            connection,
            COUNT_KEY_FACTS,
            &[
                SqlValue::Text(kind.kind().to_owned()),
                SqlValue::Text(key.clone()),
                integer(low),
                integer(high),
                limit(cut - rows),
            ],
        )?;
        rows = rows.saturating_add(counted).min(cut);
        if rows >= cut {
            return Ok((cut, keys));
        }
        next = key_from(connection, NEXT_KEY, kind, &key)?;
        keys.push(key);
    }
    Ok((rows, keys))
}

/// Workflow #468 S4c: the runs (their canonical texts) the rows of `kind` keyed by one of `keys`
/// name with `low <= sequence <= high`, each once, read by the key index.
pub(super) fn keyed_runs(
    connection: &Connection,
    kind: KeyKind,
    keys: &[String],
    (low, high): (u64, u64),
) -> GlobalLedgerResult<BTreeSet<String>> {
    let mut runs = BTreeSet::new();
    for key in keys {
        let rows = read_rows_bound(
            connection,
            KEY_FACTS,
            &[
                SqlValue::Text(kind.kind().to_owned()),
                SqlValue::Text(key.clone()),
                integer(low),
                integer(high),
            ],
            None,
            &mut 0,
            false,
        )?;
        for row in rows {
            match row.as_slice() {
                [SqlValue::Integer(_), SqlValue::Text(run)] => {
                    runs.insert(run.clone());
                }
                _ => return Err(unreadable_row("row=key")),
            }
        }
    }
    Ok(runs)
}

/// Workflow #468 S4c: the rows of every kind of `run` (its canonical text) with `low <= sequence <=
/// high`, ascending, read by the run's index.
pub(super) fn facts_of_run(
    connection: &Connection,
    run: &str,
    (low, high): (u64, u64),
) -> GlobalLedgerResult<Vec<IndexedFact>> {
    let rows = read_rows_bound(
        connection,
        RUN_FACTS,
        &[SqlValue::Text(run.to_owned()), integer(low), integer(high)],
        None,
        &mut 0,
        false,
    )?;
    indexed_facts(rows, "row=run")
}

/// Workflow #468 S4c: at most `rows` rows of `instance` (its canonical text) with `after <
/// sequence <= through`, ascending, read by the instance's index.
pub(super) fn instance_facts_after(
    connection: &Connection,
    instance: &str,
    (after, through): (u64, u64),
    rows: usize,
) -> GlobalLedgerResult<Vec<IndexedFact>> {
    let stored = read_rows_bound(
        connection,
        INSTANCE_FACTS_AFTER,
        &[
            SqlValue::Text(instance.to_owned()),
            integer(after),
            integer(through),
            limit(u64::try_from(rows).unwrap_or(u64::MAX)),
        ],
        None,
        &mut 0,
        false,
    )?;
    indexed_facts(stored, "row=instance")
}

/// Workflow #468 S4c: the rows [`count_window_facts`] counts, by the same keys, counted up to
/// `limit + 1` (a count past `limit` reads as `limit + 1`), so that the count walks at most that
/// many entries of the index.
pub(super) fn count_window_facts_cut(
    connection: &Connection,
    instance: Option<&str>,
    (low, high): (u64, u64),
    limit_rows: u64,
) -> GlobalLedgerResult<u64> {
    let cut = limit_rows.saturating_add(1);
    match instance {
        Some(instance) => {
            let placed = count_rows(
                connection,
                COUNT_INSTANCE_WINDOW_FACTS_CUT,
                &[
                    SqlValue::Text(instance.to_owned()),
                    integer(low),
                    integer(high),
                    limit(cut),
                ],
            )?
            .min(cut);
            if placed >= cut {
                return Ok(cut);
            }
            let unplaced = count_rows(
                connection,
                COUNT_UNPLACED_WINDOW_INTENTS_CUT,
                &[integer(low), integer(high), limit(cut - placed)],
            )?;
            Ok(placed.saturating_add(unplaced).min(cut))
        }
        None => Ok(count_rows(
            connection,
            COUNT_WINDOW_FACTS_CUT,
            &[integer(low), integer(high), limit(cut)],
        )?
        .min(cut)),
    }
}

/// The writer open's step (§11.9), after the views and indexes exist and before any record is
/// appended; `head` is the head the open verified. It never fails: it returns what it reset, or
/// the failure that stopped it, for actingd's one line ([`LedgerRunFactsReset`]).
///
/// It creates the tables a root lacks and reads no record. An extent that fits is kept, also
/// when it ends before the head (Workflow #468 S2a: the background fill fills the gap), and only
/// rows outside it are removed. An untrusted extent (past the head, malformed, or missing on a
/// table that exists) is reset to `head + 1..=head` and every row goes; so is a table this open
/// created, without a line. A failure leaves the index as it was: a batch writes its rows only
/// after an extent that ends right before it.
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
        // Workflow #468 S2a: kept, also behind the head (records an older build appended, or
        // batches whose index failed): its rows are right, and the background fill fills the gap.
        Ok(Some(extent)) if extent_fits(extent, head) => extent,
        stored => {
            // Untrusted (past the head, malformed) or missing on a table that exists: the rows
            // go, and the index starts after the head. A table this open created starts so too,
            // without a line.
            if existed || !matches!(stored, Ok(None)) {
                *found = Some(LedgerRunFactsReset {
                    stage: LedgerLocation::VerifyLedgerRunFacts,
                    sequence: match &stored {
                        Ok(Some((_, through))) => Some(*through),
                        _ => None,
                    },
                    head,
                    cause: None,
                });
            }
            clear_index(connection, head, operation)?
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

/// The reset, in the caller's transaction: every row goes and the extent becomes `head +
/// 1..=head`, which covers no record (the open's reset of an untrusted extent; Workflow #468 S2b:
/// the fill's). A failed delete is `operation`'s.
fn clear_index(
    connection: &Connection,
    head: u64,
    operation: Location,
) -> GlobalLedgerResult<(u64, u64)> {
    // Every row at once, as the frame index's reset: a delete with no WHERE is SQLite's
    // truncation, where a range would remove each row and its index entries one by one.
    for sql in [DELETE_ALL, DELETE_EXTENT] {
        connection
            .execute(sql, [])
            .map_err(|error| sql_error(error, operation))?;
    }
    let top = increment_sequence(head)?;
    insert_extent(connection, top, head)?;
    Ok((top, head))
}

// ---------------------------------------------------------------------------------------------
// Workflow #468 S2a: the background fill.

/// Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): one line of actingd about the run
/// index, `actingd ledger ` and [`Self::line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerRunFactsLine {
    /// The fill started work: the extent (`from_sequence`, `through_sequence`) and the head its
    /// first page saw.
    Building { from: u64, through: u64, head: u64 },
    /// The fill brought the extent to `1..=head`.
    Complete { head: u64 },
    /// A batch could not write its rows where the extent ended right before it: the failure's code
    /// and operation, and where the extent stopped (`None`: the extent could not be read). One
    /// line a stop, not one a batch.
    Stalled {
        cause: (&'static str, &'static str),
        through: Option<u64>,
    },
}

impl LedgerRunFactsLine {
    /// The line's `key=value` tokens: `run_facts=building from_sequence=<…> through_sequence=<…>
    /// head_sequence=<…>`, `run_facts=complete head_sequence=<…>`, or `run_facts=stalled
    /// cause=<code> cause_operation=<operation> through_sequence=<… or none>`.
    pub fn line(&self) -> String {
        match self {
            Self::Building {
                from,
                through,
                head,
            } => format!(
                "run_facts=building from_sequence={from} through_sequence={through} head_sequence={head}"
            ),
            Self::Complete { head } => format!("run_facts=complete head_sequence={head}"),
            Self::Stalled {
                cause: (failed, at),
                through,
            } => format!(
                "run_facts=stalled cause={failed} cause_operation={at} through_sequence={}",
                through.map_or_else(|| "none".to_owned(), |through| through.to_string())
            ),
        }
    }
}

/// Workflow #468 S2a (`contracts/ledger-observer.md` §11.9): what the run index's fill and the
/// writer hand to actingd, in order (`GlobalLedger::take_run_facts_reports`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerRunFactsReport {
    /// A line of its own.
    Line(LedgerRunFactsLine),
    /// A non-fatal finding of the fill, said once per cause in each direction (again once that
    /// direction has written a page): `ledger_index_mismatch` of `ledger_run_facts_fill` with
    /// `cause=<code> cause_operation=<operation>` (and the record's `sequence=` when a record
    /// stopped it) in its detail; `writer_spawn_failed` or `writer_panicked` of
    /// `ledger_run_facts_fill` when its thread did not start or ended in a panic. Workflow #468
    /// S2b: also the scrub's finding about the index, at most one a pass: `ledger_index_mismatch`
    /// of `verify_ledger_run_facts` with the first sequence that differs (or the extent),
    /// `after_sequence=` and `phase=scrub` in its detail. Nothing is latched.
    Finding(GlobalLedgerError),
}

/// What the fill's thread, the writer's batches and the ledger share.
pub(in crate::global) struct RunFactsShared {
    stop: LedgerScrubStop,
    /// `ledger_observer.scrub_rows_per_second` in effect: the fill's pace, in records looked at.
    rows_per_second: AtomicU64,
    /// The longest wait before a failed page is tried again (`scrub_pass_interval_ms`).
    retry_cap_ms: u64,
    clock: Arc<dyn LedgerScrubClock>,
    /// The interrupt of the fill's read connection while a page reads.
    interrupt: Mutex<Option<InterruptHandle>>,
    /// The records the fill has looked at since it started.
    examined: AtomicU64,
    state: Mutex<FillState>,
    changed: Condvar,
}

#[derive(Default)]
struct FillState {
    /// A batch could not write its rows since the fill last looked: the extent may have stopped.
    pending: bool,
    /// The stall of the batch in its transaction, until its commit is known.
    staged: Option<LedgerRunFactsLine>,
    /// The stall line of the extent's current stop is out.
    announced: bool,
    /// Workflow #468 S2b: the scrub found the index wrong: the fill resets it at its next step.
    reset: bool,
    /// The lines and findings for actingd, oldest first.
    reports: Vec<LedgerRunFactsReport>,
    /// The ledger closes: the fill's wait ends.
    closed: bool,
    /// Tests: the fill waits for a stall, with nothing else to do.
    #[cfg(test)]
    idle: bool,
    /// The fill's thread ended (or never started).
    ended: bool,
}

/// Tests: the fill has nothing to do (it waits for a stall, and no reset is asked for), or its
/// thread ended.
#[cfg(test)]
fn settled(state: &FillState) -> bool {
    (state.idle && !state.pending && !state.reset) || state.ended
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RunFactsShared {
    /// The fill of the writer of `root` with the scrub `policy`'s rate and pass interval, on a
    /// clock of its own (never the scrub's).
    pub(in crate::global) fn new(policy: &LedgerScrubPolicy, root: &Path) -> Arc<Self> {
        Arc::new(Self {
            stop: LedgerScrubStop::new(),
            rows_per_second: AtomicU64::new(policy.rows_per_second()),
            retry_cap_ms: policy.pass_interval_ms(),
            clock: fill_clock(root),
            interrupt: Mutex::new(None),
            examined: AtomicU64::new(0),
            state: Mutex::new(FillState::default()),
            changed: Condvar::new(),
        })
    }

    /// The writer, in a batch's transaction: the batch could not write its rows (`cause`) where
    /// the extent ended at `through` (`None`: the extent could not be read). Staged until the
    /// batch's commit is known ([`Self::batch_ended`]).
    fn stalled(&self, cause: &GlobalLedgerError, through: Option<u64>) {
        lock(&self.state).staged = Some(LedgerRunFactsLine::Stalled {
            cause: (cause.code(), cause.operation()),
            through,
        });
    }

    /// The writer, once a batch's commit is known, still holding the shared connection: a stall
    /// the batch staged is handed out when the batch `committed`, the first since the extent
    /// stopped as a stall line, and dropped when it did not (its retry is a batch of its own).
    /// Either way the fill is woken: a commit that reported a failure may still have taken
    /// effect, and the fill's next snapshot shows how it ended.
    pub(super) fn batch_ended(&self, committed: bool) {
        let mut state = lock(&self.state);
        let Some(line) = state.staged.take() else {
            return;
        };
        state.pending = true;
        if committed && !state.announced {
            state.announced = true;
            state.reports.push(LedgerRunFactsReport::Line(line));
        }
        self.changed.notify_all();
    }

    fn report(&self, report: LedgerRunFactsReport) {
        lock(&self.state).reports.push(report);
    }

    /// Workflow #468 S2b: the scrub found the index wrong (`finding`, non-fatal). The finding goes
    /// to actingd with the fill's reports; with `reset`, a fill whose thread runs is asked to
    /// reset the index and woken when it waits for a stall. Without it (a read of the database
    /// failed, which says nothing about the index) the index stays as it is and the next pass
    /// checks again. The scrub takes nothing else here, and never the writer's shared connection.
    /// A fill that is not there (it did not start, or it panicked) leaves the index as it is,
    /// until the next open.
    pub(super) fn scrub_found(&self, finding: GlobalLedgerError, reset: bool) {
        let mut state = lock(&self.state);
        state.reports.push(LedgerRunFactsReport::Finding(finding));
        if reset && !state.ended {
            state.reset = true;
            self.changed.notify_all();
        }
    }

    /// Whether a batch could not write its rows since the last call.
    fn take_pending(&self) -> bool {
        std::mem::take(&mut lock(&self.state).pending)
    }

    /// Workflow #468 S2b: whether the scrub asked for a reset since the last call.
    fn take_reset(&self) -> bool {
        std::mem::take(&mut lock(&self.state).reset)
    }

    /// Workflow #468 S2b: whether the scrub asked for a reset the fill has not taken yet.
    fn reset_asked(&self) -> bool {
        lock(&self.state).reset
    }

    /// The extent ends at the head again, as a page's write (or S2b's reset) found under the
    /// writer's shared connection, where no batch commits: the next stop is a new stall line.
    fn caught_up(&self) {
        lock(&self.state).announced = false;
    }

    /// Waits until a batch could not write its rows, the scrub asks for a reset (S2b) or the
    /// ledger closes; whether to go on.
    fn wait_for_stall(&self) -> bool {
        let mut state = lock(&self.state);
        #[cfg(test)]
        {
            state.idle = true;
            self.changed.notify_all();
        }
        while !state.pending && !state.reset && !state.closed {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        #[cfg(test)]
        {
            state.idle = false;
        }
        !state.closed
    }

    fn close(&self) {
        lock(&self.state).closed = true;
        self.changed.notify_all();
    }

    /// The fill's thread ended, or never started.
    fn ended(&self) {
        lock(&self.state).ended = true;
        self.changed.notify_all();
    }
}

/// Workflow #468 S2a: the run index's background fill, which starts and stops with the Runtime's
/// writer (`global.rs`).
pub(in crate::global) struct RunFactsThread {
    shared: Arc<RunFactsShared>,
    /// `None` when the thread did not start (its finding is in the reports).
    thread: Option<JoinHandle<()>>,
}

impl RunFactsThread {
    /// Starts the fill of `database` in pages of `page_rows` records
    /// (`ledger_observer.history_page_rows`). It never fails: a thread that does not start is a
    /// finding.
    pub(in crate::global) fn start(
        shared: Arc<RunFactsShared>,
        database: Arc<RuntimeDatabase>,
        page_rows: usize,
    ) -> Self {
        let fill = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("actingcommand-ledger-run-facts".to_owned())
            .spawn(move || run(&fill, &database, page_rows.max(1)));
        let thread = match spawned {
            Ok(thread) => Some(thread),
            Err(error) => {
                shared.report(LedgerRunFactsReport::Finding(
                    GlobalLedgerError::request(
                        LedgerCode::WriterSpawnFailed.code(),
                        LedgerLocation::LedgerRunFactsFill.location(),
                    )
                    .with_detail(error.to_string()),
                ));
                shared.ended();
                None
            }
        };
        Self { shared, thread }
    }

    /// The lines and findings since the previous call, oldest first.
    pub(in crate::global) fn take_reports(&self) -> Vec<LedgerRunFactsReport> {
        std::mem::take(&mut lock(&self.shared.state).reports)
    }

    /// The rate from the next page on.
    pub(in crate::global) fn set_rows_per_second(&self, rows_per_second: u64) {
        self.shared
            .rows_per_second
            .store(rows_per_second, Ordering::Relaxed);
    }

    /// The close's first half: raises the stop, ends the fill's waits and interrupts its read in
    /// progress. The fill stops within one page and writes nothing after it; the close joins it
    /// after the writer ([`Self::join`]).
    pub(in crate::global) fn stop(&self) {
        let shared = &self.shared;
        shared.stop.raise();
        shared.clock.wake();
        shared.close();
        if let Some(interrupt) = lock(&shared.interrupt).as_ref() {
            interrupt.interrupt();
        }
    }

    /// The close's second half, after [`Self::stop`] and the writer: joins the thread. A panic of
    /// the fill was its finding already, so the close goes on. With `bound` (what is left of the
    /// ledger's close bound) it waits at most that long: a fill still waiting for the writer's
    /// shared connection (a writer whose commit does not end) is left behind, and once it has the
    /// connection it sees the stop and writes nothing.
    pub(in crate::global) fn join(self, bound: Option<Duration>) {
        let Some(thread) = self.thread else {
            return;
        };
        if let Some(bound) = bound {
            let state = lock(&self.shared.state);
            let (state, _) = self
                .shared
                .changed
                .wait_timeout_while(state, bound, |state| !state.ended)
                .unwrap_or_else(PoisonError::into_inner);
            if !state.ended {
                return;
            }
        }
        let _panicked = thread.join();
    }

    /// Tests: the records the fill has looked at.
    #[cfg(test)]
    pub(in crate::global) fn examined(&self) -> u64 {
        self.shared.examined.load(Ordering::Relaxed)
    }

    /// Tests: waits at most `wait` until the fill has nothing to do (it waits for a stall) or its
    /// thread ended; whether it has.
    #[cfg(test)]
    pub(in crate::global) fn wait_settled(&self, wait: Duration) -> bool {
        let state = lock(&self.shared.state);
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, wait, |state| !settled(state))
            .unwrap_or_else(PoisonError::into_inner);
        settled(&state)
    }
}

/// The end of the fill's thread, also when it unwinds from a panic: the panic is a finding
/// (`writer_panicked` of `ledger_run_facts_fill`), and the clock learns that the thread ended.
struct FillEnd<'a>(&'a RunFactsShared);

impl Drop for FillEnd<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0
                .report(LedgerRunFactsReport::Finding(GlobalLedgerError::request(
                    LedgerCode::WriterPanicked.code(),
                    LedgerLocation::LedgerRunFactsFill.location(),
                )));
        }
        self.0.ended();
        self.0.clock.ended();
    }
}

fn run(shared: &RunFactsShared, database: &RuntimeDatabase, page_rows: usize) {
    let _end = FillEnd(shared);
    Fill {
        shared,
        database,
        page_rows,
        connection: None,
        blocked: Blocked::default(),
        working: false,
        direction: None,
        reported: BTreeSet::new(),
        reset_due: false,
    }
    .run();
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Direction {
    /// The gap above the extent, from its end up to the head.
    Up,
    /// The records below the extent, from its start down to 1.
    Down,
}

/// The directions a record that failed stopped until the next open, or the next reset (Workflow
/// #468 S2b), which fills from the head down again.
#[derive(Clone, Copy, Default)]
struct Blocked {
    up: bool,
    down: bool,
}

/// One page: the end of the extent it moves (`through_sequence` up, `from_sequence` down) from
/// `old` to `new`, the rows of the records it read before any that failed, the records it read,
/// and the record that stopped it with its failure.
struct Page {
    direction: Direction,
    old: u64,
    new: u64,
    rows: Vec<(u64, RunFactRow)>,
    examined: u64,
    stopped: Option<(u64, GlobalLedgerError)>,
}

/// What one snapshot of the fill's connection says to do.
enum Plan {
    /// The extent cannot be trusted (missing, malformed or past the head): a finding, and the
    /// fill resets the index at once (Workflow #468 S2b).
    Untrusted(GlobalLedgerError),
    /// Nothing to fill: `complete` when the extent is `1..=head`.
    Idle { complete: bool, head: u64 },
    /// A page to write, with the extent and the head of the snapshot.
    Page {
        page: Page,
        extent: (u64, u64),
        head: u64,
    },
}

/// The extent and the head a page's write transaction left.
struct Settled {
    from: u64,
    through: u64,
    head: u64,
}

/// The fill's thread state.
struct Fill<'a> {
    shared: &'a RunFactsShared,
    database: &'a RuntimeDatabase,
    page_rows: usize,
    /// The read-only connection, kept from page to page; a failed read drops it.
    connection: Option<Connection>,
    blocked: Blocked,
    /// A building line is out and no complete line since.
    working: bool,
    /// The direction of the page in progress, once its snapshot chose one.
    direction: Option<Direction>,
    /// The causes already said: code, operation and direction (`None`: before a snapshot chose
    /// one, or both). A page written in a direction clears that direction's causes and those of
    /// none.
    reported: BTreeSet<(&'static str, &'static str, Option<Direction>)>,
    /// Workflow #468 S2b: the index is to be reset before the next page (the scrub asked, or the
    /// fill found its extent untrusted); it stays due while the reset fails.
    reset_due: bool,
}

impl Fill<'_> {
    /// Pages until the stop. A page starts no earlier than the one before plus the records it
    /// looked at, at the rate in effect after it; with nothing to do the fill waits for a stall;
    /// a failed page is tried again after a wait that doubles up to the cap. A failure met after
    /// the stop was raised is the stop's (its read was interrupted) and is not a finding.
    fn run(&mut self) {
        let shared = self.shared;
        let clock = &*shared.clock;
        let mut due = clock.now_ms();
        let mut retry = None;
        loop {
            clock.wait_until(due, &shared.stop);
            if shared.stop.is_raised() {
                return;
            }
            let started = clock.now_ms();
            match self.step() {
                Ok(Some(examined)) => {
                    retry = None;
                    let rate = shared.rows_per_second.load(Ordering::Relaxed).max(1);
                    due = started.saturating_add(examined.saturating_mul(1_000).div_ceil(rate));
                }
                Ok(None) => {
                    retry = None;
                    if !shared.wait_for_stall() {
                        return;
                    }
                    due = clock.now_ms();
                }
                Err(error) => {
                    if shared.stop.is_raised() {
                        return;
                    }
                    self.connection = None;
                    self.found(&error, None);
                    let wait = self.retry_wait(retry);
                    retry = Some(wait);
                    due = started.saturating_add(wait);
                }
            }
        }
    }

    /// The wait before a failed page is tried again: one page's pace at the rate in effect, then
    /// twice the wait before, at most `scrub_pass_interval_ms`, at least 1 ms.
    fn retry_wait(&self, last: Option<u64>) -> u64 {
        let rate = self.shared.rows_per_second.load(Ordering::Relaxed).max(1);
        let first = u64::try_from(self.page_rows)
            .unwrap_or(u64::MAX)
            .saturating_mul(1_000)
            .div_ceil(rate);
        last.map_or(first, |last| last.saturating_mul(2))
            .min(self.shared.retry_cap_ms)
            .max(1)
    }

    /// One page, if there is one: the records it looked at; `None` when there is nothing to do. An
    /// error is a read or a write that failed (tried again); a record that fails stops its
    /// direction, with its finding.
    fn step(&mut self) -> GlobalLedgerResult<Option<u64>> {
        let operation = LedgerLocation::LedgerRunFactsFill.location();
        self.direction = None;
        // Workflow #468 S2b: the index is reset first (a failed reset is a failed write, tried
        // again), and a new building line is said for what is filled after it. It is filled from
        // the head down again, also in a direction a record had stopped: that record stops it
        // again, with its finding.
        if self.shared.take_reset() {
            self.reset_due = true;
        }
        if self.reset_due {
            if !reset(self.shared, self.database)? {
                return Ok(Some(0));
            }
            self.reset_due = false;
            self.working = false;
            self.blocked = Blocked::default();
        }
        // A batch could not write its rows: the writer holds the shared connection through its
        // commit, so once the fill has had it, the snapshot below shows that batch.
        if self.shared.take_pending() {
            drop(shared_connection(self.shared, self.database)?);
        }
        let mut connection = match self.connection.take() {
            Some(connection) => connection,
            None => self.database.read_snapshot_connection(operation)?,
        };
        *lock(&self.shared.interrupt) = Some(connection.get_interrupt_handle());
        let planned = plan(
            self.shared,
            self.database,
            &mut connection,
            self.blocked,
            self.page_rows,
            &mut self.direction,
        );
        *lock(&self.shared.interrupt) = None;
        let planned = planned?;
        self.connection = Some(connection);
        match planned {
            // Workflow #468 S2b: its finding, then the reset the scrub's finding asks for, at the
            // next step.
            Plan::Untrusted(error) => {
                self.found(&error, None);
                self.reset_due = true;
                Ok(Some(0))
            }
            Plan::Idle { complete, head } => {
                // A stall line out is not cleared here, by a snapshot a batch may have failed
                // after; only a page's write clears it (`write_page`), or a reset (S2b).
                if complete && self.working {
                    self.shared
                        .report(LedgerRunFactsReport::Line(LedgerRunFactsLine::Complete {
                            head,
                        }));
                }
                self.working = false;
                Ok(None)
            }
            Plan::Page {
                page,
                extent: (from, through),
                head,
            } => {
                if !self.working {
                    self.working = true;
                    self.shared
                        .report(LedgerRunFactsReport::Line(LedgerRunFactsLine::Building {
                            from,
                            through,
                            head,
                        }));
                }
                if self.shared.stop.is_raised() {
                    return Ok(Some(0));
                }
                if page.new != page.old || !page.rows.is_empty() {
                    let Some(settled) = write_page(self.shared, self.database, &page)? else {
                        return Ok(Some(0));
                    };
                    // A page written in this direction: its failures are over and the next one
                    // is said again, as are those met before a snapshot chose a direction.
                    let written = page.direction;
                    self.reported
                        .retain(|(_, _, said)| said.is_some_and(|said| said != written));
                    if settled.from == 1 && settled.through == settled.head {
                        self.working = false;
                        self.shared.report(LedgerRunFactsReport::Line(
                            LedgerRunFactsLine::Complete { head: settled.head },
                        ));
                    }
                }
                if let Some((sequence, error)) = &page.stopped {
                    match page.direction {
                        Direction::Up => self.blocked.up = true,
                        Direction::Down => self.blocked.down = true,
                    }
                    self.found(error, Some(*sequence));
                }
                self.shared
                    .examined
                    .fetch_add(page.examined, Ordering::Relaxed);
                Ok(Some(page.examined))
            }
        }
    }

    /// A failure of the fill, said once per cause (its code and operation) in the direction of
    /// the page in progress.
    fn found(&mut self, cause: &GlobalLedgerError, sequence: Option<u64>) {
        if self
            .reported
            .insert((cause.code(), cause.operation(), self.direction))
        {
            self.shared
                .report(LedgerRunFactsReport::Finding(fill_finding(cause, sequence)));
        }
    }
}

/// The fill's non-fatal finding about `cause` (at the record `sequence`, when a record failed):
/// `ledger_index_mismatch` of `ledger_run_facts_fill`.
fn fill_finding(cause: &GlobalLedgerError, sequence: Option<u64>) -> GlobalLedgerError {
    let mut detail = "table=ledger_run_facts".to_owned();
    if let Some(sequence) = sequence {
        detail.push_str(&format!(" sequence={sequence}"));
    }
    detail.push_str(&format!(
        " cause={} cause_operation={}",
        cause.code(),
        cause.operation()
    ));
    if let Some(cause_detail) = cause.detail() {
        detail.push_str(&format!("; {cause_detail}"));
    }
    detail.push_str("; phase=run_facts_fill");
    GlobalLedgerError::request(
        LedgerCode::LedgerIndexMismatch.code(),
        LedgerLocation::LedgerRunFactsFill.location(),
    )
    .with_detail(detail)
}

/// One snapshot of the fill's own connection, in one read transaction: the head, the extent, and
/// the next page with its records read, authenticated and derived. `chosen` gets the page's
/// direction as soon as the snapshot chose it, so that a failure after it is that direction's.
fn plan(
    shared: &RunFactsShared,
    database: &RuntimeDatabase,
    connection: &mut Connection,
    blocked: Blocked,
    page_rows: usize,
    chosen: &mut Option<Direction>,
) -> GlobalLedgerResult<Plan> {
    let read = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let planned = plan_in(shared, database, &read, blocked, page_rows, chosen)?;
    read.commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(planned)
}

/// [`plan`] in its read transaction: the gap above the extent first, then the records below it.
fn plan_in(
    shared: &RunFactsShared,
    database: &RuntimeDatabase,
    read: &Connection,
    blocked: Blocked,
    page_rows: usize,
    chosen: &mut Option<Direction>,
) -> GlobalLedgerResult<Plan> {
    let head = read_head(read, LedgerLocation::LedgerRunFactsFill.location())?;
    let (from, through) = match read_extent(read) {
        Ok(Some(extent)) if extent_fits(extent, head) => extent,
        Ok(stored) => return Ok(Plan::Untrusted(untrusted_extent(stored, head))),
        Err(error) if error.code() == LedgerCode::LedgerIndexMismatch.as_str() => {
            return Ok(Plan::Untrusted(error));
        }
        Err(error) => return Err(error),
    };
    let (direction, range, old) = if through < head && !blocked.up {
        (Direction::Up, (through, head), through)
    } else if from > 1 && !blocked.down {
        (Direction::Down, (1, from), from)
    } else {
        return Ok(Plan::Idle {
            complete: from == 1 && through == head,
            head,
        });
    };
    *chosen = Some(direction);
    let (sequences, bound) = select_page(read, direction, range, page_rows)?;
    let (rows, stopped) = derive(database, read, &sequences, direction)?;
    shared.clock.chunk_read();
    // A record that failed: the extent stops right before it.
    let new = match (&stopped, direction) {
        (Some((sequence, _)), Direction::Up) => sequence.saturating_sub(1),
        (Some((sequence, _)), Direction::Down) => sequence.saturating_add(1),
        (None, _) => bound,
    };
    Ok(Plan::Page {
        page: Page {
            direction,
            old,
            new,
            rows,
            examined: u64::try_from(sequences.len()).unwrap_or(u64::MAX),
            stopped,
        },
        extent: (from, through),
        head,
    })
}

/// `ledger_index_mismatch` of `verify_ledger_run_facts` for the extent `stored` at `head`.
fn untrusted_extent(stored: Option<(u64, u64)>, head: u64) -> GlobalLedgerError {
    mismatch(
        LedgerLocation::VerifyLedgerRunFacts.location(),
        match stored {
            Some((from, through)) => format!(
                "table=ledger_run_facts_extent from_sequence={from} through_sequence={through} head_sequence={head}"
            ),
            None => format!("table=ledger_run_facts_extent extent=none head_sequence={head}"),
        },
    )
}

/// The head of the meta row; a row not of that shape is `ledger_meta_mismatch` of `operation`
/// (the fill's, or the scrub's check, S2b).
fn read_head(connection: &Connection, operation: Location) -> GlobalLedgerResult<u64> {
    let rows = read_rows_bound(connection, READ_HEAD, &[], None, &mut 0, false)?;
    match rows.as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Integer(head)] => Ok(decode(*head)),
            _ => Err(failure(LedgerCode::LedgerMetaMismatch.code(), operation)),
        },
        _ => Err(failure(LedgerCode::LedgerMetaMismatch.code(), operation)),
    }
}

/// The records of one page that can give a row, ascending, and the bound the page covers to: up
/// (`low < sequence <= high`), the highest sequence it covers (`high` when the range has no more
/// such records); down (`low <= sequence < high`), the lowest (`low` likewise). Each type is read
/// in the type index with a sequence bound, ordered and limited there; the page is the first
/// `rows` of their union, so every such record between the range's start and the bound is in it.
fn select_page(
    connection: &Connection,
    direction: Direction,
    (low, high): (u64, u64),
    rows: usize,
) -> GlobalLedgerResult<(Vec<u64>, u64)> {
    let sql = match direction {
        Direction::Up => SELECT_UP,
        Direction::Down => SELECT_DOWN,
    };
    let limit = SqlValue::Integer(i64::try_from(rows).unwrap_or(i64::MAX));
    let mut selected = Vec::new();
    for event_type in RUN_FACT_TYPES {
        let values = [
            SqlValue::Text(views::key(event_type)?),
            integer(low),
            integer(high),
            limit.clone(),
        ];
        for row in read_rows_bound(connection, sql, &values, None, &mut 0, false)? {
            let [SqlValue::Integer(sequence)] = row.as_slice() else {
                return Err(failure(
                    LedgerCode::InvalidEventInteger.code(),
                    LedgerLocation::LedgerRunFactsFill.location(),
                ));
            };
            selected.push(decode(*sequence));
        }
    }
    let end = match direction {
        Direction::Up => {
            selected.sort_unstable();
            high
        }
        Direction::Down => {
            selected.sort_unstable_by(|left, right| right.cmp(left));
            low
        }
    };
    let bound = if selected.len() >= rows {
        selected.truncate(rows);
        selected.last().copied().unwrap_or(end)
    } else {
        end
    };
    selected.sort_unstable();
    Ok((selected, bound))
}

/// A page's rows, in the direction's order, and the record that stopped it with its failure.
type Derived = (Vec<(u64, RunFactRow)>, Option<(u64, GlobalLedgerError)>);

/// The rows of the records `sequences` (ascending), each read and authenticated on its own with
/// its link and artifact rows, as a history page reads them, in the direction's order up to the
/// first that fails (its authentication, its link or artifact rows, or its row). An error is a
/// read that failed, also a read of the database inside a record's authentication (its
/// predecessor's hash): `ledger_sqlite_failed` says nothing about the record.
fn derive(
    database: &RuntimeDatabase,
    connection: &Connection,
    sequences: &[u64],
    direction: Direction,
) -> GlobalLedgerResult<Derived> {
    let mut rows = Vec::new();
    if sequences.is_empty() {
        return Ok((rows, None));
    }
    let values = sequences
        .iter()
        .map(|sequence| integer(*sequence))
        .collect::<Vec<_>>();
    let placeholders = vec!["?"; values.len()].join(",");
    let [records_sql, links_sql, artifacts_sql] = record_statements(&placeholders);
    let mut reader = RowReader::new(database, connection, None);
    let mut records = by_sequence(read_rows_bound(
        connection,
        &records_sql,
        &values,
        None,
        &mut reader.bytes,
        true,
    )?);
    let mut links = by_sequence(read_rows_bound(
        connection,
        &links_sql,
        &values,
        None,
        &mut reader.bytes,
        false,
    )?);
    let mut artifacts = by_sequence(read_rows_bound(
        connection,
        &artifacts_sql,
        &values,
        None,
        &mut reader.bytes,
        false,
    )?);
    let order = match direction {
        Direction::Up => sequences.to_vec(),
        Direction::Down => sequences.iter().rev().copied().collect(),
    };
    for (index, sequence) in order.into_iter().enumerate() {
        let derived = (|| -> GlobalLedgerResult<Option<RunFactRow>> {
            let Some(row) = records
                .remove(&sequence)
                .and_then(|mut stored| stored.pop())
            else {
                return Err(failure(
                    LedgerCode::LedgerRecordMissing.code(),
                    LedgerLocation::LedgerRunFactsFill.location(),
                ));
            };
            #[cfg(test)]
            read_fault(database.root())?;
            let (event, expected_links, expected_artifacts) =
                reader.authenticate(row, index + 1)?;
            let stored_links = links.remove(&sequence).unwrap_or_default();
            let stored_artifacts = artifacts.remove(&sequence).unwrap_or_default();
            if stored_links.as_slice() != std::slice::from_ref(&expected_links)
                || stored_artifacts != expected_artifacts
            {
                return Err(failure(
                    LedgerCode::LedgerIndexMismatch.code(),
                    LedgerLocation::VerifySqliteRelations.location(),
                ));
            }
            #[cfg(test)]
            underivable(database.root(), sequence)?;
            run_fact(&event)
        })();
        match derived {
            Ok(Some(fact)) => rows.push((sequence, fact)),
            Ok(None) => {}
            // A read that failed is tried again; only a record that does not decode, verify,
            // match its projection or give its row stops the fill right before it.
            Err(error) if error.code() == LedgerCode::LedgerSqliteFailed.as_str() => {
                return Err(error);
            }
            Err(error) => return Ok((rows, Some((sequence, error)))),
        }
    }
    Ok((rows, None))
}

/// Rows by the sequence in their first column; a row without one is left out (its record then
/// reads as missing or mismatched).
fn by_sequence(rows: Vec<SqlRow>) -> BTreeMap<u64, Vec<SqlRow>> {
    let mut grouped: BTreeMap<u64, Vec<SqlRow>> = BTreeMap::new();
    for row in rows {
        if let Some(SqlValue::Integer(sequence)) = row.first() {
            grouped.entry(decode(*sequence)).or_default().push(row);
        }
    }
    grouped
}

/// A page's rows and its end of the extent moved from `old` to `new`, in one short transaction on
/// the writer's shared connection, in which no record is read: no batch commits while it runs.
/// The head and the extent it leaves are read in it, so whether the gap above the extent is closed
/// is decided where no batch can commit after the head it read; so is the stall line out cleared
/// there, before the connection is let go. `None`: the stop was raised while the fill waited for
/// the connection, or (Workflow #468 S2b) the scrub asked for a reset since the page was read:
/// nothing is written, and the next step resets the index, so the page never goes into the
/// extent the reset leaves.
fn write_page(
    shared: &RunFactsShared,
    database: &RuntimeDatabase,
    page: &Page,
) -> GlobalLedgerResult<Option<Settled>> {
    let operation = LedgerLocation::LedgerRunFactsFill.location();
    let mut connection = shared_connection(shared, database)?;
    if shared.stop.is_raised() || shared.reset_asked() {
        return Ok(None);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, operation))?;
    let written = (|| -> GlobalLedgerResult<Settled> {
        for (sequence, fact) in &page.rows {
            insert_fact(&transaction, *sequence, fact)?;
        }
        let (sql, column) = match page.direction {
            Direction::Up => (MOVE_EXTENT, "through_sequence"),
            Direction::Down => (MOVE_FROM, "from_sequence"),
        };
        let changed = transaction
            .execute(
                sql,
                params_from_iter([integer(page.new), integer(page.old)]),
            )
            .map_err(|error| sql_error(error, operation))?;
        if changed != 1 {
            return Err(mismatch(
                operation,
                format!("table=ledger_run_facts_extent {column}={}", page.old),
            ));
        }
        let head = read_head(&transaction, operation)?;
        let Some((from, through)) = read_extent(&transaction)? else {
            return Err(mismatch(
                operation,
                "table=ledger_run_facts_extent".to_owned(),
            ));
        };
        Ok(Settled {
            from,
            through,
            head,
        })
    })();
    match written {
        Ok(settled) => {
            transaction
                .commit()
                .map_err(|error| sql_error(error, operation))?;
            // Still holding the shared connection: no batch has committed since the head read
            // above, so a batch that fails from here on finds no stall line out.
            if settled.through == settled.head {
                shared.caught_up();
            }
            drop(connection);
            Ok(Some(settled))
        }
        Err(error) => Err(error.with_close_result(
            transaction
                .rollback()
                .map_err(|error| sql_error(error, operation)),
        )),
    }
}

/// Workflow #468 S2b: the fill's reset of the index, as the open resets an untrusted extent: in one
/// short transaction on the writer's shared connection, in which the head is read, every row goes
/// and the extent becomes `head + 1..=head`; from there the fill fills down and the batches extend
/// it upwards. The extent then ends at the head, as a page's write that caught up leaves it, so
/// the next stop is a new stall line. `false`: the stop was raised while the fill waited for the
/// connection, and nothing is written.
fn reset(shared: &RunFactsShared, database: &RuntimeDatabase) -> GlobalLedgerResult<bool> {
    let operation = LedgerLocation::LedgerRunFactsFill.location();
    let mut connection = shared_connection(shared, database)?;
    if shared.stop.is_raised() {
        return Ok(false);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, operation))?;
    let cleared = read_head(&transaction, operation)
        .and_then(|head| clear_index(&transaction, head, operation));
    match cleared {
        Ok(_) => {
            transaction
                .commit()
                .map_err(|error| sql_error(error, operation))?;
            shared.caught_up();
            drop(connection);
            Ok(true)
        }
        Err(error) => Err(error.with_close_result(
            transaction
                .rollback()
                .map_err(|error| sql_error(error, operation)),
        )),
    }
}

/// The writer's shared connection, which the fill waits for behind a batch in progress.
fn shared_connection<'a>(
    shared: &RunFactsShared,
    database: &'a RuntimeDatabase,
) -> GlobalLedgerResult<MutexGuard<'a, Connection>> {
    shared.clock.shared_connection();
    database
        .connection(LedgerLocation::LedgerRunFactsFill.location())
        .map_err(GlobalLedgerError::from)
}

// ---------------------------------------------------------------------------------------------
// Workflow #468 S2b: the checks of the scrub and of `ledger-maintenance verify --full`.

/// A record the scrub authenticated whose row it derived, or whose derivation failed: its
/// sequence and [`run_fact`]'s answer (records that give no row are not kept).
pub(super) type DerivedFact = (u64, GlobalLedgerResult<RunFactRow>);

/// The scrub, in the read transaction of one chunk, after it authenticated the records `after <
/// sequence <= read`, whose rows `derived` holds, ascending. In the same transaction it reads the
/// head and the extent, which must fit the head (the fill and the batches move the extent all the
/// time, so the extent a pass read at its start would be old); then the table's rows of the
/// records inside the extent, read by its key with both bounds, must be the rows `derived` gives
/// those records. Records outside the extent are not compared. A row missing, one too many or one
/// not the same, or an extent it cannot read or trust, is `ledger_index_mismatch` of
/// `verify_ledger_run_facts` with the first sequence that differs, or the extent, in its detail.
/// A read of the database that fails is its `ledger_sqlite_failed`, which says nothing about the
/// index. `root` is the state root's (tests: a read fault armed there).
pub(super) fn check_chunk(
    root: &Path,
    connection: &Connection,
    (after, read): (u64, u64),
    derived: &[DerivedFact],
) -> GlobalLedgerResult<()> {
    check_fault(root)?;
    let head = read_head(connection, LedgerLocation::VerifyLedgerRunFacts.location())?;
    let (from, through) = match read_extent(connection)? {
        Some(extent) if extent_fits(extent, head) => extent,
        stored => return Err(untrusted_extent(stored, head)),
    };
    let low = after.max(from.saturating_sub(1));
    let high = read.min(through);
    if low >= high {
        return Ok(());
    }
    let mut expected = Vec::new();
    for (sequence, fact) in derived {
        if low < *sequence && *sequence <= high {
            let fact = fact.as_ref().map_err(|error| underived(*sequence, error))?;
            expected.push(fact_values(*sequence, fact));
        }
    }
    compare(&expected, &stored_rows(connection, low, high)?)
}

/// The stored rows of the records `low < sequence <= high`, ascending, by the table's key.
fn stored_rows(connection: &Connection, low: u64, high: u64) -> GlobalLedgerResult<Vec<SqlRow>> {
    read_rows_bound(
        connection,
        SELECT_FACTS,
        &[integer(low), integer(high)],
        None,
        &mut 0,
        false,
    )
}

/// A stored row's sequence, when its first column holds one.
fn sequence_of(row: &[SqlValue]) -> Option<u64> {
    match row.first() {
        Some(SqlValue::Integer(sequence)) => Some(decode(*sequence)),
        _ => None,
    }
}

/// The rows `expected` (as the table stores them, ascending) equal `stored`; otherwise
/// `ledger_index_mismatch` of `verify_ledger_run_facts` naming the first sequence that differs: a
/// row missing, one too many or one not the same.
fn compare(expected: &[SqlRow], stored: &[SqlRow]) -> GlobalLedgerResult<()> {
    let mut wanted = expected.iter();
    let mut found = stored.iter();
    loop {
        match (wanted.next(), found.next()) {
            (None, None) => return Ok(()),
            (Some(want), Some(row)) if want == row => {}
            (want, row) => {
                let first = want
                    .into_iter()
                    .chain(row)
                    .filter_map(|differing| sequence_of(differing.as_slice()))
                    .min();
                return Err(mismatch(
                    LedgerLocation::VerifyLedgerRunFacts.location(),
                    match first {
                        Some(sequence) => format!("table=ledger_run_facts sequence={sequence}"),
                        None => "table=ledger_run_facts".to_owned(),
                    },
                ));
            }
        }
    }
}

/// A record inside the extent whose row cannot be derived: no batch or page moves the extent over
/// such a record, so its row cannot be right.
fn underived(sequence: u64, error: &GlobalLedgerError) -> GlobalLedgerError {
    mismatch(
        LedgerLocation::VerifyLedgerRunFacts.location(),
        format!(
            "table=ledger_run_facts sequence={sequence} cause={} cause_operation={}",
            error.code(),
            error.operation()
        ),
    )
}

/// The scrub's non-fatal finding about the run index from what [`check_chunk`] returned for the
/// chunk after `after`: `ledger_index_mismatch` of `verify_ledger_run_facts`, its detail what and
/// where (and the cause's code and operation when it is another failure), `after_sequence=<after>`
/// and `phase=scrub`.
pub(super) fn scrub_finding(error: &GlobalLedgerError, after: u64) -> GlobalLedgerError {
    let mut detail = if error.code() == LedgerCode::LedgerIndexMismatch.as_str() {
        error
            .detail()
            .unwrap_or("table=ledger_run_facts")
            .to_owned()
    } else {
        let mut cause = format!(
            "table=ledger_run_facts cause={} cause_operation={}",
            error.code(),
            error.operation()
        );
        if let Some(cause_detail) = error.detail() {
            cause.push_str(&format!("; {cause_detail}"));
        }
        cause
    };
    detail.push_str(&format!("; after_sequence={after}; phase=scrub"));
    GlobalLedgerError::request(
        LedgerCode::LedgerIndexMismatch.code(),
        LedgerLocation::VerifyLedgerRunFacts.location(),
    )
    .with_detail(detail)
}

/// What `ledger-maintenance verify --full` read of the run index in its snapshot: the extent and
/// the rows inside it.
pub(super) struct StoredRunFacts {
    extent: (u64, u64),
    rows: Vec<SqlRow>,
}

/// The extent and the rows inside it, in the caller's read transaction; `None` for a root without
/// the extent table or without its row, which is not checked.
pub(super) fn read_stored(connection: &Connection) -> GlobalLedgerResult<Option<StoredRunFacts>> {
    let operation = LedgerLocation::VerifyLedgerRunFacts.location();
    let tables: i64 = connection
        .query_row(EXTENT_TABLE, [], |row| row.get(0))
        .map_err(|error| sql_error(error, operation))?;
    if tables == 0 {
        return Ok(None);
    }
    let Some(extent) = read_extent(connection)? else {
        return Ok(None);
    };
    Ok(Some(StoredRunFacts {
        extent,
        rows: stored_rows(connection, extent.0.saturating_sub(1), extent.1)?,
    }))
}

/// `ledger-maintenance verify --full`: the extent fits the head of `events` (the whole verified
/// ledger), and the rows inside it are the rows [`run_fact`] gives its records. A difference is
/// `ledger_index_mismatch` of `verify_ledger_run_facts` with the first sequence that differs. The
/// tool writes nothing: the Runtime's fill resets the index.
pub(super) fn verify_stored(
    events: &[PersistedEvent],
    stored: &StoredRunFacts,
) -> GlobalLedgerResult<()> {
    let head = events.last().map_or(0, PersistedEvent::sequence);
    if !extent_fits(stored.extent, head) {
        return Err(untrusted_extent(Some(stored.extent), head));
    }
    let (from, through) = stored.extent;
    let mut expected = Vec::new();
    for event in events {
        let sequence = event.sequence();
        if !(from..=through).contains(&sequence) {
            continue;
        }
        if let Some(fact) = run_fact(event).map_err(|error| underived(sequence, &error))? {
            expected.push(fact_values(sequence, &fact));
        }
    }
    compare(&expected, &stored.rows)
}

/// The fill's clock: the process's.
#[cfg(not(any(test, feature = "test-hooks")))]
fn fill_clock(_root: &Path) -> Arc<dyn LedgerScrubClock> {
    process_clock()
}

/// Tests: the clock a gate armed for `root` names, else the process's. Workflow #468 S4b: also for
/// the tests of other crates (`test-hooks`), whose Runtime's writer's fill a gate holds.
#[cfg(any(test, feature = "test-hooks"))]
fn fill_clock(root: &Path) -> Arc<dyn LedgerScrubClock> {
    lock(gated_clocks())
        .iter()
        .find(|(gated, _)| gated == root)
        .map(|(_, clock)| Arc::clone(clock))
        .unwrap_or_else(process_clock)
}

/// Tests: the roots whose fill runs on a clock of the test's, with that clock.
#[cfg(any(test, feature = "test-hooks"))]
type GatedClocks = Mutex<Vec<(std::path::PathBuf, Arc<dyn LedgerScrubClock>)>>;

#[cfg(any(test, feature = "test-hooks"))]
fn gated_clocks() -> &'static GatedClocks {
    static CLOCKS: std::sync::OnceLock<GatedClocks> = std::sync::OnceLock::new();
    CLOCKS.get_or_init(Default::default)
}

/// Tests: while armed for a state root, the run index fill of a writer opened there runs on the
/// test's clock (a `SteppingScrubClock` of its own, never the scrub's). Workflow #468 S4b: also
/// for the tests of other crates (`test-hooks`): a Runtime host's test holds its fill so that the
/// index stays as the test left it.
#[cfg(any(test, feature = "test-hooks"))]
pub struct LedgerRunFactsClockGate {
    root: std::path::PathBuf,
}

#[cfg(any(test, feature = "test-hooks"))]
impl LedgerRunFactsClockGate {
    /// Arms the gate for `state_root`, an existing directory.
    pub fn arm(state_root: &Path, clock: Arc<dyn LedgerScrubClock>) -> std::io::Result<Self> {
        let root = state_root.canonicalize()?;
        lock(gated_clocks()).push((root.clone(), clock));
        Ok(Self { root })
    }
}

#[cfg(any(test, feature = "test-hooks"))]
impl Drop for LedgerRunFactsClockGate {
    fn drop(&mut self) {
        lock(gated_clocks()).retain(|(gated, _)| *gated != self.root);
    }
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

/// Tests: the roots whose fill meets failed reads in its records' authentication, with how many
/// are left.
#[cfg(test)]
type ReadFaults = Mutex<Vec<(std::path::PathBuf, usize)>>;

#[cfg(test)]
fn read_faults() -> &'static ReadFaults {
    static FAULTS: std::sync::OnceLock<ReadFaults> = std::sync::OnceLock::new();
    FAULTS.get_or_init(Default::default)
}

/// Tests: the authentication of a record the fill of `root` reads fails as a read of the
/// database does on an I/O error, while a gate armed there has failures left.
#[cfg(test)]
fn read_fault(root: &Path) -> GlobalLedgerResult<()> {
    let mut faults = lock(read_faults());
    let Some(left) = faults
        .iter_mut()
        .find_map(|(armed, left)| (armed.as_path() == root && *left > 0).then_some(left))
    else {
        return Ok(());
    };
    *left -= 1;
    Err(sql_error(
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
            None,
        ),
        LedgerLocation::ReadSqliteRow.location(),
    ))
}

/// Tests: while armed for a state root, the next `failures` records the run index fill of a writer
/// there authenticates meet a failed read of the database (`ledger_sqlite_failed` of
/// `read_sqlite_row`), as the read of a record's predecessor hash would on an I/O error.
#[cfg(test)]
pub(crate) struct LedgerRunFactsReadFaultGate {
    root: std::path::PathBuf,
}

#[cfg(test)]
impl LedgerRunFactsReadFaultGate {
    /// Arms the gate for `state_root`, an existing directory.
    pub(crate) fn arm(state_root: &Path, failures: usize) -> std::io::Result<Self> {
        let root = state_root.canonicalize()?;
        lock(read_faults()).push((root.clone(), failures));
        Ok(Self { root })
    }
}

#[cfg(test)]
impl Drop for LedgerRunFactsReadFaultGate {
    fn drop(&mut self) {
        lock(read_faults()).retain(|(armed, _)| *armed != self.root);
    }
}

/// Workflow #468 S2b, tests: the roots whose scrub meets failed reads in its checks of the run
/// index, with how many are left.
#[cfg(test)]
fn check_faults() -> &'static ReadFaults {
    static FAULTS: std::sync::OnceLock<ReadFaults> = std::sync::OnceLock::new();
    FAULTS.get_or_init(Default::default)
}

/// Tests: the scrub's check of a chunk of `root` fails as a read of the database does on an I/O
/// error, while a gate armed there has failures left.
#[cfg(test)]
fn check_fault(root: &Path) -> GlobalLedgerResult<()> {
    let mut faults = lock(check_faults());
    let Some(left) = faults
        .iter_mut()
        .find_map(|(armed, left)| (armed.as_path() == root && *left > 0).then_some(left))
    else {
        return Ok(());
    };
    *left -= 1;
    Err(sql_error(
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_IOERR),
            None,
        ),
        LedgerLocation::ReadSqliteRow.location(),
    ))
}

#[cfg(not(test))]
fn check_fault(_root: &Path) -> GlobalLedgerResult<()> {
    Ok(())
}

/// Workflow #468 S2b, tests: while armed for a state root, the next `failures` checks of a chunk
/// the scrub of a writer there makes of the run index meet a failed read of the database
/// (`ledger_sqlite_failed` of `read_sqlite_row`), as a read of the head, the extent or the rows
/// would on an I/O error.
#[cfg(test)]
pub(crate) struct LedgerRunFactsCheckFaultGate {
    root: std::path::PathBuf,
}

#[cfg(test)]
impl LedgerRunFactsCheckFaultGate {
    /// Arms the gate for `state_root`, an existing directory.
    pub(crate) fn arm(state_root: &Path, failures: usize) -> std::io::Result<Self> {
        let root = state_root.canonicalize()?;
        lock(check_faults()).push((root.clone(), failures));
        Ok(Self { root })
    }
}

#[cfg(test)]
impl Drop for LedgerRunFactsCheckFaultGate {
    fn drop(&mut self) {
        lock(check_faults()).retain(|(armed, _)| *armed != self.root);
    }
}

/// Workflow #468 S2b, tests: the records, by state root and sequence, whose row the run index fill
/// cannot derive.
#[cfg(test)]
type Underivable = Mutex<Vec<(std::path::PathBuf, u64)>>;

#[cfg(test)]
fn underivable_records() -> &'static Underivable {
    static RECORDS: std::sync::OnceLock<Underivable> = std::sync::OnceLock::new();
    RECORDS.get_or_init(Default::default)
}

/// Tests: the fill of `root` cannot derive the row of the record at `sequence` while a gate is
/// armed for it, as [`run_fact`] fails for an identifier without a canonical text.
#[cfg(test)]
fn underivable(root: &Path, sequence: u64) -> GlobalLedgerResult<()> {
    if lock(underivable_records())
        .iter()
        .any(|(armed, at)| armed.as_path() == root && *at == sequence)
    {
        return Err(failure(
            LedgerCode::InvalidEventQueryValue.code(),
            LedgerLocation::EncodeLedgerQuery.location(),
        ));
    }
    Ok(())
}

/// Workflow #468 S2b, tests: while armed for a state root, the run index fill of a writer there
/// cannot derive the row of the record at `sequence`, which its authentication (and the scrub's)
/// passes: it fails as [`run_fact`] does for an identifier that has no canonical text, which no
/// record the writer appends has.
#[cfg(test)]
pub(crate) struct LedgerRunFactsUnderivableGate {
    root: std::path::PathBuf,
    sequence: u64,
}

#[cfg(test)]
impl LedgerRunFactsUnderivableGate {
    /// Arms the gate for `state_root`, an existing directory.
    pub(crate) fn arm(state_root: &Path, sequence: u64) -> std::io::Result<Self> {
        let root = state_root.canonicalize()?;
        lock(underivable_records()).push((root.clone(), sequence));
        Ok(Self { root, sequence })
    }
}

#[cfg(test)]
impl Drop for LedgerRunFactsUnderivableGate {
    fn drop(&mut self) {
        lock(underivable_records())
            .retain(|(armed, at)| *armed != self.root || *at != self.sequence);
    }
}
