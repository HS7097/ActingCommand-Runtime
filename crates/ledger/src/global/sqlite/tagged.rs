// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #422 LN-2 (`contracts/ledger-observer.md` §11.5 step 1): the `state` rows of the
//! index table under key prefixes, each with the stored hash of the record its sequence names.
//! Workflow #285 (step 2): the publication of a fact that stands before its latest record.

use super::super::GlobalLedgerResult;
use super::super::index::instance_fact_state_key;
use super::super::tagged::StateIndexRow;
use super::point_read::{RECORD_OF_EVENT, first_value, sequence};
use super::{RowReader, SqlValue, decode, encode, sequence_discontinuity, sql_error, views};
use crate::codes::LedgerLocation;
use crate::fact::{LedgerEventMetadata, LedgerEventRead};
use actingcommand_contract::{
    EventPayload, EventType, FactInvalidationEventData, FactPayload, is_adjustment_invalidation,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::Connection;

/// The last record of a type between two sequences, by the type index alone.
pub(super) const LAST_BETWEEN: &str = "SELECT sequence FROM ledger_events INDEXED BY ledger_view_index_type_v1 WHERE event_type=?1 AND sequence>?2 AND sequence<?3 ORDER BY sequence DESC LIMIT 1";

/// The `state` rows under `prefixes` (`DurableStorage::state_index_rows`). The statement has no order to
/// sort its rows by, so SQLite looks up each row's record as that row is asked for, and `each_row` is
/// called in step with that.
pub(super) fn state_index_rows(
    database: &RuntimeDatabase,
    prefixes: &[String],
    each_row: &dyn Fn(),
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
            each_row();
        }
    }
    Ok(rows)
}

/// The `fact.published` a start looks at beside `ended`, the `fact.invalidated` at `invalidated_at` that
/// is the latest record of its key, to see whether it holds a newer reading of that key; `None` where it
/// looks at none.
///
/// Every publication first writes each `fact.invalidated` that is due, so at most one lies between what
/// ended the older reading and `ended`, and the newer reading can only be in that one: the last
/// `fact.published` between the two. Mostly there is none, and no record is read. Where what ended the
/// older reading was reclaimed, the last one before `ended` is looked at: one that is gone itself was no
/// key's last, and so not this key's either.
///
/// Before an adjustment's `fact.invalidated` no newer reading of its key can stand, so none is looked
/// for, whatever other keys' publications lie there: the host writes it in one hold of its fact write
/// gate, which every publication takes, and only while the reading it ends is the key's newest. One of a
/// `task.step_finished` that the reading lists looks the same, and there is none before it either: the
/// host writes the step and then this record in one hold of the gate, and after a stop between the two it
/// writes it before it publishes anything.
///
/// A reclaim keeps exactly this record (`LedgerReclaimRule::LookedAtByStart`), which mostly is an old one
/// of another key, so that a start reads nothing that is gone. Both ask here and nowhere else: whoever
/// changes what is looked at changes that rule, and `reclaim::plan::RULE_VERSION` goes up with it.
pub(super) fn publication_looked_at(
    connection: &Connection,
    invalidated_at: u64,
    ended: &FactInvalidationEventData,
) -> GlobalLedgerResult<Option<u64>> {
    if is_adjustment_invalidation(ended) {
        return Ok(None);
    }
    let trigger = [SqlValue::Text(views::key(ended.invalidated_by_event_id)?)];
    let trigger = sequence(first_value(connection, RECORD_OF_EVENT, &trigger)?)?.unwrap_or(0);
    let between = [
        SqlValue::Text(views::key(EventType::FactPublished)?),
        SqlValue::Integer(encode(trigger)),
        SqlValue::Integer(encode(invalidated_at)),
    ];
    sequence(first_value(connection, LAST_BETWEEN, &between)?)
}

/// The sequence of the newer reading of the fact `key` that its latest record hides, `ended` at
/// `invalidated_at` (`DurableStorage::overtaken_publication`): that of the publication a start looks at
/// there ([`publication_looked_at`]), when it is one of this key under another snapshot.
pub(super) fn overtaken_publication(
    database: &RuntimeDatabase,
    key: &str,
    invalidated_at: u64,
    ended: &FactInvalidationEventData,
) -> GlobalLedgerResult<Option<u64>> {
    let connection = database.connection(LedgerLocation::LedgerIndexRows.location())?;
    let Some(published) = publication_looked_at(&connection, invalidated_at, ended)? else {
        return Ok(None);
    };
    let mut reader = RowReader::new(database, &connection, None);
    let mut newer = false;
    let read = reader.read_chunks(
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
    // The type index names it, so its row must be there: that it is not says nothing of the key.
    if read != published {
        return Err(
            sequence_discontinuity().with_detail(format!("sequence={published} key={key:?}"))
        );
    }
    Ok(newer.then_some(published))
}
