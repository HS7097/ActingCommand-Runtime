// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R2: a ledger with reclaimed records, made by hand. What writes one in production
//! (`reclaim::build`, R4) leaves out only what a plan lets go, so the readers that tell a reclaimed
//! record from a lost one are held against what this file leaves behind, which can be any record.
//! Test hooks only. Its rows have the segments of the build of this crate that writes them
//! (`SEGMENT_RECORDS`): to the build another crate links, a row of this crate's unit tests is one of a
//! wrong length, which cannot be trusted. A test of such a crate's reads writes them there.

use super::super::{FORMAL_FORMAT_VERSION, sql_error};
use super::{
    RECLAIMED_FORMAT_VERSION, SCHEMA, SEGMENT_BYTES, Stored, count_set, encode, failure, first_of,
    format_version, integrity_tag, read_rows_bound, segment_of,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::Location;
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior, params_from_iter, types::Value as SqlValue};
use std::collections::BTreeMap;

const OPERATION: Location = LedgerLocation::MaintainLedger.location();
/// The rule version and the time of the rows this file writes.
const RULE_VERSION: u64 = 1;
const AT_UNIX_MS: u64 = 1_752_147_200_000;

/// What becomes of the records a test names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReclaimForTest {
    /// Their rows are gone and their sequences recorded, as a reclaimed record leaves it.
    Reclaimed,
    /// Their rows are gone and nothing says so: damage. The ledger keeps the format it has.
    Lost,
    /// Their sequences are recorded and their rows are there all the same: damage.
    Kept,
}

fn sql(error: rusqlite::Error) -> GlobalLedgerError {
    sql_error(error, OPERATION)
}

/// Does with the records at `sequences` of the formal ledger of `database` as `outcome` says, in one
/// transaction on the shared connection, between the writer's commits when it has one. `Reclaimed` and
/// `Kept` first make the ledger one of format 3, unless it is one, also when no sequence is named;
/// `Lost` leaves it the format it has, as real damage does. A record goes with its link, artifact and
/// frame index rows. One that is not there is `ledger_record_missing`.
pub fn reclaim_for_test(
    database: &RuntimeDatabase,
    sequences: &[u64],
    outcome: ReclaimForTest,
) -> GlobalLedgerResult<()> {
    let mut connection = database.connection(OPERATION)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql)?;
    if outcome != ReclaimForTest::Lost && format_version(&transaction)? == FORMAL_FORMAT_VERSION {
        transaction.execute_batch(SCHEMA).map_err(sql)?;
        transaction
            .execute(
                "INSERT INTO ledger_reclaim_state (singleton,generation,rule_version) VALUES (1,1,?1)",
                [RULE_VERSION as i64],
            )
            .map_err(sql)?;
        transaction
            .pragma_update(None, "user_version", RECLAIMED_FORMAT_VERSION)
            .map_err(sql)?;
    }
    if outcome != ReclaimForTest::Kept {
        for sequence in sequences {
            remove(&transaction, *sequence)?;
        }
    }
    if outcome != ReclaimForTest::Lost {
        record(database, &transaction, sequences)?;
    }
    transaction.commit().map_err(sql)
}

/// Names `sequence` as the last one whose fact records may have been reclaimed, in a ledger that is of
/// format 3 already; which ones are gone is left to [`reclaim_for_test`].
pub fn reclaim_facts_through_for_test(
    database: &RuntimeDatabase,
    sequence: u64,
) -> GlobalLedgerResult<()> {
    let changed = database
        .connection(OPERATION)?
        .execute(
            "UPDATE ledger_reclaim_state SET facts_before_sequence=?1 WHERE singleton=1",
            [encode(sequence)],
        )
        .map_err(sql)?;
    if changed != 1 {
        return Err(failure(LedgerCode::LedgerRecordMissing.code(), OPERATION));
    }
    Ok(())
}

fn remove(connection: &Connection, sequence: u64) -> GlobalLedgerResult<()> {
    for table in ["ledger_artifacts", "ledger_links", "ledger_frame_refs"] {
        connection
            .execute(
                &format!("DELETE FROM {table} WHERE sequence=?1"),
                [encode(sequence)],
            )
            .map_err(sql)?;
    }
    let removed = connection
        .execute(
            "DELETE FROM ledger_events WHERE sequence=?1",
            [encode(sequence)],
        )
        .map_err(sql)?;
    if removed != 1 {
        return Err(failure(LedgerCode::LedgerRecordMissing.code(), OPERATION));
    }
    Ok(())
}

/// Sets the bits of `sequences`, beside those set before.
fn record(
    database: &RuntimeDatabase,
    connection: &Connection,
    sequences: &[u64],
) -> GlobalLedgerResult<()> {
    let mut segments: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for sequence in sequences {
        let segment = segment_of(*sequence);
        segments
            .entry(segment)
            .or_default()
            .push(sequence - first_of(segment));
    }
    for (segment, marked) in segments {
        let key = [SqlValue::Integer(segment as i64)];
        let stored = read_rows_bound(connection, super::READ_SEGMENT, &key, None, &mut 0, false)?
            .pop()
            .map_or(Stored::Nothing, |row| Stored::of(database, segment, row));
        let mut bits = match stored {
            Stored::Bits { bits, .. } => bits,
            Stored::Nothing | Stored::Unreadable(_) => vec![0; SEGMENT_BYTES],
        };
        for index in marked {
            bits[(index / 8) as usize] |= 1_u8 << (index % 8);
        }
        let records = count_set(&bits);
        let tag = integrity_tag(
            database,
            segment,
            &bits,
            (records, RULE_VERSION, AT_UNIX_MS),
        );
        connection
            .execute(
                "INSERT OR REPLACE INTO ledger_reclaimed (segment,bits,records,rule_version,at_unix_ms,integrity_tag) VALUES (?1,?2,?3,?4,?5,?6)",
                params_from_iter([
                    SqlValue::Integer(segment as i64),
                    SqlValue::Blob(bits),
                    SqlValue::Integer(records as i64),
                    SqlValue::Integer(RULE_VERSION as i64),
                    SqlValue::Integer(encode(AT_UNIX_MS)),
                    SqlValue::Text(tag),
                ]),
            )
            .map_err(sql)?;
    }
    Ok(())
}
