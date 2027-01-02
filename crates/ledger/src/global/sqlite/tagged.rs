// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #422 LN-2 (`contracts/ledger-observer.md` §11.5 step 1): the `state` rows of the
//! index table under key prefixes, each with the stored hash of the record its sequence names.
//! Workflow #285 (step 2): the publication of a fact that stands before its latest record.

use super::super::GlobalLedgerResult;
use super::super::index::instance_fact_state_key;
use super::super::tagged::StateIndexRow;
use super::point_read::{RECORD_OF_EVENT, first_value, sequence};
use super::{RowReader, SqlValue, decode, encode, sql_error, views};
use crate::codes::LedgerLocation;
use crate::fact::{LedgerEventMetadata, LedgerEventRead};
use actingcommand_contract::{EventPayload, EventType, FactInvalidationEventData, FactPayload};
use actingcommand_runtime_database::RuntimeDatabase;

/// The last record of a type between two sequences, by the type index alone.
pub(super) const LAST_BETWEEN: &str = "SELECT sequence FROM ledger_events INDEXED BY ledger_view_index_type_v1 WHERE event_type=?1 AND sequence>?2 AND sequence<?3 ORDER BY sequence DESC LIMIT 1";

pub(super) fn state_index_rows(
    database: &RuntimeDatabase,
    prefixes: &[String],
) -> GlobalLedgerResult<Vec<StateIndexRow>> {
    let operation = LedgerLocation::LedgerIndexRows.location();
    let connection = database.connection(operation)?;
    let mut statement = connection
        .prepare(
            "SELECT i.sequence, i.key, i.event_id, i.value_sha256, e.record_sha256 FROM ledger_index i LEFT JOIN ledger_events e ON e.sequence = i.sequence WHERE i.role = 'state' AND substr(i.key, 1, length(?1)) = ?1",
        )
        .map_err(|error| sql_error(error, operation))?;
    let mut rows = Vec::new();
    for prefix in prefixes {
        let selected = statement
            .query_map(rusqlite::params![prefix], |row| {
                Ok(StateIndexRow {
                    sequence: decode(row.get(0)?),
                    key: row.get(1)?,
                    event_id: row.get(2)?,
                    value_sha256: row.get(3)?,
                    record_sha256: row.get(4)?,
                })
            })
            .map_err(|error| sql_error(error, operation))?;
        for row in selected {
            rows.push(row.map_err(|error| sql_error(error, operation))?);
        }
    }
    Ok(rows)
}

/// The sequence of the newer reading of the fact `key` that its latest record hides, `ended` at
/// `invalidated_at` (`DurableStorage::overtaken_publication`).
///
/// A newer one was written after what ended the older reading, and no other publication between it and
/// `ended`, so only the last `fact.published` between the two can be it. Mostly there is none, and no
/// record is read. Where what ended the older reading was reclaimed, the last one before `ended` is
/// looked at: one that is gone itself was no key's last, and so not this key's either. For the same
/// reason a start does not need one that does not publish the key, and the log of the records it read
/// (`ledger_observer.start_read_log_path`) does not count it.
pub(super) fn overtaken_publication(
    database: &RuntimeDatabase,
    key: &str,
    invalidated_at: u64,
    ended: &FactInvalidationEventData,
) -> GlobalLedgerResult<Option<u64>> {
    let connection = database.connection(LedgerLocation::LedgerIndexRows.location())?;
    let trigger = [SqlValue::Text(views::key(ended.invalidated_by_event_id)?)];
    let trigger = sequence(first_value(&connection, RECORD_OF_EVENT, &trigger)?)?.unwrap_or(0);
    let between = [
        SqlValue::Text(views::key(EventType::FactPublished)?),
        SqlValue::Integer(encode(trigger)),
        SqlValue::Integer(encode(invalidated_at)),
    ];
    let Some(published) = sequence(first_value(&connection, LAST_BETWEEN, &between)?)? else {
        return Ok(None);
    };
    let mut reader = RowReader::new(database, &connection, None);
    reader.noted = false;
    let mut newer = false;
    reader.read_chunks(
        &[],
        published.saturating_sub(1),
        published,
        false,
        &mut |event: LedgerEventMetadata| -> GlobalLedgerResult<bool> {
            if let EventPayload::Fact(FactPayload::Published(publication)) = event.payload() {
                newer = publication.records().any(|record| {
                    record.source_snapshot_id != ended.source_snapshot_id
                        && instance_fact_state_key(&record.scope, &record.key) == key
                });
            }
            Ok(true)
        },
    )?;
    Ok(newer.then_some(published))
}
