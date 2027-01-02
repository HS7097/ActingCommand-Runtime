// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 (since 0.12.206; `contracts/ledger-store.md`, "Ledger holds"): where a time stands
//! among the ledger's records and where a run's records lie, each found by a few point reads on a
//! read-only connection of its own, whatever the ledger's length.
//!
//! - **A time** ([`sequence_at`]) is found by halving the sequences: one record's time a step, about
//!   25 of them in a ledger of thirty million records. The time index is never walked: it is ordered by
//!   time, and everything after a time is most of a history.
//! - **Times may step back.** A record's time is taken before its sequence, so neighbours can lie a
//!   little out of order, and a clock can be set back. The halving then ends at one of the places where
//!   the time is crossed, not at all of them: a caller that wants every record of a span of time takes
//!   some records more at both ends.
//! - **A run** ([`run_span`]) is its first and its last record by the run's link index, and the first
//!   application one of its records names.
//! - **A record that may be gone** ([`record_side`], Workflow #285 R3, `contracts/ledger-observer.md`
//!   §11.12) is looked up by its event id. One that is not there was reclaimed; on which side of a
//!   sequence it lay then follows when only one side has reclaimed records. Where neither side has one
//!   the record was lost, which is damage. From where on the facts can be told in such a ledger is one
//!   value of its state ([`facts_kept_from`]).
//!
//! No record is authenticated here: what is read decides what is left where it is, or whether a fact is
//! told at an earlier position. No failure of these reads is fatal.

use super::reclaimed::Reclaimed;
use super::{
    RECLAIMED_FORMAT_VERSION, decode, encode, failure, format_version, read_rows_bound, sql_error,
    views,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::Location;
use actingcommand_contract::{EventId, InstanceId, RunId};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior, types::Value as SqlValue};

const OPERATION: Location = LedgerLocation::LedgerPointRead.location();

// The statements; each is held to the plan rule (`plan_check`) by the gate.
const HEAD: &str = "SELECT head_sequence FROM ledger_meta WHERE singleton=1";
// The first record from a sequence on: the one at it, unless the ledger has none there.
const RECORD_FROM: &str = "SELECT sequence,timestamp_unix_ms FROM ledger_events NOT INDEXED WHERE sequence>=?1 ORDER BY sequence LIMIT 1";
const FIRST_OF_RUN: &str = "SELECT sequence FROM ledger_links INDEXED BY ledger_links_run WHERE run_id=?1 ORDER BY sequence LIMIT 1";
const LAST_OF_RUN: &str = "SELECT sequence FROM ledger_links INDEXED BY ledger_links_run WHERE run_id=?1 ORDER BY sequence DESC LIMIT 1";
const INSTANCE_OF_RUN: &str = "SELECT instance_id FROM ledger_links INDEXED BY ledger_links_run WHERE run_id=?1 AND instance_id IS NOT NULL ORDER BY sequence LIMIT 1";
// The event id is unique: its own index has the sequence.
pub(super) const RECORD_OF_EVENT: &str = "SELECT sequence FROM ledger_events WHERE event_id=?1";
// The one row of a table that only a ledger with reclaimed records has.
const FACTS_KEPT_FROM: &str =
    "SELECT facts_before_sequence FROM ledger_reclaim_state WHERE singleton=1";

/// Tests: every statement of these reads on the tables every ledger has, for the plan check.
#[cfg(test)]
pub(super) const STATEMENTS: [&str; 6] = [
    HEAD,
    RECORD_FROM,
    FIRST_OF_RUN,
    LAST_OF_RUN,
    INSTANCE_OF_RUN,
    RECORD_OF_EVENT,
];

/// Where a time stands in the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerSequenceAt {
    /// A record no later than the time whose next record is later: the last such record wherever the
    /// ledger's times never step back. 0 when the record the search ended at, the first, is later.
    pub sequence: u64,
    /// The ledger's head when this was read.
    pub head_sequence: u64,
    /// How many records' times were read.
    pub records_read: u32,
}

/// Where a run's records lie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerRunSpan {
    pub first_sequence: u64,
    pub last_sequence: u64,
    /// The application the first of its records that names one names.
    pub instance_id: Option<InstanceId>,
}

/// On which side of a position a record lies that may be gone (`GlobalLedger::record_side`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerRecordSide {
    /// At the position or before it.
    Through,
    /// After it.
    After,
    /// The record was reclaimed, as records on both sides were: nothing tells on which it lay.
    Unknown,
}

fn unreadable() -> GlobalLedgerError {
    failure(LedgerCode::InvalidSqliteValue.code(), OPERATION)
}

/// `read` in one read transaction on a connection of its own to `database`; its failure is its
/// caller's, never the Runtime's.
pub(super) fn reading<T>(
    database: &RuntimeDatabase,
    read: impl FnOnce(&Connection) -> GlobalLedgerResult<T>,
) -> GlobalLedgerResult<T> {
    let in_one_snapshot = || -> GlobalLedgerResult<T> {
        let mut connection = database.read_snapshot_connection(OPERATION)?;
        let snapshot = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|error| sql_error(error, OPERATION))?;
        let value = read(&snapshot)?;
        snapshot
            .commit()
            .map_err(|error| sql_error(error, OPERATION))?;
        Ok(value)
    };
    in_one_snapshot().map_err(|mut error| {
        error.terminal = false;
        error
    })
}

/// The last of the sequences `1..=head` whose record is no later than `at_unix_ms`, by halving, and how
/// many records were read for it. `record_from` gives the first record from a sequence on and its time.
fn halve(
    head: u64,
    at_unix_ms: u64,
    mut record_from: impl FnMut(u64) -> GlobalLedgerResult<Option<(u64, u64)>>,
) -> GlobalLedgerResult<(u64, u32)> {
    // `no_later` is a record no later than the time, or 0; every record from `later` on is taken for
    // later, and so are those the ledger does not have before the one that was found later.
    let (mut no_later, mut later) = (0_u64, head.saturating_add(1));
    let mut read = 0_u32;
    while later - no_later > 1 {
        let middle = no_later + (later - no_later) / 2;
        read = read.saturating_add(1);
        match record_from(middle)? {
            Some((sequence, time)) if sequence < later && time <= at_unix_ms => no_later = sequence,
            _ => later = middle,
        }
    }
    Ok((no_later, read))
}

/// Where `at_unix_ms` stands among the records of `database` (`GlobalLedger::sequence_at`).
pub(in crate::global) fn sequence_at(
    database: &RuntimeDatabase,
    at_unix_ms: u64,
) -> GlobalLedgerResult<LedgerSequenceAt> {
    reading(database, |connection| {
        let head_sequence = connection
            .query_row(HEAD, [], |row| row.get::<_, i64>(0))
            .map(decode)
            .map_err(|error| sql_error(error, OPERATION))?;
        let mut statement = connection
            .prepare(RECORD_FROM)
            .map_err(|error| sql_error(error, OPERATION))?;
        let (sequence, records_read) = halve(head_sequence, at_unix_ms, |from| {
            match statement.query_row([encode(from)], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            }) {
                Ok((sequence, time)) => Ok(Some((decode(sequence), decode(time)))),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(error) => Err(sql_error(error, OPERATION)),
            }
        })?;
        Ok(LedgerSequenceAt {
            sequence,
            head_sequence,
            records_read,
        })
    })
}

/// Where the records of `run_id` lie in `database` (`GlobalLedger::run_span`).
pub(in crate::global) fn run_span(
    database: &RuntimeDatabase,
    run_id: RunId,
) -> GlobalLedgerResult<Option<LedgerRunSpan>> {
    reading(database, |connection| run_span_on(connection, run_id))
}

/// Where the records of `run_id` lie, on a connection in a transaction of the caller's; `None` when
/// the ledger has none of it.
pub(super) fn run_span_on(
    connection: &Connection,
    run_id: RunId,
) -> GlobalLedgerResult<Option<LedgerRunSpan>> {
    let run = [SqlValue::Text(views::key(run_id)?)];
    let one = |sql: &str| first_value(connection, sql, &run);
    let Some(first_sequence) = sequence(one(FIRST_OF_RUN)?)? else {
        return Ok(None);
    };
    let last_sequence = sequence(one(LAST_OF_RUN)?)?.ok_or_else(unreadable)?;
    let instance_id = match one(INSTANCE_OF_RUN)? {
        None => None,
        Some(SqlValue::Text(text)) => Some(
            serde_json::from_value(serde_json::Value::String(text)).map_err(|_| unreadable())?,
        ),
        Some(_) => return Err(unreadable()),
    };
    Ok(Some(LedgerRunSpan {
        first_sequence,
        last_sequence,
        instance_id,
    }))
}

/// The first column of the first row `sql` selects.
pub(super) fn first_value(
    connection: &Connection,
    sql: &str,
    values: &[SqlValue],
) -> GlobalLedgerResult<Option<SqlValue>> {
    let rows = read_rows_bound(connection, sql, values, None, &mut 0, false)?;
    Ok(rows
        .into_iter()
        .next()
        .and_then(|row| row.into_iter().next()))
}

/// The sequence a statement gave, if it gave a row.
pub(super) fn sequence(value: Option<SqlValue>) -> GlobalLedgerResult<Option<u64>> {
    match value {
        Some(SqlValue::Integer(value)) => Ok(Some(decode(value))),
        None => Ok(None),
        Some(_) => Err(unreadable()),
    }
}

/// From which position on the facts can be told in the ledger of `database`
/// (`GlobalLedger::facts_kept_from`).
pub(in crate::global) fn facts_kept_from(
    database: &RuntimeDatabase,
) -> GlobalLedgerResult<Option<u64>> {
    reading(database, |connection| {
        if format_version(connection)? != RECLAIMED_FORMAT_VERSION {
            return Ok(None);
        }
        match first_value(connection, FACTS_KEPT_FROM, &[])? {
            Some(SqlValue::Null) => Ok(Some(0)),
            Some(value) => sequence(Some(value)),
            None => Err(unreadable()),
        }
    })
}

/// On which side of `position` the record `event_id` of `database` lies, which lies between the
/// records `after` and `before` (`GlobalLedger::record_side`). `sequence_discontinuity` when it is not
/// there and none between them is recorded as reclaimed.
pub(in crate::global) fn record_side(
    database: &RuntimeDatabase,
    event_id: &EventId,
    (after, before): (u64, u64),
    position: u64,
) -> GlobalLedgerResult<LedgerRecordSide> {
    reading(database, |connection| {
        let event = [SqlValue::Text(views::key(event_id)?)];
        if let Some(stored) = sequence(first_value(connection, RECORD_OF_EVENT, &event)?)? {
            return Ok(if stored <= position {
                LedgerRecordSide::Through
            } else {
                LedgerRecordSide::After
            });
        }
        let mut reclaimed = Reclaimed::of(database, connection);
        let through = reclaimed.any((after.saturating_add(1), position))?;
        let later = reclaimed.any((position.saturating_add(1), before.saturating_sub(1)))?;
        match (through, later) {
            (true, false) => Ok(LedgerRecordSide::Through),
            (false, true) => Ok(LedgerRecordSide::After),
            (true, true) => Ok(LedgerRecordSide::Unknown),
            (false, false) => Err(failure(LedgerCode::SequenceDiscontinuity.code(), OPERATION)),
        }
    })
}

/// Tests: the halving alone, over given times: the record it ends at and how many were read.
#[cfg(test)]
pub(super) fn halve_for_test(times: &[u64], at_unix_ms: u64) -> (u64, u32) {
    halve(times.len() as u64, at_unix_ms, |from| {
        Ok(usize::try_from(from - 1)
            .ok()
            .and_then(|index| times.get(index))
            .map(|time| (from, *time)))
    })
    .expect("no read fails")
}
