// SPDX-License-Identifier: AGPL-3.0-only

//! Candidate durable medium. Typed semantics remain in EventStore/GlobalLedger.

use super::history::{
    HistorySelection, LabRelations, LinkSet, PolicyTaskRuns, ScopeExtent, dispatched_task_id,
};
use super::index::{IndexChange, IndexRows};
use super::projection::{EventIndexes, LAB_ANCHOR_SOURCE, LAB_ANCHOR_TYPE, LabKeys};
use super::read_only::check_read_budget;
use super::read_work::ReadWork;
use super::retention::{LedgerOpenTiming, elapsed_ms};
use super::retention::{PageProofs, ReplayedRecords, RetentionIndex};
use super::storage::{
    DurableStorage, EventStore, ReadBack, ReplayedPage, UniqueJsonValue, WriterOwnership,
    increment_sequence,
};
use super::{
    GlobalLedgerConfig, GlobalLedgerError, GlobalLedgerReadOnlyConfig, GlobalLedgerResult,
    LedgerProjectViewCount, LedgerProjectViewObservation, MAX_QUERY_PAGE_EVENTS,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::{
    PersistedEvent,
    fact::{LedgerEventMetadata, LedgerEventRead, StoredEventRecord},
};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Code, IoKind, Location};
use actingcommand_contract::{
    EventId, EventQuery, EventType, GLOBAL_EVENT_SCHEMA_VERSION, LedgerMaterialReadState,
    LedgerReadScope, LedgerReadSource, LedgerView, ProjectedArtifactReference, ProjectionProfile,
    RecoveryReason, RunId, RuntimeEventQueryPage, RuntimeEventQueryPageRequest,
    VerifiedArtifactReference,
};
use actingcommand_runtime_database::{
    CommitSync, RuntimeDatabase, RuntimeDatabaseError, RuntimeTransaction,
};
use rusqlite::{
    Connection, TransactionBehavior, params_from_iter,
    types::{Value as SqlValue, ValueRef},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod release_source;
// LN-1 (Workflow #422): the scale harness's synthetic ledger commits its batches here.
#[cfg(any(test, feature = "test-hooks"))]
pub(super) mod synthetic;
// LN-9 (#422, LEAN-L §6): the paced background scrub of the whole chain.
pub(super) mod scrub;
// The write-ahead log's background copy into the database file, off the commits (the production
// stop of 2026-12-27).
pub(super) mod wal_checkpoint;
// #422 LN-7c R (final-query.md §3): the frame index links of payload-only pointers.
pub(super) mod frame_refs;
// Workflow #468 S1 (ledger-observer.md §11.9): the run index, written with each batch.
pub(super) mod run_facts;
// Workflow #285 M1 (ledger-observer.md §11.10): the records and bytes of each event type, counted as
// they are written.
pub(super) mod usage_tally;
// Workflow #285 R2 (ledger-observer.md §11.12): the sequences whose records were reclaimed, which a
// reader that wants every record tells from the lost ones.
pub(super) mod reclaimed;
// Workflow #285 (ledger-store.md, "Ledger holds"): where a time stands among the records and where a
// run's lie, by point reads.
pub(super) mod point_read;
// Workflow #285 R9a (ledger-observer.md §11.12): what was reclaimed of a run's records, for the readers
// that show a run.
pub(super) mod reclaimed_runs;
// Workflow #468 S4a (global-ledger-query.md): a `QueryRuns` page chosen by the run index.
mod query_runs;
// #422 LN-7c Q (final-query.md §1): the frame cleaner's ledger query.
pub(super) mod frame_query;
// #422 RB-1: the reader pool's Lab relations, built once in the background and read forward.
pub(super) mod lab_relations;
// #422 LN-OFF-1: the bounded offline snapshot of `GlobalLedger::open_metadata`.
mod offline;
// Since 0.12.205: the reads of a report that answers by its deadline with what it read
// (`actingd suspended`).
pub(super) mod report_read;
// Workflow #285 R1 (`contracts/ledger-maintenance.md`): what a reclaim would let go; it only reads.
pub(super) mod reclaim;
mod tagged;
mod views;
pub(super) use offline::{OfflineReads, SqliteViewSnapshot, archive_segment, usage};
use reclaimed::Reclaimed;
pub use release_source::*;

// Interface anchor `ledger` (contracts/component-interfaces.md): raise its revision in
// distribution/windows/component-interfaces.json when older readers can no longer read this.
// Ledger revision 3 (Workflow #378 A3): SQLite format 2 (`user_version` 2).
const FORMAL_FORMAT_VERSION: i64 = 2;
/// Workflow #285 R2 (`contracts/ledger-observer.md` §11.12): format 2 with the four tables of the
/// reclaimed records beside the ledger's own (`reclaimed`); a ledger has the number and the tables,
/// or neither. This build reads such a ledger, and only `ledger-maintenance reclaim-build` writes one
/// (Workflow #285 R4), into a folder beside the state root and without the key, where no Runtime can
/// open it; so the anchor's revision is not raised for it: no older reader can meet one. It is raised
/// at the latest in the version that can put a ledger of this format in the place of a Runtime's own,
/// which is a later one than the first that writes such a file. Once one is in use an older build refuses it
/// (`ledger_schema_incomplete`), and the installer, which compares the revisions and never looks at a
/// ledger's format, keeps that build out by the revision alone.
const RECLAIMED_FORMAT_VERSION: i64 = 3;
/// The format v0.11 wrote (ledger revision 2). A database whose ledger tables exist under it is
/// refused with `ledger_format_unsupported` after reading only its format and before any ledger
/// row is read or written, and the Runtime's start refuses it before its owner journal or writer
/// lock; there is no compatibility path (Workflow #378 A3, model section 8.1).
const UNSUPPORTED_FORMAT_VERSION: i64 = 1;
const SCHEMA: &str = "actingcommand.sqlite-ledger.v1";
const INTEGER_ENCODING: &str = "ordered-u64-v1";
const EVENT_COLUMNS: &str = "sequence,event_id,timestamp_unix_ms,event_type,severity,sensitivity,origin_source,origin_module,origin_actor,payload_schema,canonical_record,record_sha256,previous_record_sha256,integrity_tag";
const LINK_COLUMNS: &str = "sequence,instance_id,request_id,correlation_id,causation_id,task_id,run_id,lease_id,frame_id,action_id,recognition_id";
const ARTIFACT_COLUMNS: &str = "sequence,ordinal,artifact_id,kind,run_id,frame_id,correlation_id,object_key,media_type,byte_count,sha256,created_at_unix_ms,producer,retention_class,redaction_state";
const META_COLUMNS: &str = "singleton,schema_version,next_sequence,head_sequence,head_record_sha256,storage_backend,migration_id,cutover_state,integer_encoding,integrity_tag,migration_record";
type SqlRow = Vec<SqlValue>;
type ReadBudget = Option<(u64, usize, Instant)>;

/// Checks an already verified opaque fact against its rows in the caller's transaction:
/// the stored row is authenticated by hash, tag and predecessor, its index, link and
/// artifact rows must match the fact, and so must its stored record (payload and schema
/// version included): equal canonical bytes accept, otherwise the strictly decoded stored
/// record must equal the fact's. Re-serialization alone never rejects a row. Workflow #285 R2: a
/// predecessor recorded as reclaimed leaves the hash the row was chained with, which its tag covers;
/// one that is missing otherwise is `ledger_record_missing`.
/// This synchronous read borrows the existing owner; it does not lock, commit, append,
/// or read artifact bytes. Full-ledger recovery remains the source of the input fact.
pub fn verify_transaction_event(
    database: &RuntimeDatabase,
    transaction: &RuntimeTransaction<'_, '_>,
    event: &PersistedEvent,
) -> GlobalLedgerResult<()> {
    verify_transaction_row(database, transaction, event).map(|_| ())
}

/// `verify_transaction_event`, returning the authenticated stored row's record hash.
fn verify_transaction_row(
    database: &RuntimeDatabase,
    transaction: &RuntimeTransaction<'_, '_>,
    event: &PersistedEvent,
) -> GlobalLedgerResult<String> {
    const OPERATION: Location = LedgerLocation::VerifyTransactionEvent.location();
    if !transaction.belongs_to(database) {
        return Err(failure(
            LedgerCode::LedgerTransactionOwnerMismatch.code(),
            OPERATION,
        ));
    }
    let connection = transaction.sql();
    refuse_unsupported_format(connection)?;
    let meta = read_meta(connection)?;
    let marker = SqliteMarker::parse(&meta)?;
    if !marker.fits(format_version(connection)?) {
        return Err(failure(
            LedgerCode::LedgerFormatMarkerMismatch.code(),
            OPERATION,
        ));
    }
    let (
        Some(SqlValue::Integer(next)),
        Some(SqlValue::Integer(head)),
        Some(SqlValue::Text(head_hash)),
    ) = (meta.get(2), meta.get(3), meta.get(4))
    else {
        return Err(failure(LedgerCode::LedgerMetaMismatch.code(), OPERATION));
    };
    let head = decode(*head);
    if head == 0
        || decode(*next) != increment_sequence(head)?
        || meta != meta_row_with_marker(database, decode(*next), head, Some(head_hash), &marker)
    {
        return Err(failure(LedgerCode::LedgerMetaMismatch.code(), OPERATION));
    }
    if event.sequence() == 0 || event.sequence() > head {
        return Err(failure(LedgerCode::LedgerRecordMissing.code(), OPERATION));
    }
    let sequence = encode(event.sequence());
    let mut bytes = 0;
    let rows = read_rows(
        connection,
        &format!("SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence={sequence}"),
        None,
        &mut bytes,
        true,
    )?;
    let [row] = rows.as_slice() else {
        return Err(failure(LedgerCode::LedgerRecordMissing.code(), OPERATION));
    };
    let previous = if event.sequence() == 1 {
        None
    } else {
        let previous_sequence = encode(event.sequence() - 1);
        let rows = read_rows(
            connection,
            &format!("SELECT record_sha256 FROM ledger_events WHERE sequence={previous_sequence}"),
            None,
            &mut bytes,
            true,
        )?;
        match rows.as_slice() {
            [row] => match row.as_slice() {
                [SqlValue::Text(hash)] => Some(hash.clone()),
                _ => return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION)),
            },
            // Workflow #285 R2: a reclaimed predecessor; the row's own tag covers the hash it was
            // chained with.
            [] => {
                let predecessor = event.sequence() - 1;
                Reclaimed::of(database, connection).require((predecessor, predecessor), || {
                    failure(LedgerCode::LedgerRecordMissing.code(), OPERATION)
                })?;
                match row.get(12) {
                    Some(SqlValue::Text(hash)) => Some(hash.clone()),
                    _ => return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION)),
                }
            }
            _ => return Err(failure(LedgerCode::LedgerRecordMissing.code(), OPERATION)),
        }
    };
    let Some(SqlValue::Blob(stored)) = row.get(10) else {
        return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION));
    };
    let expected = StoredEventRecord::from_event(event);
    let projected = project_stored_bytes(database, &expected, stored.clone(), previous.as_deref())?;
    if *row != projected.event || (event.sequence() == head && projected.hash != *head_hash) {
        return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION));
    }
    let links = read_rows(
        connection,
        &format!("SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence={sequence}"),
        None,
        &mut bytes,
        true,
    )?;
    let artifact_limit = event.artifacts().len().saturating_add(1);
    let artifacts = read_rows(
        connection,
        &format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence={sequence} ORDER BY ordinal LIMIT {artifact_limit}"
        ),
        None,
        &mut bytes,
        false,
    )?;
    if links != vec![projected.links] || artifacts != projected.artifacts {
        return Err(failure(LedgerCode::LedgerIndexMismatch.code(), OPERATION));
    }
    // Canonical bytes are a sufficient condition only; a non-canonical stored row (an
    // older shape of the same value) is compared as its strictly decoded record.
    let canonical = serde_json::to_vec(&expected).map_err(|error| {
        GlobalLedgerError::json(
            LedgerCode::EventSerializationFailed.code(),
            OPERATION,
            &error,
        )
    })?;
    if canonical != *stored {
        let value = serde_json::from_slice::<UniqueJsonValue>(stored)
            .map_err(|error| {
                GlobalLedgerError::json(LedgerCode::CorruptLedgerRecord.code(), OPERATION, &error)
            })?
            .0;
        let decoded: StoredEventRecord = serde_json::from_value(value).map_err(|error| {
            GlobalLedgerError::json(LedgerCode::CorruptLedgerRecord.code(), OPERATION, &error)
        })?;
        if decoded != expected {
            return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION));
        }
    }
    database.note_read_row(event.sequence());
    Ok(projected.hash)
}

#[derive(Clone)]
struct SqliteMarker {
    state: &'static str,
    migration: Option<Box<actingcommand_contract::LedgerMigrationRecord>>,
    material: Option<String>,
}

impl SqliteMarker {
    fn candidate() -> Self {
        Self {
            state: "candidate",
            migration: None,
            material: None,
        }
    }
    fn empty() -> Self {
        Self {
            state: "ready",
            migration: None,
            material: None,
        }
    }
    fn migrated(
        record: &actingcommand_contract::LedgerMigrationRecord,
    ) -> GlobalLedgerResult<Self> {
        record.validate().map_err(|error| {
            failure(
                error.code(),
                LedgerLocation::ValidateCutoverMarker.location(),
            )
        })?;
        Ok(Self {
            state: "ready",
            migration: Some(Box::new(record.clone())),
            material: Some(serde_json::to_string(record).map_err(|error| {
                GlobalLedgerError::json(
                    LedgerCode::InvalidCutoverMarker.code(),
                    LedgerLocation::EncodeCutoverMarker.location(),
                    &error,
                )
            })?),
        })
    }
    fn parse(row: &SqlRow) -> GlobalLedgerResult<Self> {
        let marker = match (row.get(7), row.get(10)) {
            (Some(SqlValue::Text(state)), Some(SqlValue::Null)) if state == "candidate" => {
                Self::candidate()
            }
            (Some(SqlValue::Text(state)), Some(SqlValue::Null)) if state == "ready" => {
                Self::empty()
            }
            (Some(SqlValue::Text(state)), Some(SqlValue::Text(material))) if state == "ready" => {
                let unique: UniqueJsonValue = serde_json::from_str(material).map_err(|error| {
                    GlobalLedgerError::json(
                        LedgerCode::InvalidCutoverMarker.code(),
                        LedgerLocation::ReadCutoverMarker.location(),
                        &error,
                    )
                })?;
                let record: actingcommand_contract::LedgerMigrationRecord =
                    serde_json::from_value(unique.0).map_err(|error| {
                        GlobalLedgerError::json(
                            LedgerCode::InvalidCutoverMarker.code(),
                            LedgerLocation::DecodeCutoverMarker.location(),
                            &error,
                        )
                    })?;
                record.validate().map_err(|error| {
                    failure(
                        error.code(),
                        LedgerLocation::ValidateCutoverMarker.location(),
                    )
                })?;
                // The stored text is authoritative: the keyed meta tag covers these exact
                // bytes, and the decoded record is never re-encoded for comparison.
                Self {
                    state: "ready",
                    migration: Some(Box::new(record)),
                    material: Some(material.clone()),
                }
            }
            _ => {
                return Err(failure(
                    LedgerCode::InvalidCutoverMarker.code(),
                    LedgerLocation::ReadCutoverMarker.location(),
                ));
            }
        };
        if row.get(6)
            != Some(&optional_text(
                marker
                    .migration
                    .as_ref()
                    .map(|record| record.migration_id.as_str()),
            ))
        {
            return Err(failure(
                LedgerCode::MigrationIdentityMismatch.code(),
                LedgerLocation::ReadCutoverMarker.location(),
            ));
        }
        Ok(marker)
    }
    /// Whether a ledger with this marker may have `format`: a formal one format 2 or 3, a candidate
    /// none.
    fn fits(&self, format: i64) -> bool {
        if self.state == "ready" {
            matches!(format, FORMAL_FORMAT_VERSION | RECLAIMED_FORMAT_VERSION)
        } else {
            format == 0
        }
    }
    /// Import side: the prefix identity is taken over the write-side canonical bytes that
    /// the import is about to store.
    fn verify_events(&self, events: &[PersistedEvent]) -> GlobalLedgerResult<()> {
        let prefix = match &self.migration {
            Some(record) => {
                let mut digest = super::migration::PrefixDigest::new();
                for event in events {
                    if digest.count() == record.source_event_count {
                        break;
                    }
                    digest.push(&super::migration::canonical_record(event)?);
                }
                Some(digest.finish())
            }
            None => None,
        };
        self.verify_records(
            &events
                .iter()
                .map(StoredEventRecord::from_event)
                .collect::<Vec<_>>(),
            prefix.as_ref(),
        )
    }
    /// `prefix` is the identity of the first `source_event_count` records' bytes: the stored
    /// blobs on verification, the write-side canonical bytes on import.
    fn verify_records(
        &self,
        events: &[StoredEventRecord],
        prefix: Option<&super::migration::PrefixIdentity>,
    ) -> GlobalLedgerResult<()> {
        if let Some(record) = &self.migration {
            let prefix_length = usize::try_from(record.source_event_count).map_err(|_| {
                failure(
                    LedgerCode::MigrationPrefixInvalid.code(),
                    LedgerLocation::VerifyCutoverPrefix.location(),
                )
            })?;
            events.get(..prefix_length).ok_or_else(|| {
                failure(
                    LedgerCode::MigrationPrefixMissing.code(),
                    LedgerLocation::VerifyCutoverPrefix.location(),
                )
            })?;
            let completion = events.get(prefix_length).ok_or_else(|| {
                failure(
                    LedgerCode::MigrationCompletionMissing.code(),
                    LedgerLocation::VerifyCutoverPrefix.location(),
                )
            })?;
            let Some(prefix) = prefix.filter(|prefix| prefix.count == record.source_event_count)
            else {
                return Err(failure(
                    LedgerCode::MigrationPrefixMissing.code(),
                    LedgerLocation::VerifyCutoverPrefix.location(),
                ));
            };
            if completion.sequence() != record.cutover_sequence
                || Self::completed(completion) != Some(record.as_ref())
                || prefix.content_sha256 != record.imported_content_sha256
                || prefix.head_sha256 != record.source_head_sha256
            {
                return Err(failure(
                    LedgerCode::MigrationPrefixMismatch.code(),
                    LedgerLocation::VerifyCutoverPrefix.location(),
                ));
            }
        }
        Ok(())
    }
    /// The migration an import's completion record names.
    fn completed(
        completion: &StoredEventRecord,
    ) -> Option<&actingcommand_contract::LedgerMigrationRecord> {
        match completion.payload() {
            actingcommand_contract::EventPayload::Ledger(
                actingcommand_contract::LedgerPayload::Recovered(payload),
            ) => payload.migration(),
            _ => None,
        }
    }
    /// Workflow #285 R2: whether records of the imported prefix were reclaimed: of `records`, every
    /// one the ledger still has, fewer than the import brought lie inside it and some after it. The
    /// read that gave them matched each missing one, so the prefix is not damaged; its identity,
    /// taken over every record, can only no longer be compared.
    fn prefix_reclaimed<T>(&self, records: &[T], sequence: impl Fn(&T) -> u64) -> bool {
        self.migration.as_ref().is_some_and(|migration| {
            let imported = migration.source_event_count;
            let left = records.partition_point(|record| sequence(record) <= imported);
            left < records.len() && left as u64 != imported
        })
    }
    /// Workflow #285 R2: [`Self::verify_records`] of a ledger whose imported prefix is no longer
    /// whole: its completion is the record after the prefix and names this marker's migration. The
    /// prefix's identity is not compared, which the storage status says (`prefix_reclaimed`).
    fn verify_completion(&self, events: &[StoredEventRecord]) -> GlobalLedgerResult<()> {
        let Some(record) = &self.migration else {
            return Ok(());
        };
        let Ok(position) =
            events.binary_search_by_key(&record.cutover_sequence, StoredEventRecord::sequence)
        else {
            return Err(failure(
                LedgerCode::MigrationCompletionMissing.code(),
                LedgerLocation::VerifyCutoverPrefix.location(),
            ));
        };
        if Self::completed(&events[position]) != Some(record.as_ref()) {
            return Err(failure(
                LedgerCode::MigrationPrefixMismatch.code(),
                LedgerLocation::VerifyCutoverPrefix.location(),
            ));
        }
        Ok(())
    }
    /// The storage status of the complete verified ledger `events`, whose read found
    /// `unreadable_segments` (Workflow #285 R2, `Reclaimed::unreadable_through`).
    fn status(
        &self,
        events: &[PersistedEvent],
        hash: Option<String>,
        unreadable_segments: u64,
    ) -> super::LedgerStorageStatus {
        let head = events.last().map_or(0, PersistedEvent::sequence);
        let mut status = self.status_at(head, hash, unreadable_segments);
        if let super::LedgerStorageStatus::Ready {
            prefix_reclaimed,
            retention_unchecked,
            ..
        } = &mut status
        {
            *prefix_reclaimed = self.prefix_reclaimed(events, PersistedEvent::sequence);
            *retention_unchecked = ReplayedRecords::Stored.unchecked(events);
        }
        status
    }
    /// The storage status at an authenticated head, without its records (#422 LN-VERIFY), with the
    /// `unreadable_segments` its read found (Workflow #285 R2).
    fn status_at(
        &self,
        head: u64,
        hash: Option<String>,
        unreadable_segments: u64,
    ) -> super::LedgerStorageStatus {
        if self.state == "candidate" {
            super::LedgerStorageStatus::Candidate
        } else {
            super::LedgerStorageStatus::Ready {
                head_sequence: head,
                head_sha256: hash,
                migration: self.migration.clone(),
                prefix_reclaimed: false,
                reclaimed_unreadable_segments: unreadable_segments,
                retention_unchecked: None,
            }
        }
    }
}

fn table_count(connection: &Connection) -> GlobalLedgerResult<i64> {
    connection.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('ledger_events','ledger_links','ledger_artifacts','ledger_meta')", [], |row| row.get(0)).map_err(|error| sql_error(error, LedgerLocation::InspectLedgerSchema.location()))
}

fn format_version(connection: &Connection) -> GlobalLedgerResult<i64> {
    connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|error| sql_error(error, LedgerLocation::ReadDatabaseFormat.location()))
}

/// How many of the ledger's own four tables the database has, and how many of the four a ledger
/// with reclaimed records has beside them (Workflow #285 R2).
fn stored_tables(connection: &Connection) -> GlobalLedgerResult<(i64, i64)> {
    connection.query_row("SELECT count(*) FILTER (WHERE name IN ('ledger_events','ledger_links','ledger_artifacts','ledger_meta')), count(*) FILTER (WHERE name IN ('ledger_reclaimed','ledger_reclaimed_counts','ledger_reclaimed_runs','ledger_reclaim_state')) FROM sqlite_schema WHERE type='table'", [], |row| Ok((row.get(0)?, row.get(1)?))).map_err(|error| sql_error(error, LedgerLocation::InspectLedgerSchema.location()))
}

/// The format of the ledger the database holds, `None` for a database without one: the four tables
/// under no format (a candidate) or format 2, or with the four of the reclaimed records under
/// format 3. Any other number or set of tables, a later format's among them, is
/// `ledger_schema_incomplete` of `operation`; format 1 is `ledger_format_unsupported`.
fn stored_format(connection: &Connection, operation: Location) -> GlobalLedgerResult<Option<i64>> {
    let format = format_version(connection)?;
    match (format, stored_tables(connection)?) {
        (UNSUPPORTED_FORMAT_VERSION, (tables, _)) if tables != 0 => Err(unsupported_format()),
        (0, (0, 0)) => Ok(None),
        (0 | FORMAL_FORMAT_VERSION, (4, 0)) | (RECLAIMED_FORMAT_VERSION, (4, 4)) => {
            Ok(Some(format))
        }
        _ => Err(failure(
            LedgerCode::LedgerSchemaIncomplete.code(),
            operation,
        )),
    }
}

/// `ledger_format_unsupported` (fatal): the database holds a format-1 ledger.
fn unsupported_format() -> GlobalLedgerError {
    failure(
        LedgerCode::LedgerFormatUnsupported.code(),
        LedgerLocation::VerifyDatabaseFormat.location(),
    )
}

/// Refuses a format-1 ledger before anything else of the database is read or written.
fn refuse_unsupported_format(connection: &Connection) -> GlobalLedgerResult<()> {
    if format_version(connection)? == UNSUPPORTED_FORMAT_VERSION && table_count(connection)? != 0 {
        return Err(unsupported_format());
    }
    Ok(())
}

fn require_empty_format(connection: &Connection) -> GlobalLedgerResult<()> {
    refuse_unsupported_format(connection)?;
    if table_count(connection)? != 0 || format_version(connection)? != 0 {
        return Err(failure(
            LedgerCode::LedgerInitializationConflict.code(),
            LedgerLocation::VerifyEmptyLedgerFormat.location(),
        ));
    }
    Ok(())
}

fn mark_formal_format(connection: &Connection) -> GlobalLedgerResult<()> {
    connection
        .pragma_update(None, "user_version", FORMAL_FORMAT_VERSION)
        .map_err(|error| sql_error(error, LedgerLocation::MarkDatabaseFormat.location()))
}

/// Workflow #378 A3 (acceptance CL-M1): refuses a format-1 ledger under `state_root` before
/// the Runtime's start writes its owner journal or takes the writer lock. It reads only the
/// database's `user_version` and its ledger table count, through a read-only open without the
/// whole-file check; a root without the runtime database is fresh and passes, and nothing is
/// created.
pub fn refuse_unsupported_ledger_format(state_root: &std::path::Path) -> GlobalLedgerResult<()> {
    let present = state_root
        .join(actingcommand_runtime_database::DATABASE_FILE)
        .try_exists()
        .map_err(|error| {
            GlobalLedgerError::io(
                LedgerCode::LedgerIo.code(),
                LedgerLocation::InspectRuntimeLedger.location(),
                &error,
            )
        })?;
    if !present {
        return Ok(());
    }
    let database = RuntimeDatabase::open_existing_unchecked(state_root)?;
    let connection = database.connection(LedgerLocation::ReadDatabaseFormat.location())?;
    refuse_unsupported_format(&connection)
}

pub(super) fn has_schema(database: &RuntimeDatabase) -> GlobalLedgerResult<bool> {
    let operation = LedgerLocation::InspectRuntimeLedger.location();
    let connection = database.connection(operation)?;
    Ok(stored_format(&connection, operation)?.is_some())
}

/// Authenticates the keyed meta row alone (format header, marker and head extent) with
/// the error identities of complete verification. No history row is read.
fn authenticated_extent(
    database: &RuntimeDatabase,
    connection: &Connection,
) -> GlobalLedgerResult<Option<(SqliteMarker, u64)>> {
    authenticated_extent_with_budget(database, connection, None, &mut 0)
}

fn authenticated_extent_with_budget(
    database: &RuntimeDatabase,
    connection: &Connection,
    budget: ReadBudget,
    bytes: &mut u64,
) -> GlobalLedgerResult<Option<(SqliteMarker, u64)>> {
    let Some(format) = stored_format(connection, LedgerLocation::InspectRuntimeLedger.location())?
    else {
        return Ok(None);
    };
    let meta = read_meta_with_budget(connection, budget, bytes)?;
    let marker = SqliteMarker::parse(&meta)?;
    if !marker.fits(format) {
        return Err(failure(
            LedgerCode::LedgerFormatMarkerMismatch.code(),
            LedgerLocation::VerifyDatabaseFormat.location(),
        ));
    }
    let (Some(SqlValue::Integer(next)), Some(SqlValue::Integer(head)), Some(hash)) =
        (meta.get(2), meta.get(3), meta.get(4))
    else {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    };
    let head = decode(*head);
    let hash = match hash {
        SqlValue::Null if head == 0 => None,
        SqlValue::Text(hash) if head != 0 => Some(hash.as_str()),
        _ => {
            return Err(failure(
                LedgerCode::LedgerMetaMismatch.code(),
                LedgerLocation::VerifySqliteHead.location(),
            ));
        }
    };
    if decode(*next) != increment_sequence(head)?
        || meta != meta_row_with_marker(database, decode(*next), head, hash, &marker)
    {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    Ok(Some((marker, head)))
}

/// Classifies the formal medium from its keyed meta row without reading history.
/// True does not mean the history is verified; the writer open and `ledger-maintenance verify`
/// verify its newest records (LN-8, #422 LN-VERIFY), `ledger-maintenance verify --full` all of them.
pub(super) fn formal_ready(database: &RuntimeDatabase) -> GlobalLedgerResult<bool> {
    let mut connection = database.connection(LedgerLocation::InspectRuntimeLedger.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginLedgerClassification.location()))?;
    let extent = authenticated_extent(database, &transaction)?;
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseLedgerClassification.location()))?;
    Ok(extent.is_some_and(|(marker, _)| marker.state == "ready"))
}

/// Workflow #375 R5a: the status of a formal or candidate medium from one complete
/// authenticated read that reads no artifact material.
pub(super) fn storage_status(
    database: &RuntimeDatabase,
    budget: ReadBudget,
) -> GlobalLedgerResult<super::LedgerStorageStatus> {
    if !has_schema(database)? {
        return Ok(super::LedgerStorageStatus::Missing);
    }
    let raw = read_snapshot(database, budget)?;
    let marker = SqliteMarker::parse(&raw.meta)?;
    let unreadable_segments = raw.reclaimed.unreadable_through(u64::MAX);
    let (events, hash) = verify_snapshot_unread(database, raw, &mut LedgerOpenTiming::default())?;
    Ok(marker.status(&events, hash, unreadable_segments))
}

pub(super) fn initialize_formal_empty(database: &RuntimeDatabase) -> GlobalLedgerResult<()> {
    let mut connection = database.connection(LedgerLocation::InitializeRuntimeLedger.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, LedgerLocation::BeginRuntimeLedger.location()))?;
    let result = (|| {
        refuse_unsupported_format(&transaction)?;
        if table_count(&transaction)? != 0 || format_version(&transaction)? != 0 {
            return Err(failure(
                LedgerCode::LedgerInitializationConflict.code(),
                LedgerLocation::InitializeRuntimeLedger.location(),
            ));
        }
        transaction
            .execute_batch(include_str!("sqlite/schema.sql"))
            .map_err(|error| sql_error(error, LedgerLocation::CreateRuntimeLedger.location()))?;
        views::deploy(&transaction)?;
        mark_formal_format(&transaction)?;
        // #422 LN-7c R: an empty root's frame index covers its no records.
        frame_refs::insert_extent(&transaction, 1, 0)?;
        // Workflow #468 S1: and so does its run index.
        run_facts::insert_extent(&transaction, 1, 0)?;
        insert_row(
            &transaction,
            "ledger_meta",
            META_COLUMNS,
            &meta_row_with_marker(database, 1, 0, None, &SqliteMarker::empty()),
        )
    })();
    match result {
        Ok(()) => transaction
            .commit()
            .map_err(|error| sql_error(error, LedgerLocation::CommitRuntimeLedger.location())),
        Err(error) => Err(error.with_close_result(
            transaction.rollback().map_err(|error| {
                sql_error(error, LedgerLocation::RollbackRuntimeLedger.location())
            }),
        )),
    }
}

/// #422 LN-7c O: where a writer open of `config` says that it reads every owner record.
fn owner_read_report(config: &GlobalLedgerConfig) -> Option<&super::LedgerOwnerReadReport> {
    config
        .write_failure
        .as_deref()
        .and_then(|state| state.plan().owner_read_report())
}

/// LN-8 (#422, LEAN-L §3.7): how many of the newest records the writer open authenticates
/// unless `ledger_observer.open_verify_tail_records` says otherwise, and the most it may name.
pub(super) const DEFAULT_OPEN_VERIFY_TAIL_RECORDS: usize = 4_096;
pub(super) const MAX_OPEN_VERIFY_TAIL_RECORDS: usize = 1_000_000;

/// Workflow #375 R5a: the writer open reads no artifact material; `timing` keeps the phases
/// that ran, also when an error is returned. LN-8 (#422, LEAN-L §3.2 step 2, §6): the open reads
/// the format, the keyed meta row, `MAX(sequence)` and the newest
/// `ledger_observer.open_verify_tail_records` rows (`verify_open_tail`, phases `meta` and
/// `tail`), creates the views and indexes a database lacks and reads the retention state by type
/// and by index (`index`), then imports a dump and writes the start's own records (`import`).
/// It reads no other history row: a reader authenticates each row it reads, and
/// `ledger-maintenance verify --full` reads them all. #422 LN-VERIFY: `ledger-maintenance verify`
/// without flags runs this same `verify_open_tail` and none of the writer's steps after it.
pub(super) fn open_formal(
    config: GlobalLedgerConfig,
    database: Arc<RuntimeDatabase>,
    lock: super::storage::LockedWriterFile,
    compatibility: Option<super::storage::LockedWriterFile>,
    deadline: Instant,
    timing: &mut LedgerOpenTiming,
) -> GlobalLedgerResult<SqliteLedgerStore> {
    let started = Instant::now();
    // P0-LO: a test gate may make this open slower by a delay it does not wait out.
    #[cfg(any(test, feature = "test-hooks"))]
    let (started, deadline) = crate::open_delay::slowed(database.root(), started, deadline);
    let VerifiedTail {
        marker,
        head,
        head_hash,
        ..
    } = verify_open_tail(
        &database,
        (started, deadline),
        (config.open_verify_tail_records, TailOpen::Writer),
        timing,
    )?;
    // #422 LN-OFF-1: the offline open (`offline.rs`) verifies the same tail through `verify_tail`.
    let indexing = Instant::now();
    // LN-8d: a test gate may make the `index` phase start late by a delay it does not wait out.
    #[cfg(any(test, feature = "test-hooks"))]
    let deadline = crate::open_delay::slowed_index(database.root(), deadline);
    let indexed = (|| -> GlobalLedgerResult<(SqliteLedgerStore, Option<String>)> {
        upgrade_views(&database, head, head_hash.as_deref())?;
        ensure_history_index(&database)?;
        // #422 LN-7c R (final-query.md §3.3, ledger-observer.md §11.7): the frame index's gap
        // and backfill, before any record is appended; it never fails the open, and its one
        // warning goes to `ledger_opened`.
        timing.frame_refs =
            frame_refs::complete(&database, head, Some(deadline), config.history_page_rows);
        // Workflow #468 S1, S2a (ledger-observer.md §11.9): the run index's tables and extent,
        // reading no record (the gap and the backfill are the writer's background fill's, so they
        // never spend the deadline the steps below share); it never fails the open, and what it
        // reset is actingd's own line, not a note of `ledger_opened`.
        timing.run_facts = run_facts::complete(&database, head);
        // Workflow #285 M1 (ledger-observer.md §11.10): the usage tally goes on where it stopped,
        // from the lengths of a few thousand records at most; it never fails the open either.
        let usage = usage_tally::UsageTally::open(&database, head, Arc::clone(&config.usage_tally));
        let meta_has_marker = {
            let connection =
                database.connection(LedgerLocation::InspectLedgerMarkerSchema.location())?;
            ledger_meta_has_marker(&connection)?
        };
        // #422 LN-7c O (review F2): a dump this open imports (`open_running`) may name an owner
        // the bounded owner read does not reach, so the open then reads every owner record.
        let dump_present = match config.write_failure.as_deref() {
            Some(state) => state.dump_present()?,
            None => false,
        };
        let next = increment_sequence(head)?;
        let (ownership, stale) =
            WriterOwnership::from_locked(lock, compatibility, &config.owner_id)?;
        let backend = SqliteStorage {
            database,
            ownership,
            head,
            head_hash,
            marker,
            meta_has_marker,
            run_facts: config.run_facts.clone(),
            usage,
        };
        // LN-7 (#422): the retention state is read by type and by index; LN-8d: within the
        // open's deadline, in pages of `ledger_observer.history_page_rows` rows.
        Ok((
            EventStore::recovered(
                backend,
                next,
                Some(deadline),
                config.history_page_rows,
                dump_present,
                owner_read_report(&config),
            )?,
            stale,
        ))
    })();
    timing.index_ms = elapsed_ms(indexing);
    let (mut store, stale) = indexed?;
    // #422 LN-7c O: an open that read every owner record says why.
    timing.owner_read_full = store.retention.owner_read_full();
    // Workflow #383 AO-1 (`contracts/ledger-observer.md` §9.4, §12 step 2): a dump an earlier run
    // left is imported after the ledger is verified and before any new record; AO-2 (§10, §12
    // step 5): then the previous epoch's unconfirmed tail.
    let importing = Instant::now();
    let imported = store
        .open_running(&config, stale.is_some())
        .and_then(|()| match stale {
            Some(owner) => store
                .append_recovery(RecoveryReason::StaleOwner, Some(owner), None, None)
                .map(|_| ()),
            None => Ok(()),
        });
    timing.import_ms = elapsed_ms(importing);
    if let Err(error) = imported {
        return Err(error.with_close_result(store.backend.close()));
    }
    Ok(store)
}

/// LN-8 (#422, LEAN-L §3.2 step 2, §6.2): the writer open's verification, in one read
/// transaction. Phase `meta`: the format and the marker, the keyed meta row (its head and head
/// hash) and the stored rows ending at that head (`MAX(sequence)`, through the primary key).
/// Phase `tail`: the newest `tail` rows, read in chunks, each authenticated on its own
/// (`RowReader`) with its link and artifact rows, contiguous through the head, the oldest chained
/// to its predecessor's stored hash and the newest's hash the meta row's. `timing.events` counts
/// the rows the tail authenticated. Both phases are bounded by `deadline`. #422 LN-VERIFY:
/// `ledger-maintenance verify` without flags runs it too (`TailOpen::Maintenance`), so the two
/// cannot drift.
fn verify_open_tail(
    database: &RuntimeDatabase,
    (started, deadline): (Instant, Instant),
    (tail, open): (usize, TailOpen),
    timing: &mut LedgerOpenTiming,
) -> GlobalLedgerResult<VerifiedTail> {
    let budget = Some((u64::MAX, usize::MAX, deadline));
    let mut tail_started = None;
    let mut events = 0_u64;
    let verified = (|| -> GlobalLedgerResult<VerifiedTail> {
        check_read_budget(budget, 0, 0)?;
        let mut connection = database.connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
        let verified = verify_tail(
            database,
            &transaction,
            budget,
            (tail, open),
            (&mut tail_started, &mut events),
        )?;
        transaction
            .commit()
            .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
        Ok(verified)
    })();
    let ended = Instant::now();
    let ms = |from: Instant, to: Instant| {
        u64::try_from(to.saturating_duration_since(from).as_millis()).unwrap_or(u64::MAX)
    };
    match tail_started {
        Some(tail_started) => {
            timing.meta_ms = ms(started, tail_started);
            timing.tail_ms = ms(tail_started, ended);
        }
        None => timing.meta_ms = ms(started, ended),
    }
    timing.events = events;
    verified
}

/// #422 LN-OFF-1: which open verifies its tail ([`verify_tail`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum TailOpen {
    /// The Runtime's writer open (`verify_open_tail`).
    Writer,
    /// An offline reader's open (`GlobalLedger::open_metadata`, `offline.rs`).
    Offline,
    /// #422 LN-VERIFY: `ledger-maintenance verify` without flags (`verify_formal_bounded`).
    Maintenance,
}

/// What an open's verification found ([`verify_tail`]).
struct VerifiedTail {
    marker: SqliteMarker,
    head: u64,
    head_hash: Option<String>,
    /// Workflow #285 R2: the segments of which it read a row that cannot be trusted
    /// (`Reclaimed::unreadable_through`).
    unreadable_segments: u64,
}

/// LN-8 (#422, LEAN-L §3.2 step 2, §6.2): the body of an open's verification, in the caller's
/// read transaction. Phase `meta`: the format and the marker, the keyed meta row (its head and
/// head hash) and the stored rows ending at that head (`MAX(sequence)`, through the primary key).
/// Phase `tail`: the newest `tail.0` rows, read in chunks, each authenticated on its own
/// (`RowReader`) with its link and artifact rows, contiguous through the head, the oldest chained
/// to its predecessor's stored hash and the newest's hash the meta row's. `tail_started` is set
/// when the tail starts; `events` counts the rows the tail authenticated.
///
/// #422 LN-OFF-1 (design-ln-off §4.2 step 3): an offline open (`tail.1`) also checks the stored
/// sequences are exactly `1..=head` (`verify_sequence_extent`, `COUNT`, `MIN`, `MAX` through an
/// index), so its `event_count` is the head; a medium whose marker is not `ready` is
/// `ledger_candidate_not_production`, as the offline open always refused it, where the writer
/// says `ledger_migration_required`. #422 LN-VERIFY: `ledger-maintenance verify` without flags
/// checks those sequences too (a gap older than the tail), and says what the writer says.
///
/// Workflow #285 R2: `tail.0` counts sequences, and a reclaimed one among them has no row; `events`
/// counts the rows.
fn verify_tail(
    database: &RuntimeDatabase,
    transaction: &Connection,
    budget: ReadBudget,
    (tail, open): (usize, TailOpen),
    (tail_started, events): (&mut Option<Instant>, &mut u64),
) -> GlobalLedgerResult<VerifiedTail> {
    refuse_unsupported_format(transaction)?;
    // A different view schema refuses; absent views are created in the writer's phase `index`,
    // and an offline reader selects without them.
    views::installed(transaction)?;
    let (marker, head) = match authenticated_extent(database, transaction)? {
        Some((marker, head)) if marker.state == "ready" => (marker, head),
        _ => {
            return Err(match open {
                TailOpen::Writer | TailOpen::Maintenance => failure(
                    SharedCode::LedgerMigrationRequired.code(),
                    LedgerLocation::OpenRuntimeLedger.location(),
                ),
                TailOpen::Offline => failure(
                    LedgerCode::LedgerCandidateNotProduction.code(),
                    LedgerLocation::OpenRuntimeEvidence.location(),
                ),
            });
        }
    };
    let head_hash = meta_head_hash(transaction, head)?;
    // Rows past the meta head, or a missing head row, as a full read reports them.
    if !rows_end_at(transaction, head, budget)? {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    let mut reader = RowReader::new(database, transaction, budget);
    if open != TailOpen::Writer {
        verify_sequence_extent(&mut reader.reclaimed, transaction, head, budget, &mut 0)?;
    }
    *tail_started = Some(Instant::now());
    let after = head.saturating_sub(u64::try_from(tail).unwrap_or(u64::MAX));
    reader.read_chunks(&[], after, head, true, &mut |_| {
        *events += 1;
        Ok(true)
    })?;
    // The newest row read is the head: its authenticated hash is the meta row's head hash.
    if reader.last.take().map(|(_, hash)| hash) != head_hash {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    Ok(VerifiedTail {
        marker,
        head,
        head_hash,
        unreadable_segments: reader.reclaimed.unreadable_through(head),
    })
}

pub(super) fn import_source(
    database: &RuntimeDatabase,
    source: &super::FrozenLedgerSource,
    record: &actingcommand_contract::LedgerMigrationRecord,
    completion: actingcommand_contract::SanitizedEventDraft,
    dry_run: bool,
    budget: ReadBudget,
) -> GlobalLedgerResult<super::LedgerStorageStatus> {
    // Workflow #375 R5a: neither the source nor the imported medium reads artifact material.
    match storage_status(database, budget)? {
        super::LedgerStorageStatus::Ready {
            migration: Some(existing),
            ..
        } if existing.as_ref() == record => return storage_status(database, budget),
        super::LedgerStorageStatus::Missing => {}
        _ => {
            return Err(failure(
                LedgerCode::LedgerMigrationConflict.code(),
                ContractLocation::ImportSegmentLedger.location(),
            ));
        }
    }
    let completion =
        PersistedEvent::from_sanitized(record.cutover_sequence, completion).map_err(|error| {
            failure(
                error.code(),
                LedgerLocation::ValidateMigrationCompletion.location(),
            )
        })?;
    let marker = SqliteMarker::migrated(record)?;
    let mut expected = source.events.clone();
    expected.push(completion);
    marker.verify_events(&expected)?;
    let mut connection = database.connection(ContractLocation::ImportSegmentLedger.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSegmentImport.location()))?;
    let prepared = (|| {
        refuse_unsupported_format(&transaction)?;
        if table_count(&transaction)? != 0 || format_version(&transaction)? != 0 {
            return Err(failure(
                LedgerCode::LedgerMigrationConflict.code(),
                ContractLocation::ImportSegmentLedger.location(),
            ));
        }
        transaction
            .execute_batch(include_str!("sqlite/schema.sql"))
            .map_err(|error| sql_error(error, LedgerLocation::CreateImportSchema.location()))?;
        views::deploy(&transaction)?;
        mark_formal_format(&transaction)?;
        let mut head_hash = None;
        for (index, event) in expected.iter().enumerate() {
            check_read_budget(budget, 0, index + 1)?;
            if event.sequence() != (index as u64) + 1 {
                return Err(failure(
                    LedgerCode::SequenceDiscontinuity.code(),
                    ContractLocation::ImportSegmentLedger.location(),
                ));
            }
            let projected = project_record(database, event, head_hash.as_deref())?;
            insert_row(
                &transaction,
                "ledger_events",
                EVENT_COLUMNS,
                &projected.event,
            )?;
            insert_row(&transaction, "ledger_links", LINK_COLUMNS, &projected.links)?;
            for artifact in &projected.artifacts {
                insert_row(&transaction, "ledger_artifacts", ARTIFACT_COLUMNS, artifact)?;
            }
            // #422 LN-7c R: each record's frame index rows in the import's transaction.
            frame_refs::write_record(&transaction, event)?;
            // Workflow #468 S1: and its run index row.
            run_facts::write_record(&transaction, event)?;
            head_hash = Some(projected.hash);
        }
        frame_refs::insert_extent(&transaction, 1, record.cutover_sequence)?;
        run_facts::insert_extent(&transaction, 1, record.cutover_sequence)?;
        insert_row(
            &transaction,
            "ledger_meta",
            META_COLUMNS,
            &meta_row_with_marker(
                database,
                increment_sequence(record.cutover_sequence)?,
                record.cutover_sequence,
                head_hash.as_deref(),
                &marker,
            ),
        )?;
        let raw = read_snapshot_connection(database, &transaction, budget)?;
        let (actual, hash) =
            verify_snapshot_unread(database, raw, &mut LedgerOpenTiming::default())?;
        if actual != expected {
            return Err(failure(
                LedgerCode::MigrationCanonicalMismatch.code(),
                LedgerLocation::VerifyImportTransaction.location(),
            ));
        }
        let expected_index = EventIndexes::from_events(&expected);
        let actual_index = EventIndexes::from_events(&actual);
        if actual_index.query(&actual, &EventQuery::default())
            != expected_index.query(&expected, &EventQuery::default())
        {
            return Err(failure(
                LedgerCode::MigrationProjectionMismatch.code(),
                LedgerLocation::VerifyImportTransaction.location(),
            ));
        }
        // A new root: it has no reclaimed records.
        Ok(marker.status(&actual, hash, 0))
    })();
    let status = match prepared {
        Ok(status) => status,
        Err(error) => {
            return Err(
                error.with_close_result(transaction.rollback().map_err(|error| {
                    sql_error(error, LedgerLocation::RollbackSegmentImport.location())
                })),
            );
        }
    };
    if dry_run {
        transaction
            .rollback()
            .map_err(|error| sql_error(error, LedgerLocation::RollbackImportDryRun.location()))?;
        return Ok(status);
    }
    match transaction.commit() {
        Ok(()) => Ok(status),
        Err(error) => {
            let mut original = sql_error(error, LedgerLocation::CommitSegmentImport.location());
            drop(connection);
            let observed = storage_status(database, budget);
            original.detail = Some(format!(
                "{}; commit_readback={}",
                original.detail.as_deref().unwrap_or("sqlite_error"),
                match observed {
                    Ok(super::LedgerStorageStatus::Ready {
                        migration: Some(observed),
                        ..
                    }) if observed.as_ref() == record => "matching_committed_marker".to_owned(),
                    Ok(super::LedgerStorageStatus::Missing) => "not_committed".to_owned(),
                    Ok(_) => "conflicting_material".to_owned(),
                    Err(error) => format!(
                        "unavailable: {error}; {}",
                        error.detail().unwrap_or("no_additional_detail")
                    ),
                }
            ));
            Err(original)
        }
    }
}

pub(super) type SqliteLedgerStore = EventStore<SqliteStorage>;

pub(super) struct SqliteStorage {
    database: Arc<RuntimeDatabase>,
    ownership: WriterOwnership,
    head: u64,
    head_hash: Option<String>,
    marker: SqliteMarker,
    /// Whether `ledger_meta` has `migration_record`, inspected once at open: the column
    /// set cannot change while this writer holds the writer lock.
    meta_has_marker: bool,
    /// Workflow #468 S2a: the run index's background fill, which a batch that could not write its
    /// rows tells (the Runtime's writer, one with a scrub).
    run_facts: Option<Arc<run_facts::RunFactsShared>>,
    /// Workflow #285 M1: the counts of committed records the usage tally's tables do not hold yet.
    usage: usage_tally::UsageTally,
}

impl From<RuntimeDatabaseError> for GlobalLedgerError {
    fn from(error: RuntimeDatabaseError) -> Self {
        let mut converted = Self::fatal(error.code(), error.operation());
        converted.detail = error.detail().map(str::to_owned);
        // #285 S2: and the values it attached (the sizes of a refused read of the whole file).
        converted.values = error.outcome_values().cloned().map(Box::new);
        converted
    }
}

impl SqliteLedgerStore {
    pub(super) fn open<F>(
        config: GlobalLedgerConfig,
        database: Arc<RuntimeDatabase>,
        mut verifier: Option<F>,
    ) -> GlobalLedgerResult<Self>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        validate_root(&config.root, &database)?;
        let format = {
            let connection =
                database.connection(LedgerLocation::InspectCandidateFormat.location())?;
            refuse_unsupported_format(&connection)?;
            format_version(&connection)?
        };
        if matches!(format, FORMAL_FORMAT_VERSION | RECLAIMED_FORMAT_VERSION) {
            return Err(failure(
                LedgerCode::CandidateProductionConflict.code(),
                LedgerLocation::OpenSqliteCandidate.location(),
            ));
        }
        // Same physical database, same existing OS writer lock, including separate Arcs.
        let (mut ownership, stale_owner) =
            WriterOwnership::acquire(database.root(), &config.owner_id)?;
        let recovered = (|| {
            initialize(&database, ownership.is_new())?;
            let raw = read_snapshot(&database, None)?;
            if SqliteMarker::parse(&raw.meta)?.state != "candidate" {
                return Err(failure(
                    LedgerCode::CandidateProductionConflict.code(),
                    LedgerLocation::OpenSqliteCandidate.location(),
                ));
            }
            let (events, head_hash) = verify_snapshot(&database, raw, &mut verifier)?;
            upgrade_views(
                &database,
                events.last().map_or(0, PersistedEvent::sequence),
                head_hash.as_deref(),
            )?;
            ensure_history_index(&database)?;
            // #422 LN-7c R: the frame index's gap and backfill, before any record is appended.
            // It never fails the open; a candidate open reports no open line, so its warning is
            // not kept.
            let _unreported = frame_refs::complete(
                &database,
                events.last().map_or(0, PersistedEvent::sequence),
                None,
                config.history_page_rows,
            );
            // Workflow #468 S1: the run index's tables and extent; likewise not kept.
            let _run_facts_unreported =
                run_facts::complete(&database, events.last().map_or(0, PersistedEvent::sequence));
            let meta_has_marker = {
                let connection =
                    database.connection(LedgerLocation::InspectLedgerMarkerSchema.location())?;
                ledger_meta_has_marker(&connection)?
            };
            // #422 LN-7c O (review F2): as the formal open, a dump this open imports makes it
            // read every owner record.
            let dump_present = match config.write_failure.as_deref() {
                Some(state) => state.dump_present()?,
                None => false,
            };
            Ok((events, head_hash, meta_has_marker, dump_present))
        })();
        let (events, head_hash, meta_has_marker, dump_present) = match recovered {
            Ok(recovered) => recovered,
            Err(error) => {
                return Err(error.with_close_result(ownership.close()));
            }
        };
        let head = events.last().map_or(0, PersistedEvent::sequence);
        let next = increment_sequence(head)?;
        // Workflow #285 M1: the usage tally, as the formal open's.
        let usage = usage_tally::UsageTally::open(&database, head, Arc::clone(&config.usage_tally));
        let backend = SqliteStorage {
            database,
            ownership,
            head,
            head_hash,
            marker: SqliteMarker::candidate(),
            meta_has_marker,
            run_facts: None,
            usage,
        };
        // LN-5 (#422): the records are dropped; LN-7: the retention state is read by type and by
        // index, not from them.
        drop(events);
        let mut store = Self::recovered(
            backend,
            next,
            None,
            config.history_page_rows,
            dump_present,
            owner_read_report(&config),
        )?;
        // Workflow #383 AO-1: a candidate opened with a failure plan writes and imports as the
        // running Runtime's writer does (`contracts/ledger-observer.md` §9); AO-2: and records
        // the previous epoch's unconfirmed tail (§10).
        if let Err(error) = store.open_running(&config, stale_owner.is_some()) {
            return Err(error.with_close_result(store.backend.close()));
        }
        if let Some(previous_owner) = stale_owner
            && let Err(error) =
                store.append_recovery(RecoveryReason::StaleOwner, Some(previous_owner), None, None)
        {
            return Err(error.with_close_result(store.backend.close()));
        }
        Ok(store)
    }
}

impl SqliteStorage {
    /// Workflow #383 AO-2 (`contracts/ledger-observer.md` §8.1, §11.4): one transaction commits
    /// `events` (consecutive, from the head's next sequence), their index rows and, for a joint
    /// record, its state work, under `sync`. The head moves only once the commit returned.
    fn persist_batch_rows(
        &mut self,
        events: &[PersistedEvent],
        rows: &IndexRows,
        work: Option<&dyn super::LedgerTransactionWork>,
        sync: CommitSync,
    ) -> GlobalLedgerResult<Option<u64>> {
        let (Some(first), Some(last)) = (events.first(), events.last()) else {
            return Ok(None);
        };
        if work.is_some() && events.len() != 1 {
            return Err(GlobalLedgerError::request(
                LedgerCode::LedgerJointTransactionUnsupported.code(),
                LedgerLocation::AppendTransaction.location(),
            ));
        }
        let mut expected = increment_sequence(self.head)?;
        for event in events {
            if event.sequence() != expected {
                return Err(failure(
                    LedgerCode::SequenceDiscontinuity.code(),
                    LedgerLocation::AppendSqliteEvent.location(),
                ));
            }
            expected = increment_sequence(expected)?;
        }
        let next = increment_sequence(last.sequence())?;
        let projected = project_batch(&self.database, events, self.head_hash.as_deref())?;
        let last_hash = projected
            .last()
            .map(|record| record.hash.clone())
            .ok_or_else(|| {
                failure(
                    LedgerCode::SequenceDiscontinuity.code(),
                    LedgerLocation::AppendSqliteEvent.location(),
                )
            })?;
        let started = Instant::now();
        let mut connection = self
            .database
            .connection(LedgerLocation::AppendSqliteEvent.location())?;
        // An observational batch commits under NORMAL for this one transaction; FULL is
        // restored and read back on every exit before the guard is released.
        if sync == CommitSync::Normal
            && let Err(error) = self
                .database
                .set_commit_sync(&connection, CommitSync::Normal)
        {
            let restored = self.database.set_commit_sync(&connection, CommitSync::Full);
            let mut failed = GlobalLedgerError::from(error);
            append_detail(
                &mut failed,
                &match restored {
                    Ok(()) => "sync_restore=ok".to_owned(),
                    Err(restore) => sync_restore_detail(&restore),
                },
            );
            return Err(failed);
        }
        let previous_meta = meta_row_with_marker(
            &self.database,
            first.sequence(),
            self.head,
            self.head_hash.as_deref(),
            &self.marker,
        );
        let meta = meta_row_with_marker(
            &self.database,
            next,
            last.sequence(),
            Some(&last_hash),
            &self.marker,
        );
        // Workflow #285 M1: the batch's counts, and the counts it is to take to the usage tally's
        // tables when they are due. Whatever becomes of them, the batch commits as it would have.
        let mut counted =
            self.usage
                .attempt(self.database.root(), events, &projected, work.is_some());
        let attempt = self.commit_batch(
            &mut connection,
            &BatchRows {
                events,
                projected: &projected,
                rows,
                meta: &meta,
            },
            work,
            counted.flush(),
        );
        if let JointCommit::RolledBack(error) | JointCommit::CommitFailed(error) = &attempt {
            counted.failed(error);
        }
        self.usage.ended(
            counted,
            match &attempt {
                JointCommit::Committed => usage_tally::AttemptEnd::Committed,
                JointCommit::RolledBack(_) => usage_tally::AttemptEnd::Absent,
                JointCommit::CommitFailed(_) => usage_tally::AttemptEnd::Unknown,
            },
        );
        // Workflow #468 S2a: a stall of the run index the batch staged in its transaction is
        // handed out only now that its commit is known (dropped when it did not commit), still
        // under the shared connection.
        if let Some(fill) = self.run_facts.as_deref() {
            fill.batch_ended(matches!(attempt, JointCommit::Committed));
        }
        let restored = match sync {
            CommitSync::Full => Ok(()),
            CommitSync::Normal => self.database.set_commit_sync(&connection, CommitSync::Full),
        };
        let commit_failure = match attempt {
            JointCommit::Committed => {
                if let Err(restore) = restored {
                    // The batch is committed but the connection stays refused; the head
                    // does not advance and the failure does not establish absence.
                    let mut failed = GlobalLedgerError::from(restore);
                    failed.detail = Some(match failed.detail.take() {
                        Some(detail) => {
                            format!("committed sequence={}; {detail}", last.sequence())
                        }
                        None => format!("committed sequence={}", last.sequence()),
                    });
                    return Err(failed);
                }
                None
            }
            JointCommit::RolledBack(original) => {
                return Err(with_sync_restore(original, restored));
            }
            JointCommit::CommitFailed(original) => Some(with_sync_restore(original, restored)),
        };
        if let Some(mut original) = commit_failure {
            // The consumed transaction/guard must be released before any readback.
            drop(connection);
            if let (Some(work), Some(record)) = (work, projected.first()) {
                let observed: GlobalLedgerResult<&str> = (|| {
                    let mut connection = self
                        .database
                        .try_connection(LedgerLocation::ReadJointCommit.location())?;
                    let snapshot = connection
                        .transaction_with_behavior(TransactionBehavior::Deferred)
                        .map_err(|error| {
                            sql_error(error, LedgerLocation::ReadJointCommit.location())
                        })?;
                    let budget = Some((
                        2 * 1024 * 1024,
                        MAX_QUERY_PAGE_EVENTS,
                        Instant::now() + std::time::Duration::from_secs(2),
                    ));
                    let mut bytes = 0;
                    let sequence = encode(first.sequence());
                    let event_rows = read_rows(
                        &snapshot,
                        &format!(
                            "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence={sequence}"
                        ),
                        budget,
                        &mut bytes,
                        true,
                    )?;
                    let links = read_rows(
                        &snapshot,
                        &format!(
                            "SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence={sequence}"
                        ),
                        budget,
                        &mut bytes,
                        true,
                    )?;
                    let artifacts = read_rows(
                        &snapshot,
                        &format!(
                            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence={sequence} ORDER BY ordinal"
                        ),
                        budget,
                        &mut bytes,
                        true,
                    )?;
                    let observed_meta = read_meta_with_budget(&snapshot, budget, &mut bytes)?;
                    let state = work
                        .observe(&self.database.borrow_transaction(&snapshot))
                        .map_err(|error| {
                            let mut failed =
                                GlobalLedgerError::relayed_fatal(error.code, error.operation);
                            failed.detail = Some(error.detail);
                            failed
                        })?;
                    check_read_budget(budget, bytes, 0)?;
                    let observed = if event_rows == vec![record.event.clone()]
                        && links == vec![record.links.clone()]
                        && artifacts == record.artifacts
                        && observed_meta == meta
                        && state == super::TransactionStateObservation::Applied
                    {
                        "committed"
                    } else if event_rows.is_empty()
                        && links.is_empty()
                        && artifacts.is_empty()
                        && observed_meta == previous_meta
                        && state == super::TransactionStateObservation::Unchanged
                    {
                        "not_committed"
                    } else {
                        "unknown"
                    };
                    snapshot.rollback().map_err(|error| {
                        sql_error(error, LedgerLocation::CloseJointReadback.location())
                    })?;
                    Ok(observed)
                })();
                original.detail = Some(format!(
                    "{}; joint_commit_readback={observed:?}",
                    original.detail.as_deref().unwrap_or("sqlite_error")
                ));
            }
            return Err(original);
        }
        #[cfg(test)]
        super::storage::repair_test_barrier("after_sqlite_commit")?;
        let elapsed = Instant::now()
            .checked_duration_since(started)
            .and_then(|value| u64::try_from(value.as_nanos()).ok());
        self.head = last.sequence();
        self.head_hash = Some(last_hash);
        // Workflow #383 AO-2: a test gate may observe each committed batch and its sync level.
        #[cfg(any(test, feature = "test-hooks"))]
        crate::write_fault::committed_batch(
            self.database.root(),
            events.iter().map(PersistedEvent::sequence).collect(),
            sync == CommitSync::Full,
        );
        // The common store updates indexes/statistics only after this durable return.
        Ok(elapsed)
    }

    /// Begin through commit of one batch transaction on the caller's guard; the caller restores
    /// the commit synchronization afterwards, whatever the outcome.
    fn commit_batch(
        &self,
        connection: &mut Connection,
        batch: &BatchRows<'_>,
        work: Option<&dyn super::LedgerTransactionWork>,
        counts: Option<&mut usage_tally::Flush>,
    ) -> JointCommit {
        let transaction = match begin_append(connection) {
            Ok(transaction) => transaction,
            Err(error) => return JointCommit::RolledBack(error),
        };
        // Workflow #285 M1 (ledger-observer.md §11.10): the counts that are due go first, under a
        // savepoint of their own. A failure that took the transaction with it took nothing of the
        // batch: the batch begins again without them.
        let transaction = if counts.is_none_or(|counts| counts.write(&transaction)) {
            transaction
        } else {
            drop(transaction);
            match begin_append(connection) {
                Ok(transaction) => transaction,
                Err(error) => return JointCommit::RolledBack(error),
            }
        };
        let prepared: GlobalLedgerResult<()> = (|| {
            let current = read_meta_columns(&transaction, self.meta_has_marker, None, &mut 0)?;
            let first = batch.events.first().map_or(0, PersistedEvent::sequence);
            if current
                != meta_row_with_marker(
                    &self.database,
                    first,
                    self.head,
                    self.head_hash.as_deref(),
                    &self.marker,
                )
            {
                return Err(failure(
                    LedgerCode::LedgerMetaMismatch.code(),
                    LedgerLocation::AppendSqliteEvent.location(),
                ));
            }
            for projected in batch.projected {
                insert_row(
                    &transaction,
                    "ledger_events",
                    EVENT_COLUMNS,
                    &projected.event,
                )?;
                insert_row(&transaction, "ledger_links", LINK_COLUMNS, &projected.links)?;
                for artifact in &projected.artifacts {
                    insert_row(&transaction, "ledger_artifacts", ARTIFACT_COLUMNS, artifact)?;
                }
            }
            let changed = transaction.execute(
            "UPDATE ledger_meta SET schema_version=?2,next_sequence=?3,head_sequence=?4,head_record_sha256=?5,storage_backend=?6,migration_id=?7,cutover_state=?8,integer_encoding=?9,integrity_tag=?10,migration_record=?11 WHERE singleton=?1",
            params_from_iter(batch.meta.iter()),
        ).map_err(|error| sql_error(error, LedgerLocation::UpdateSqliteHead.location()))?;
            if changed != 1 {
                return Err(failure(
                    LedgerCode::LedgerMetaMismatch.code(),
                    LedgerLocation::UpdateSqliteHead.location(),
                ));
            }
            write_index_rows(&transaction, batch)?;
            // #422 LN-7c R (final-query.md §3.1): the batch's frame index rows and extent.
            frame_refs::write_batch(&self.database, &transaction, batch.events)?;
            // Workflow #468 S1 (ledger-observer.md §11.9): its run index rows and extent, under a
            // savepoint of their own; S2a: a batch that could not write them tells the fill.
            run_facts::write_batch(
                &self.database,
                &transaction,
                batch.events,
                self.run_facts.as_deref(),
            )?;
            if let (Some(work), Some(event)) = (work, batch.events.first()) {
                work.apply(&self.database.borrow_transaction(&transaction), event)
                    .map_err(GlobalLedgerError::work_failure)?;
            }
            Ok(())
        })();
        if let Err(mut original) = prepared {
            if let Err(rollback) = transaction.rollback() {
                let rollback = sql_error(rollback, LedgerLocation::RollbackJointEvent.location());
                original.detail = Some(format!(
                    "original={}; detail={:?}; rollback={}; detail={:?}",
                    original, original.detail, rollback, rollback.detail
                ));
                original.terminal = true;
                original.rolled_back_work = None;
            }
            return JointCommit::RolledBack(original);
        }
        // Workflow #381 A (LED-I3): a test gate may hold the writer here, inside the write
        // transaction, as a slow commit would.
        #[cfg(any(test, feature = "test-hooks"))]
        crate::writer_stall::before_durable_commit(self.database.root());
        // Workflow #383 AO-1: a test gate may fail this attempt here (a full disk, a lost commit
        // result, an integrity failure).
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some(fault) = crate::write_fault::before_commit(self.database.root()) {
            return injected_fault(fault, transaction);
        }
        match transaction.commit() {
            Ok(()) => JointCommit::Committed,
            Err(error) => JointCommit::CommitFailed(sql_error(
                error,
                LedgerLocation::CommitSqliteEvent.location(),
            )),
        }
    }
}

/// The write transaction of one attempt of a batch.
fn begin_append(connection: &mut Connection) -> GlobalLedgerResult<rusqlite::Transaction<'_>> {
    connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteAppend.location()))
}

/// One batch's rows: its records, their projections, the index rows they change and the head
/// they leave.
struct BatchRows<'a> {
    events: &'a [PersistedEvent],
    projected: &'a [ProjectedRecord],
    rows: &'a IndexRows,
    meta: &'a SqlRow,
}

/// The projections of a batch, each record chained to the one before it.
fn project_batch(
    database: &RuntimeDatabase,
    events: &[PersistedEvent],
    head_hash: Option<&str>,
) -> GlobalLedgerResult<Vec<ProjectedRecord>> {
    let mut previous = head_hash.map(str::to_owned);
    let mut projected = Vec::with_capacity(events.len());
    for event in events {
        let record = project_record(database, event, previous.as_deref())?;
        previous = Some(record.hash.clone());
        projected.push(record);
    }
    Ok(projected)
}

// The positions of the `ledger_links` columns (LINK_COLUMNS) the index reads.
const LINK_REQUEST_ID: usize = 2;
const LINK_ACTION_ID: usize = 9;
// The positions of the `ledger_events` columns (EVENT_COLUMNS) the index reads.
const EVENT_SEQUENCE: usize = 0;
const EVENT_ID: usize = 1;

/// Workflow #383 AO-2 (`contracts/ledger-observer.md` §11.1, §11.4): the batch's index rows, in
/// its transaction. A `state`, `open`, `request` or `lifecycle` row is overwritten by its key's
/// latest record; an intent's result deletes the `open` rows of the intents with its action id;
/// the `request` rows keep the latest `request_index_records`.
fn write_index_rows(connection: &Connection, batch: &BatchRows<'_>) -> GlobalLedgerResult<()> {
    let mut requests = false;
    for change in batch.rows.changes() {
        match change {
            IndexChange::State { key, at } => {
                upsert_index_row(connection, batch, "state", SqlValue::Text(key.clone()), *at)?;
            }
            IndexChange::Open { at } => {
                let key = column(&batch.projected[*at].event, EVENT_ID)?;
                upsert_index_row(connection, batch, "open", key, *at)?;
            }
            IndexChange::Close { at } => {
                let action = column(&batch.projected[*at].links, LINK_ACTION_ID)?;
                connection
                    .execute(
                        "DELETE FROM ledger_index WHERE role='open' AND sequence IN (SELECT sequence FROM ledger_links WHERE action_id=?1)",
                        params_from_iter([action]),
                    )
                    .map_err(|error| {
                        sql_error(error, LedgerLocation::LedgerIndexRows.location())
                    })?;
            }
            IndexChange::Request { at } => {
                let key = column(&batch.projected[*at].links, LINK_REQUEST_ID)?;
                upsert_index_row(connection, batch, "request", key, *at)?;
                requests = true;
            }
            IndexChange::Lifecycle { slot, at } => {
                upsert_index_row(
                    connection,
                    batch,
                    "lifecycle",
                    SqlValue::Text(slot.index_key().to_owned()),
                    *at,
                )?;
            }
        }
    }
    if requests {
        let skip = i64::try_from(batch.rows.request_ring().saturating_sub(1)).unwrap_or(i64::MAX);
        connection
            .execute(
                "DELETE FROM ledger_index WHERE role='request' AND sequence < (SELECT sequence FROM ledger_index WHERE role='request' ORDER BY sequence DESC LIMIT 1 OFFSET ?1)",
                params_from_iter([skip]),
            )
            .map_err(|error| sql_error(error, LedgerLocation::LedgerIndexRows.location()))?;
    }
    Ok(())
}

fn upsert_index_row(
    connection: &Connection,
    batch: &BatchRows<'_>,
    role: &'static str,
    key: SqlValue,
    at: usize,
) -> GlobalLedgerResult<()> {
    let projected = &batch.projected[at];
    let source = batch.events[at]
        .capture()
        .and_then(|capture| capture.source);
    let lineage = source
        .and_then(|source| super::index::id_text(&source.lineage))
        .map_or(SqlValue::Null, SqlValue::Text);
    let revision = source.map_or(SqlValue::Null, |source| {
        SqlValue::Integer(encode(source.revision))
    });
    let changed = connection
        .execute(
            "INSERT INTO ledger_index (role,key,sequence,event_id,value_sha256,source_lineage,source_revision) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(role,key) DO UPDATE SET sequence=excluded.sequence,event_id=excluded.event_id,value_sha256=excluded.value_sha256,source_lineage=excluded.source_lineage,source_revision=excluded.source_revision",
            params_from_iter([
                SqlValue::Text(role.to_owned()),
                key,
                column(&projected.event, EVENT_SEQUENCE)?,
                column(&projected.event, EVENT_ID)?,
                SqlValue::Text(projected.hash.clone()),
                lineage,
                revision,
            ]),
        )
        .map_err(|error| sql_error(error, LedgerLocation::LedgerIndexRows.location()))?;
    if changed != 1 {
        return Err(failure(
            LedgerCode::LedgerInsertIncomplete.code(),
            LedgerLocation::LedgerIndexRows.location(),
        ));
    }
    Ok(())
}

/// Workflow #422 LN-4 (`contracts/ledger-observer.md` §11.5 step 1): the index rows of `role`
/// whose key starts with one of `prefixes`, from the index table alone. Since 0.12.206 the hash of the
/// ledger row each names is not looked up here (`DurableStorage::record_hash`): that is one look into
/// the far larger table for each row, and this statement is a single step of the writer.
fn read_index_rows(
    database: &RuntimeDatabase,
    role: super::index_read::LedgerIndexRole,
    prefixes: &[String],
) -> GlobalLedgerResult<Vec<super::index_read::StoredIndexRow>> {
    let operation = LedgerLocation::LedgerIndexRows.location();
    let connection = database.connection(operation)?;
    let mut statement = connection
        .prepare(
            "SELECT sequence,key,event_id,value_sha256 FROM ledger_index WHERE role=?1 AND substr(key,1,length(?2))=?2 ORDER BY sequence,key",
        )
        .map_err(|error| sql_error(error, operation))?;
    let mut rows = Vec::new();
    for prefix in prefixes {
        let selected = statement
            .query_map(
                params_from_iter([
                    SqlValue::Text(role.column().to_owned()),
                    SqlValue::Text(prefix.clone()),
                ]),
                |row| {
                    Ok(super::index_read::StoredIndexRow {
                        sequence: decode(row.get::<_, i64>(0)?),
                        key: row.get::<_, String>(1)?,
                        event_id: row.get::<_, String>(2)?,
                        value_sha256: row.get::<_, String>(3)?,
                        record_sha256: None,
                    })
                },
            )
            .map_err(|error| sql_error(error, operation))?;
        for row in selected {
            rows.push(row.map_err(|error| sql_error(error, operation))?);
        }
    }
    Ok(rows)
}

fn column(row: &SqlRow, position: usize) -> GlobalLedgerResult<SqlValue> {
    row.get(position).cloned().ok_or_else(|| {
        failure(
            LedgerCode::InvalidEventColumn.code(),
            LedgerLocation::LedgerIndexRows.location(),
        )
    })
}

/// Workflow #383 AO-1: the outcome a test gate's fault gives the attempt in progress
/// (Workflow #382 L-3, LED-I1: also a COMMIT failure whose transaction did not take effect).
#[cfg(any(test, feature = "test-hooks"))]
fn injected_fault(
    fault: crate::write_fault::InjectedFault,
    transaction: rusqlite::Transaction<'_>,
) -> JointCommit {
    use crate::write_fault::InjectedFault;
    let full_disk = || {
        sql_error(
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
                None,
            ),
            LedgerLocation::CommitSqliteEvent.location(),
        )
    };
    match fault {
        InjectedFault::FailBeforeCommit => match transaction.rollback() {
            Ok(()) => JointCommit::RolledBack(full_disk()),
            Err(error) => JointCommit::RolledBack(sql_error(
                error,
                LedgerLocation::RollbackJointEvent.location(),
            )),
        },
        InjectedFault::CommitThenFail => match transaction.commit() {
            Ok(()) => JointCommit::CommitFailed(full_disk()),
            Err(error) => JointCommit::CommitFailed(sql_error(
                error,
                LedgerLocation::CommitSqliteEvent.location(),
            )),
        },
        // Workflow #382 L-3 (LED-I1): the COMMIT reports the failure and the transaction did not
        // take effect; the outcome stays uncertain to the writer, as a real COMMIT failure is.
        InjectedFault::CommitFailedUncommitted => match transaction.rollback() {
            Ok(()) => JointCommit::CommitFailed(full_disk()),
            Err(error) => JointCommit::CommitFailed(sql_error(
                error,
                LedgerLocation::RollbackJointEvent.location(),
            )),
        },
        InjectedFault::Integrity => {
            let refused = failure(
                LedgerCode::LedgerMetaMismatch.code(),
                LedgerLocation::AppendSqliteEvent.location(),
            );
            match transaction.rollback() {
                Ok(()) => JointCommit::RolledBack(refused),
                Err(error) => JointCommit::RolledBack(sql_error(
                    error,
                    LedgerLocation::RollbackJointEvent.location(),
                )),
            }
        }
    }
}

/// One event transaction's outcome, before the connection's FULL level is restored.
enum JointCommit {
    Committed,
    /// Begin failed, or the transaction was rolled back (a failed rollback is recorded
    /// in the error).
    RolledBack(GlobalLedgerError),
    CommitFailed(GlobalLedgerError),
}

/// Records a failed FULL restore on an append error, which then stays fatal; the
/// connection is refused to every later user.
fn with_sync_restore(
    mut error: GlobalLedgerError,
    restored: Result<(), RuntimeDatabaseError>,
) -> GlobalLedgerError {
    if let Err(restore) = restored {
        append_detail(&mut error, &sync_restore_detail(&restore));
        error.terminal = true;
    }
    error
}

fn sync_restore_detail(restore: &RuntimeDatabaseError) -> String {
    match restore.detail() {
        Some(detail) => format!("sync_restore={}({detail})", restore.code()),
        None => format!("sync_restore={}", restore.code()),
    }
}

fn append_detail(error: &mut GlobalLedgerError, suffix: &str) {
    error.detail = Some(match error.detail.take() {
        Some(detail) => format!("{detail}; {suffix}"),
        None => suffix.to_owned(),
    });
}

impl DurableStorage for SqliteStorage {
    fn material_root(&self) -> &std::path::Path {
        self.database.root()
    }

    fn index_rows(
        &self,
        role: super::index_read::LedgerIndexRole,
        prefixes: &[String],
    ) -> Option<GlobalLedgerResult<Vec<super::index_read::StoredIndexRow>>> {
        Some(read_index_rows(&self.database, role, prefixes))
    }

    fn record_hash(&self, sequence: u64) -> GlobalLedgerResult<Option<String>> {
        let connection = self
            .database
            .connection(LedgerLocation::LedgerIndexRows.location())?;
        find_record_hash(&connection, sequence, None, &mut 0)
    }

    fn head(&self) -> u64 {
        self.head
    }

    fn read_extent(&self) -> Option<(Option<&str>, &'static str)> {
        Some((self.head_hash.as_deref(), self.marker.state))
    }

    fn resolve_artifact(
        &self,
        selection: &super::LedgerArtifactSelection,
        deadline: Instant,
        retention: &RetentionIndex,
    ) -> GlobalLedgerResult<super::ResolvedLedgerArtifact> {
        self.resolve_artifact_on_disk(selection, deadline, retention)
    }

    fn project_view_page(
        &self,
        query: &EventQuery,
        profile: ProjectionProfile,
        request: &RuntimeEventQueryPageRequest,
        observation: &mut Option<LedgerProjectViewObservation>,
        read: (&ReadWork, usize, usize),
        retention: &RetentionIndex,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        self.view_page_on_disk(query, profile, request, observation, read, retention)
    }

    fn state_index_rows(
        &self,
        prefixes: &[String],
        each_row: &dyn Fn(),
    ) -> Option<GlobalLedgerResult<Vec<super::tagged::StateIndexRow>>> {
        Some(tagged::state_index_rows(&self.database, prefixes, each_row))
    }

    fn overtaken_publication(
        &self,
        key: &str,
        invalidated_at: u64,
        ended: &actingcommand_contract::FactInvalidationEventData,
    ) -> GlobalLedgerResult<Option<u64>> {
        tagged::overtaken_publication(&self.database, key, invalidated_at, ended)
    }

    fn history_page(
        &self,
        selection: &HistorySelection<'_>,
        range: (u64, u64),
        rows: usize,
        retention: &RetentionIndex,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        // A read without a statement bound is never stopped inside its statement.
        self.history_page_bounded(selection, range, rows, retention, &ReadWork::unbounded())?
            .ok_or_else(|| ReadWork::exceeded(LedgerLocation::ReadSqliteSnapshot.location()))
    }

    fn history_page_within(
        &self,
        selection: &HistorySelection<'_>,
        range: (u64, u64),
        rows: usize,
        retention: &RetentionIndex,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Option<Vec<PersistedEvent>>> {
        self.history_page_bounded(selection, range, rows, retention, work)
    }

    fn replay_rows_within(
        &self,
        (after, through): (u64, u64),
        rows: usize,
        retention: &RetentionIndex,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Option<ReplayedPage>> {
        let through = through.min(self.head);
        let mut seen_through = after;
        let events = self.history_page_checked(
            &HistorySelection::of(&EventQuery::default()),
            (after, through),
            rows,
            retention,
            work,
            |connection, page| {
                let mut reclaimed = Reclaimed::of(&self.database, connection);
                let last = page.last().map_or(after, LedgerEventRead::sequence);
                reclaimed.cover(
                    (after, last),
                    page.iter().map(LedgerEventRead::sequence),
                    || {
                        failure(
                            LedgerCode::SubscriptionReplayInvalid.code(),
                            LedgerLocation::ValidateReplayPage.location(),
                        )
                    },
                )?;
                // Fewer records than asked for: the range has none after the last of them. It goes on
                // to its end when those missing there are reclaimed, and otherwise no further than
                // that record.
                let to_the_end = page.len() < rows && reclaimed.recorded((last + 1, through))?;
                seen_through = if to_the_end { through } else { last };
                Ok(())
            },
        )?;
        Ok(events.map(|events| ReplayedPage {
            events,
            seen_through,
        }))
    }

    fn committed_sequence(&self, event_id: &EventId) -> GlobalLedgerResult<Option<u64>> {
        let connection = self
            .database
            .connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        let rows = read_rows_bound(
            &connection,
            "SELECT sequence FROM ledger_events WHERE event_id=?",
            &[SqlValue::Text(views::key(event_id)?)],
            None,
            &mut 0,
            false,
        )?;
        match rows.as_slice() {
            [] => Ok(None),
            [row] => match row.as_slice() {
                [SqlValue::Integer(sequence)] => Ok(Some(decode(*sequence))),
                _ => Err(failure(
                    LedgerCode::InvalidEventInteger.code(),
                    LedgerLocation::RecoverSqliteSequence.location(),
                )),
            },
            _ => Err(failure(
                LedgerCode::DuplicateEventId.code(),
                LedgerLocation::RecoverEventIds.location(),
            )),
        }
    }

    fn lab_relations(&self, through: u64, seed: &LabRelations) -> GlobalLedgerResult<LabRelations> {
        let connection = self
            .database
            .connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        read_lab_relations(&connection, through, seed)
    }

    fn lab_anchor_names(&self, keys: &LabKeys, through: u64) -> GlobalLedgerResult<bool> {
        let connection = self
            .database
            .connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        read_lab_anchor_names(&connection, keys, through)
    }

    fn scope_extents(&self, (from, through): (u64, u64)) -> GlobalLedgerResult<Vec<ScopeExtent>> {
        let connection = self
            .database
            .connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        let parameters = scope_extent_values((from, through))?;
        read_rows_bound(&connection, SCOPE_EXTENTS, &parameters, None, &mut 0, false)?
            .into_iter()
            .map(scope_extent)
            .collect()
    }

    fn run_starts(
        &self,
        (after, through): (u64, u64),
    ) -> GlobalLedgerResult<Vec<super::LedgerRunStart>> {
        let connection = self
            .database
            .connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        read_rows_bound(
            &connection,
            RUN_STARTS,
            &[
                SqlValue::Integer(encode(after)),
                SqlValue::Integer(encode(through)),
            ],
            None,
            &mut 0,
            false,
        )?
        .into_iter()
        .map(run_start)
        .collect()
    }

    fn latest_timestamp(&self) -> GlobalLedgerResult<Option<u64>> {
        let connection = self
            .database
            .connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        let rows = read_rows(
            &connection,
            "SELECT MAX(timestamp_unix_ms) FROM ledger_events",
            None,
            &mut 0,
            false,
        )?;
        match rows.as_slice() {
            [row] => match row.as_slice() {
                [SqlValue::Null] => Ok(None),
                [SqlValue::Integer(timestamp)] => Ok(Some(decode(*timestamp))),
                _ => Err(failure(
                    LedgerCode::InvalidEventInteger.code(),
                    LedgerLocation::ReadSqliteRow.location(),
                )),
            },
            _ => Err(failure(
                LedgerCode::InvalidEventInteger.code(),
                LedgerLocation::ReadSqliteRow.location(),
            )),
        }
    }

    fn persist(&mut self, event: &PersistedEvent) -> GlobalLedgerResult<Option<u64>> {
        self.persist_batch_rows(
            std::slice::from_ref(event),
            &IndexRows::default(),
            None,
            crate::durability::commit_sync(event.payload()),
        )
    }

    fn persist_batch(
        &mut self,
        write: &super::storage::BatchWrite<'_>,
    ) -> GlobalLedgerResult<Option<u64>> {
        self.persist_batch_rows(write.events, write.rows, write.work, write.sync)
    }

    /// Workflow #383 AO-1, AO-2 (`contracts/ledger-observer.md` §9.1; `ledger-store.md`: a failed
    /// append is not proof of absence): reads the database head and the batch's last row. A head
    /// still where the write left it means the batch is absent (one transaction commits all of it
    /// or nothing); a head that names exactly its last record means it is committed, and the
    /// store's head moves to it; anything else is an integrity failure.
    fn read_back_batch(&mut self, events: &[PersistedEvent]) -> GlobalLedgerResult<ReadBack> {
        let (Some(first), Some(last)) = (events.first(), events.last()) else {
            return Ok(ReadBack::Absent);
        };
        let next = increment_sequence(last.sequence())?;
        let projected = project_batch(&self.database, events, self.head_hash.as_deref())?;
        let Some(last_record) = projected.last() else {
            return Ok(ReadBack::Absent);
        };
        let previous_meta = meta_row_with_marker(
            &self.database,
            first.sequence(),
            self.head,
            self.head_hash.as_deref(),
            &self.marker,
        );
        let committed_meta = meta_row_with_marker(
            &self.database,
            next,
            last.sequence(),
            Some(&last_record.hash),
            &self.marker,
        );
        let (meta, rows) = {
            let connection = self
                .database
                .connection(LedgerLocation::ReadBackLedgerWrite.location())?;
            let meta = read_meta_columns(&connection, self.meta_has_marker, None, &mut 0)?;
            let sequence = encode(last.sequence());
            let rows = read_rows(
                &connection,
                &format!("SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence={sequence}"),
                None,
                &mut 0,
                true,
            )?;
            (meta, rows)
        };
        // Workflow #285 M1: the usage tally's counts went with the batch, or stayed with it.
        if meta == previous_meta && rows.is_empty() {
            self.usage.read_back(false);
            return Ok(ReadBack::Absent);
        }
        if meta == committed_meta && rows == vec![last_record.event.clone()] {
            self.usage.read_back(true);
            self.head = last.sequence();
            self.head_hash = Some(last_record.hash.clone());
            return Ok(ReadBack::Committed);
        }
        Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::ReadBackLedgerWrite.location(),
        ))
    }

    /// Workflow #285 M1 (`contracts/ledger-observer.md` §11.10).
    fn failed_with_counts(&self) -> bool {
        self.usage.failed_with_counts()
    }

    fn close(&mut self) -> GlobalLedgerResult<()> {
        // Durable appends were synced before they returned. An observational tail reaches
        // storage at the next durable commit or checkpoint; close adds no barrier (the
        // Host's last append before a successful close is durable). The shared
        // connection belongs to RuntimeDatabase.
        // Workflow #285 M1: the usage tally's last counts, which never fail the close.
        self.usage.close(&self.database);
        self.ownership.close()
    }
}

/// What one record-path read (`read_metadata`) read and how long each of its phases took
/// (Workflow #363).
pub(super) struct SqliteMetadataRead {
    pub(super) through_sequence: u64,
    pub(super) head_sequence: u64,
    pub(super) bytes: u64,
    /// Workflow #285 R2: the segments of what it read whose row cannot be trusted
    /// (`Reclaimed::unreadable_through`).
    pub(super) unreadable_segments: u64,
    pub(super) sql_read: Duration,
    pub(super) verify: Duration,
    pub(super) annotate: Duration,
}

/// The record path of `GlobalLedger::open_evidence` (`sqlite_material_per_artifact`,
/// `sqlite_material_not_read`): every record read and authenticated in one read transaction,
/// annotated with its eviction proofs. With `prefix`, only the declared prefix is read and
/// authenticated (`read_prefix_snapshot`); eviction annotation is then as of that prefix.
/// #422 LN-OFF-1: `GlobalLedger::open_metadata` no longer reads this way (`offline.rs`).
pub(super) fn read_metadata(
    database: &RuntimeDatabase,
    budget: ReadBudget,
    prefix: Option<u64>,
) -> GlobalLedgerResult<(Vec<LedgerEventMetadata>, SqliteMetadataRead)> {
    let started = Instant::now();
    let raw = match prefix {
        Some(through) => read_prefix_snapshot(database, budget, through)?,
        None => read_snapshot(database, budget)?,
    };
    let sql_read = started.elapsed();
    let bytes = raw.bytes;
    let bound = raw.bound;
    let read_through = bound.map_or(u64::MAX, |bound| bound.through);
    let unreadable_segments = raw.reclaimed.unreadable_through(read_through);
    let marker = SqliteMarker::parse(&raw.meta)?;
    let verify_started = Instant::now();
    let verified = verify_snapshot_records(database, raw)?;
    let verify = verify_started.elapsed();
    if marker.state != "ready" {
        return Err(failure(
            LedgerCode::LedgerCandidateNotProduction.code(),
            LedgerLocation::OpenRuntimeEvidence.location(),
        ));
    }
    let annotate_started = Instant::now();
    // Workflow #285 R2: a prefix ends where it was declared to, its last record reclaimed or not.
    let through_sequence = match bound {
        Some(bound) => bound.through,
        None => verified
            .records
            .last()
            .map_or(0, StoredEventRecord::sequence),
    };
    let mut events = Vec::with_capacity(verified.records.len());
    let VerifiedSnapshotRecords {
        records, metadata, ..
    } = verified;
    drop(records);
    for event in metadata {
        check_read_budget(budget, bytes, events.len() + 1)?;
        events.push(event);
    }
    super::retention::annotate_metadata_checked(&mut events, ReplayedRecords::Stored, |count| {
        check_read_budget(budget, bytes, count)
    })?;
    check_read_budget(budget, bytes, events.len())?;
    let read = SqliteMetadataRead {
        through_sequence,
        // A full read authenticated the meta row against its last row.
        head_sequence: bound.map_or(through_sequence, |bound| bound.head),
        bytes,
        unreadable_segments,
        sql_read,
        verify,
        annotate: annotate_started.elapsed(),
    };
    Ok((events, read))
}

/// LN-6 (#422, LEAN-L §3.3): the Runtime's view pages and artifact resolution read the store, on
/// the writer's thread. A read authenticates the keyed meta row against the writer's head and
/// head hash (and the stored rows end at that head), selects its rows through the indexes and
/// the view's condition, and reads and authenticates each row it uses on its own; nothing of the
/// history stays resident between reads.
impl SqliteStorage {
    /// The keyed meta row is the writer's (its head and head hash), the stored rows end at that
    /// head, and the stored views are the ones this build declares.
    fn verify_extent(&self, connection: &Connection) -> GlobalLedgerResult<()> {
        refuse_unsupported_format(connection)?;
        views::installed(connection)?;
        let meta = read_meta_columns(connection, self.meta_has_marker, None, &mut 0)?;
        if meta
            != meta_row_with_marker(
                &self.database,
                increment_sequence(self.head)?,
                self.head,
                self.head_hash.as_deref(),
                &self.marker,
            )
            || !rows_end_at(connection, self.head, None)?
        {
            return Err(failure(
                LedgerCode::LedgerMetaMismatch.code(),
                LedgerLocation::VerifySqliteHead.location(),
            ));
        }
        Ok(())
    }

    /// The selected record by one authenticated point read; its eviction proof from the
    /// writer's proof set (`retention`), as of the head.
    ///
    /// #422 RA-1: the writer resolves this way only when the Runtime has no reader pool (a
    /// ledger without a failure plan, a pool that could not open, or whose readers all ended);
    /// otherwise [`resolve_artifact_at_point`] resolves on a reader's own connection.
    fn resolve_artifact_on_disk(
        &self,
        selection: &super::LedgerArtifactSelection,
        deadline: Instant,
        retention: &RetentionIndex,
    ) -> GlobalLedgerResult<super::ResolvedLedgerArtifact> {
        ViewReader {
            database: &self.database,
            head: self.head,
            extent: ViewExtent::Writer(self),
            proofs: PageProofs::Index(retention),
            source: LedgerReadSource::Runtime,
            time_index: true,
        }
        .resolve(
            || {
                self.database
                    .connection(LedgerLocation::ResolveLedgerArtifact.location())
                    .map_err(GlobalLedgerError::from)
            },
            selection,
            deadline,
        )
    }

    /// One view page in one read transaction. #411 A51 (R2): every row the selection reads counts
    /// on `read.0`; a page its budget stops answers incomplete. `read.1` is
    /// `ledger_observer.history_page_rows`, the rows of one statement, and `read.2`
    /// `ledger_observer.history_scan_rows`, the sequences one history statement spans (#422
    /// LN-WS). LN-WS (R1): while the read holds the connection its statements run under
    /// `read.0`'s statement bound, removed before the transaction ends; a statement it interrupts
    /// outside the page's selection ends the read with `ledger_read_budget_exceeded`.
    ///
    /// #422 QR-1: the writer reads a page this way only when the Runtime has no reader pool
    /// (a ledger without a failure plan, or a pool that could not open); otherwise
    /// [`view_page_at_point`] reads it on a reader's own connection.
    fn view_page_on_disk(
        &self,
        query: &EventQuery,
        profile: ProjectionProfile,
        request: &RuntimeEventQueryPageRequest,
        observation: &mut Option<LedgerProjectViewObservation>,
        read: (&ReadWork, usize, usize),
        retention: &RetentionIndex,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        ViewReader {
            database: &self.database,
            head: self.head,
            extent: ViewExtent::Writer(self),
            proofs: PageProofs::Index(retention),
            source: LedgerReadSource::Runtime,
            time_index: true,
        }
        .page(
            || {
                self.database
                    .connection(LedgerLocation::QueryLedgerView.location())
                    .map_err(GlobalLedgerError::from)
            },
            (query, profile, request),
            observation,
            read,
            None,
        )
    }
}

/// #422 QR-1: one view page on a reader-pool thread's own read-only `connection`, at the point
/// the writer published (its committed head, head hash, marker and eviction proofs). The page is
/// the one the writer would read at that head: the same selection, budget and authentication,
/// the medium checked against the published point instead of the writer's memory
/// ([`verify_published_extent`]). #422 QR-2: `memo` is the reader thread's own
/// [`SnapshotMemo`], kept from one of its pages to the next.
pub(super) fn view_page_at_point(
    database: &RuntimeDatabase,
    connection: &mut Connection,
    point: &super::reader_pool::ReadPoint,
    page: (
        &EventQuery,
        ProjectionProfile,
        &RuntimeEventQueryPageRequest,
    ),
    observation: &mut Option<LedgerProjectViewObservation>,
    read: (&ReadWork, usize, usize),
    memo: &mut SnapshotMemo,
) -> GlobalLedgerResult<RuntimeEventQueryPage> {
    ViewReader {
        database,
        head: point.head,
        extent: ViewExtent::Published {
            head_hash: point.head_hash.as_deref(),
            marker_state: point.marker_state,
        },
        proofs: PageProofs::Published {
            proofs: point.proofs.as_ref(),
            through_sequence: point.head,
        },
        source: LedgerReadSource::Runtime,
        time_index: true,
    }
    .page(|| Ok(connection), page, observation, read, Some(memo))
}

/// Workflow #468 S4a: one `QueryRuns` page on a reader-pool thread's own read-only `connection`,
/// in one read transaction at the point the writer published: the medium checked against the
/// point as a view page checks it ([`verify_published_extent`]), then the page read at the
/// point's head (`query_runs::read_runs_within`). `read.0`'s statement bound is installed while the
/// read holds the connection; the check, the coverage, the candidates and the page's first examined
/// run read past it, and once it is spent the page ends with `next` (fewer rows, no error); a
/// statement it interrupts before that is `ledger_read_budget_exceeded` of `query_ledger_runs`.
/// `read.1` is `ledger_observer.history_page_rows`, the rows of one statement. Workflow #468 S4b:
/// with `max_window_rows`, the window's rows of the run index are counted first, in the same
/// transaction and past the bound too, and more than it refuses the page whole
/// (`query_runs::check_window_rows`). Workflow #468 S4c: with a prefix on an index that starts at
/// 1, the key rows of the prefix are counted too, and only a page with both counts past the bound
/// is refused (`query_runs::read_runs_within`).
pub(super) fn query_runs_at_point(
    database: &RuntimeDatabase,
    connection: &mut Connection,
    point: &super::reader_pool::ReadPoint,
    request: &actingcommand_contract::QueryRunsRequest,
    read: (&ReadWork, usize),
    max_window_rows: Option<u64>,
) -> GlobalLedgerResult<actingcommand_contract::QueryRunsPage> {
    let operation = LedgerLocation::QueryLedgerRuns.location();
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    read.0.exempt(true);
    let page = StatementGuard::install(&transaction, read.0, operation).and_then(|guard| {
        let page = verify_published_extent(
            database,
            &transaction,
            (point.head, point.head_hash.as_deref()),
            point.marker_state,
        )
        .and_then(|()| {
            query_runs::read_runs_within(
                database,
                &transaction,
                request,
                point.head,
                read,
                max_window_rows,
            )
        });
        guard.remove(operation).and(page)
    });
    read.0.exempt(false);
    let page = page.map_err(|error| {
        if read.0.interrupted(&error) {
            ReadWork::exceeded(operation)
        } else {
            error
        }
    });
    match page {
        Ok(page) => {
            transaction.commit().map_err(|error| {
                sql_error(error, LedgerLocation::CloseSqliteSnapshot.location())
            })?;
            Ok(page)
        }
        Err(error) => Err(error.with_close_result(
            transaction
                .rollback()
                .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location())),
        )),
    }
}

/// #422 RA-1: an artifact resolution on a reader-pool thread's own read-only `connection`, at the
/// point the writer published: the writer's resolution at that head (one authenticated point
/// read, the medium checked against the point instead of the writer's memory,
/// [`verify_published_extent`]), its eviction proof from the point's published proofs. Nothing
/// is written: no pin, lease, read mark or access time.
pub(super) fn resolve_artifact_at_point(
    database: &RuntimeDatabase,
    connection: &mut Connection,
    point: &super::reader_pool::ReadPoint,
    selection: &super::LedgerArtifactSelection,
    deadline: Instant,
) -> GlobalLedgerResult<super::ResolvedLedgerArtifact> {
    ViewReader {
        database,
        head: point.head,
        extent: ViewExtent::Published {
            head_hash: point.head_hash.as_deref(),
            marker_state: point.marker_state,
        },
        proofs: PageProofs::Published {
            proofs: point.proofs.as_ref(),
            through_sequence: point.head,
        },
        source: LedgerReadSource::Runtime,
        time_index: true,
    }
    .resolve(|| Ok(connection), selection, deadline)
}

/// #422 QR-1: a reader-pool page's check of the medium, the writer's `verify_extent` at a
/// published point: the stored views are this build's, the keyed meta row authenticates with the
/// writer's marker, its head is the published head or later (the writer may have committed since)
/// and the stored rows end at it, and the record at the published head has the published head
/// hash (the meta row's own when the two heads are one). Anything else is the writer's
/// `ledger_meta_mismatch`.
///
/// Fix 1 (review L-7): it compares the marker's state only, where `verify_extent` compares the
/// whole marker (its migration and material too). The meta row is keyed and the writer holds the
/// medium, so at a published point a row that authenticates is the one its open verified or one
/// it wrote since, with its marker; that marker is set at the open and never changes while the
/// writer runs. At a published point the two checks therefore agree.
fn verify_published_extent(
    database: &RuntimeDatabase,
    connection: &Connection,
    (head, head_hash): (u64, Option<&str>),
    marker_state: &'static str,
) -> GlobalLedgerResult<()> {
    let mismatch = || {
        failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        )
    };
    refuse_unsupported_format(connection)?;
    views::installed(connection)?;
    let Some((marker, current)) = authenticated_extent(database, connection)? else {
        return Err(mismatch());
    };
    if marker.state != marker_state || current < head || !rows_end_at(connection, current, None)? {
        return Err(mismatch());
    }
    let stored = if head == 0 {
        None
    } else if current == head {
        meta_head_hash(connection, head)?
    } else {
        Some(stored_record_hash(connection, head, None, &mut 0)?)
    };
    if stored.as_deref() != head_hash {
        return Err(mismatch());
    }
    Ok(())
}

/// #422 QR-1: what one view page reads with: the database (for its keyed integrity), the committed
/// head it reads at, how it checks the medium against that head, and where its rows' eviction
/// proofs come from. The writer's pages read its own head and retention index; a reader-pool page
/// reads the point the writer published. #422 LN-OFF-1: an offline snapshot's page reads its own
/// pinned point the same way (`offline.rs`); `source` is the page's read scope source (`Runtime`
/// for the writer and its pool, `Offline` for an offline reader).
struct ViewReader<'a> {
    database: &'a RuntimeDatabase,
    head: u64,
    extent: ViewExtent<'a>,
    proofs: PageProofs<'a>,
    source: LedgerReadSource,
    /// #422 LN-OFF-1: whether the time index (`ledger_view_index_time_v1`) exists, so a first page
    /// with a window starts at the window's first record (LN-WS R3); the writer creates it at its
    /// open, and an offline root opened before any writer of the views may lack it (its pages then
    /// start where they would have, and select the same rows).
    time_index: bool,
}

/// #422 QR-1: how a view page checks the medium before it selects.
enum ViewExtent<'a> {
    /// The writer's head and head hash in its memory (`SqliteStorage::verify_extent`).
    Writer(&'a SqliteStorage),
    /// A point the writer published ([`verify_published_extent`]).
    Published {
        head_hash: Option<&'a str>,
        marker_state: &'static str,
    },
}

impl ViewReader<'_> {
    fn verify(&self, connection: &Connection) -> GlobalLedgerResult<()> {
        match self.extent {
            ViewExtent::Writer(storage) => storage.verify_extent(connection),
            ViewExtent::Published {
                head_hash,
                marker_state,
            } => verify_published_extent(
                self.database,
                connection,
                (self.head, head_hash),
                marker_state,
            ),
        }
    }

    /// LN-6's artifact resolution, the writer's and (#422 RA-1) the reader pool's alike: the
    /// selected record by one authenticated point read, in one read transaction on the connection
    /// `acquire` gives (taken only when the record is at or before the head), the medium checked
    /// as this reader checks it, and its eviction proof from this reader's proofs, as of its head.
    fn resolve<C: std::ops::DerefMut<Target = Connection>>(
        &self,
        acquire: impl FnOnce() -> GlobalLedgerResult<C>,
        selection: &super::LedgerArtifactSelection,
        deadline: Instant,
    ) -> GlobalLedgerResult<super::ResolvedLedgerArtifact> {
        selection.validate()?;
        let budget = Some(super::evidence::artifact_read_budget(None, deadline));
        check_read_budget(budget, 0, 0)?;
        let sequence = selection.event.sequence;
        let events = if sequence > self.head {
            Vec::new()
        } else {
            let mut connection = acquire()?;
            let transaction = connection
                .transaction_with_behavior(TransactionBehavior::Deferred)
                .map_err(|error| {
                    sql_error(error, LedgerLocation::BeginSqliteSnapshot.location())
                })?;
            let query = EventQuery::default();
            let read = self.verify(&transaction).and_then(|()| {
                read_history_rows(
                    self.database,
                    &transaction,
                    (&HistorySelection::of(&query), None),
                    (sequence - 1, sequence),
                    1,
                )
            });
            match read {
                Ok(events) => {
                    transaction.commit().map_err(|error| {
                        sql_error(error, LedgerLocation::CloseSqliteSnapshot.location())
                    })?;
                    events
                }
                Err(error) => {
                    return Err(
                        error.with_close_result(transaction.rollback().map_err(|error| {
                            sql_error(error, LedgerLocation::CloseSqliteSnapshot.location())
                        })),
                    );
                }
            }
        };
        check_read_budget(budget, 0, events.len())?;
        super::evidence::resolve_artifact_from_events(
            &events,
            selection,
            self.head,
            true,
            deadline,
            Some(self.proofs),
        )
    }

    /// One view page in one read transaction on the connection `acquire` gives (see
    /// `SqliteStorage::view_page_on_disk`). #422 QR-2: `memo`, a reader-pool thread's
    /// [`SnapshotMemo`]; the writer's own pages keep none.
    fn page<C: std::ops::DerefMut<Target = Connection>>(
        &self,
        acquire: impl FnOnce() -> GlobalLedgerResult<C>,
        (query, profile, request): (
            &EventQuery,
            ProjectionProfile,
            &RuntimeEventQueryPageRequest,
        ),
        observation: &mut Option<LedgerProjectViewObservation>,
        read: (&ReadWork, usize, usize),
        memo: Option<&mut SnapshotMemo>,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        if let Some(value) = observation {
            *value = LedgerProjectViewObservation {
                requested_limit: LedgerProjectViewCount::Observed(u64::from(request.limit())),
                max_page_events: LedgerProjectViewCount::Observed(u64::from(
                    actingcommand_contract::MAX_RUNTIME_EVENT_QUERY_EVENTS,
                )),
                max_response_bytes: LedgerProjectViewCount::from_len(
                    actingcommand_contract::MAX_RUNTIME_EVENT_QUERY_RESPONSE_BYTES,
                ),
                max_recovery_context_events: LedgerProjectViewCount::from_len(
                    MAX_QUERY_PAGE_EVENTS,
                ),
                ..LedgerProjectViewObservation::default()
            };
            value.admission.begin(Instant::now());
        }
        let admission = super::projection::page_bounds(query, profile, request, self.head);
        if let Some(value) = observation {
            value.admission.finish(Instant::now(), admission.is_ok());
        }
        let bounds = admission?;
        if let Some(value) = observation {
            value.connection.begin(Instant::now());
        }
        let acquired = acquire();
        if let Some(value) = observation {
            value.connection.finish(Instant::now(), acquired.is_ok());
        }
        let mut connection = acquired?;
        if let Some(value) = observation {
            value.with_connection.begin(Instant::now());
        }
        let completed = (|| {
            if let Some(value) = observation {
                value.begin_transaction.begin(Instant::now());
            }
            let begun = connection
                .transaction_with_behavior(TransactionBehavior::Deferred)
                .map_err(|error| {
                    sql_error(error, LedgerLocation::BeginLedgerViewSnapshot.location())
                });
            if let Some(value) = observation {
                value
                    .begin_transaction
                    .finish(Instant::now(), begun.is_ok());
            }
            let transaction = begun?;
            let operation = LedgerLocation::QueryLedgerView.location();
            let page = StatementGuard::install(&transaction, read.0, operation).and_then(|guard| {
                let page = self.read_view_page(
                    &transaction,
                    (query, profile, request),
                    bounds,
                    observation,
                    read,
                    memo,
                );
                guard.remove(operation).and(page)
            });
            let page = page.map_err(|error| {
                if read.0.interrupted(&error) {
                    ReadWork::exceeded(LedgerLocation::ProjectLedgerViewPage.location())
                } else {
                    error
                }
            });
            match page {
                Ok(page) => {
                    if let Some(value) = observation {
                        value.commit.begin(Instant::now());
                    }
                    let closed = transaction.commit().map_err(|error| {
                        sql_error(error, LedgerLocation::CloseLedgerViewSnapshot.location())
                    });
                    if let Some(value) = observation {
                        value.commit.finish(Instant::now(), closed.is_ok());
                    }
                    closed?;
                    Ok(page)
                }
                Err(error) => {
                    if let Some(value) = observation {
                        value.rollback.begin(Instant::now());
                    }
                    let closed = transaction.rollback().map_err(|error| {
                        sql_error(error, LedgerLocation::RollbackLedgerViewSnapshot.location())
                    });
                    if let Some(value) = observation {
                        value.rollback.finish(Instant::now(), closed.is_ok());
                    }
                    Err(error.with_close_result(closed))
                }
            }
        })();
        if let Some(value) = observation {
            value
                .with_connection
                .finish(Instant::now(), completed.is_ok());
            if let Ok(page) = &completed {
                value.returned_events =
                    LedgerProjectViewCount::Observed(u64::from(page.returned_count()));
                value.returned_recovery_groups =
                    LedgerProjectViewCount::from_len(page.run_recovery().len());
            }
        }
        completed
    }

    fn read_view_page(
        &self,
        connection: &Connection,
        (query, profile, request): (
            &EventQuery,
            ProjectionProfile,
            &RuntimeEventQueryPageRequest,
        ),
        (snapshot, after): (u64, u64),
        observation: &mut Option<LedgerProjectViewObservation>,
        read: (&ReadWork, usize, usize),
        mut memo: Option<&mut SnapshotMemo>,
    ) -> GlobalLedgerResult<RuntimeEventQueryPage> {
        self.verify(connection)?;
        // #422 IDLE-OV (R2): the Lab relations read every Lab anchor of the history, outside the
        // page's selection, so a statement the budget interrupts there refuses the page. They
        // are read only when the page needs them: before the selection for the Lab view, whose
        // condition they are; otherwise (M1) at the first row the selection selects among the
        // page's own rows that names a link a relation reads (the row's view memberships name
        // the Lab view as of the snapshot), and when the budget cuts them off there the page
        // ends just before that row (`LinkedRelations`). Any other selection reads nothing of
        // them (`in_view` and a stored view's condition read them for the Lab view only), and a
        // page without such a row (an empty page among them) never reads them.
        // #422 QR-2: a reader-pool page takes the relations its thread already read at this
        // snapshot (`SnapshotMemo`, which keeps a few snapshots) and reads none; relations it
        // reads are kept for the next.
        // #422 RB-1: a reader-pool page reads them from its pool's index once that is built: at
        // or before the index's end it reads nothing, past it the records after it only
        // (`lab_relations::relations_at`); before, and without one, the whole history's.
        let known = memo.as_deref().and_then(|memo| memo.lab(snapshot));
        let cell = memo.as_deref().and_then(SnapshotMemo::lab_relations);
        let no_relations = LabRelations::default();
        let lab_view = if query.view == Some(LedgerView::Lab) {
            Some(match known.clone() {
                Some(lab) => lab,
                None => Arc::new(lab_relations::relations_at(
                    connection,
                    snapshot,
                    cell.as_deref(),
                )?),
            })
        } else {
            None
        };
        let mut linked = lab_view.is_none().then(|| LinkedRelations {
            rows: usize::from(request.limit()),
            after,
            snapshot,
            relations: known,
            cell,
        });
        let selection_lab = lab_view.as_deref().unwrap_or(&no_relations);
        let view = query
            .view
            .map(|view| ViewCondition::of(view, selection_lab))
            .transpose()?;
        let selection = HistorySelection::of(query);
        let selection_limit = usize::from(request.limit()) + 1;
        // Workflow #512: the query's policy task prefix, each run judged as of the snapshot.
        let mut runs = PolicyTaskRuns::of(query, snapshot);
        if let Some(value) = observation {
            value.selection_limit = LedgerProjectViewCount::from_len(selection_limit);
            value.select_sequences.begin(Instant::now());
        }
        // #422 LN-WS (R3): a first page with a window starts at the window's first record.
        let selected = self.select_view_rows(
            connection,
            (&selection, view.as_ref()),
            (after, snapshot),
            (
                selection_limit,
                request.cursor().is_none(),
                memo.as_deref_mut(),
            ),
            (selection_lab, linked.as_mut(), runs.as_mut()),
            read,
        );
        if let Some(value) = observation {
            value
                .select_sequences
                .finish(Instant::now(), selected.is_ok());
            value.selection_work = LedgerProjectViewCount::from_len(read.0.visited());
        }
        let (selected, budget_stop) = selected?;
        let lab = lab_view.or_else(|| linked.and_then(|linked| linked.relations));
        if let Some(memo) = memo
            && let Some(lab) = &lab
        {
            memo.keep_lab(snapshot, lab);
        }
        let relations = lab.as_deref().unwrap_or(&no_relations);
        if let Some(value) = observation {
            value.selected_sequences = LedgerProjectViewCount::from_len(selected.len());
            value.project_page.begin(Instant::now());
        }
        let lab_related = |keys: &LabKeys| relations.related(keys);
        let mut run_context = |run: &RunId| self.run_rows(connection, run, snapshot, read);
        let page = super::projection::project_selected(
            selected,
            budget_stop,
            query,
            profile,
            request,
            LedgerReadScope {
                source: self.source,
                material_read: LedgerMaterialReadState::NotRequested,
                scanned_through_position: snapshot,
                read_complete: true,
                limits: Vec::new(),
            },
            snapshot,
            super::projection::PageContext {
                lab_related: &lab_related,
                run_context: &mut run_context,
                retention: Some(self.proofs),
            },
        );
        if let Some(value) = observation {
            value.project_page.finish(Instant::now(), page.is_ok());
        }
        page
    }

    /// The rows of one view page: the committed rows the query and the view select after
    /// `range.0` through `range.1`, in ledger order, at most `limit.0`, each read and
    /// authenticated on its own, at most `read.1` rows per statement. Every row read counts on
    /// `read.0`; when its budget runs out, the selection ends after that row and names it (#411
    /// A51).
    ///
    /// #422 LN-WS:
    /// - R2: each statement spans at most `read.2` sequences (`e.sequence>c AND
    ///   e.sequence<=min(c+span, through)`, which bounds an index range through the link join
    ///   too). The page's first statement spans one sequence and each later span twice the one
    ///   before, up to `read.2`; the first runs whatever the budget (`ReadWork::exempt`), so a
    ///   page that its budget stops answers a cursor past its start. A page looks at its budget
    ///   before each later span and stops at the end of the last whole statement when it is
    ///   spent, and a statement its bound interrupts (R1) ends the selection there too. The rows
    ///   and their order are those of one unbounded statement. #422 QP-1: no time bound drives a
    ///   statement, and in a statement without a per-run link the span is the only sequence range
    ///   an index can take (`history_statement`); every search of such a statement stays inside
    ///   its span, so its exempt first statement reads one sequence whatever the planner chooses.
    /// - R3: a first page (`limit.1`) with `from_timestamp_unix_ms` starts at the window's first
    ///   record (`time_start`) minus one; when the bound interrupts that lookup, the page starts
    ///   where it would have. #422 QR-2: `limit.2`, a reader-pool thread's memo, gives the first
    ///   record when the thread already looked it up (a record found, at any snapshot; none
    ///   found, at the page's snapshot), and keeps the one this page looks up (not one the bound
    ///   interrupted).
    ///
    /// #422 IDLE-OV (M1): `lab.1`, a page outside the Lab view, reads its Lab relations at the
    /// first row selected among its own rows that names a request, a correlation or a run; when
    /// the bound cuts them off there, the selection ends just before that row (`SpanRead::Stopped`
    /// at the sequence before it), or is refused when no sequence after the page's cursor
    /// precedes it.
    ///
    /// Workflow #512: `lab.2`, the query's policy task prefix (`PolicyTaskRuns`), judges each
    /// row the rest of the selection keeps by its run, looking each run up once per page
    /// (`run_policy_task_id`); a lookup the bound interrupts ends the selection just before its
    /// row, as M1's read does.
    fn select_view_rows(
        &self,
        connection: &Connection,
        (selection, view): (&HistorySelection<'_>, Option<&ViewCondition>),
        (after, snapshot): (u64, u64),
        (limit, first_page, memo): (usize, bool, Option<&mut SnapshotMemo>),
        (lab, mut linked, mut runs): (
            &LabRelations,
            Option<&mut LinkedRelations>,
            Option<&mut PolicyTaskRuns<'_>>,
        ),
        (work, page_rows, scan_rows): (&ReadWork, usize, usize),
    ) -> GlobalLedgerResult<(Vec<LedgerEventMetadata>, Option<u64>)> {
        // LN-7 (#422): a page of no rows selects none; asking a statement for no rows would read
        // nothing and never advance (as `read_history` answers a limit of 0).
        if limit == 0 {
            return Ok((Vec::new(), None));
        }
        let query = selection.query;
        let mut cursor = after.max(query.from_sequence.map_or(0, |from| from.saturating_sub(1)));
        let through = snapshot.min(query.to_sequence.unwrap_or(u64::MAX));
        if first_page
            && cursor < through
            && self.time_index
            && let Some(since) = query.from_timestamp_unix_ms
        {
            let start = match memo
                .as_deref()
                .and_then(|memo| memo.window_start(snapshot, since))
            {
                Some(first) => Ok(first),
                None => time_start(connection, since),
            };
            match start {
                Ok(first) => {
                    if let Some(memo) = memo {
                        memo.keep_window_start(snapshot, since, first);
                    }
                    cursor = match first {
                        Some(first) => cursor.max(first.saturating_sub(1)),
                        // No record is that late: the window holds none.
                        None => through,
                    };
                }
                Err(error) if work.interrupted(&error) => {}
                Err(error) => return Err(error),
            }
        }
        let scan_rows = u64::try_from(scan_rows).unwrap_or(u64::MAX).max(1);
        let mut span = 1_u64;
        let mut first_span = true;
        let mut selected = Vec::new();
        while cursor < through {
            if !first_span && work.spent_now() {
                return Ok((selected, Some(cursor)));
            }
            let end = cursor.saturating_add(span).min(through);
            work.exempt(first_span);
            let examined = self.select_span(
                connection,
                (selection, view),
                (cursor, end),
                (limit, &mut selected),
                (lab, linked.as_deref_mut(), runs.as_deref_mut()),
                (work, page_rows),
            );
            work.exempt(false);
            match examined? {
                SpanRead::Whole => cursor = end,
                SpanRead::Full => return Ok((selected, None)),
                SpanRead::Stopped(at) => return Ok((selected, Some(at))),
            }
            first_span = false;
            span = span.saturating_mul(2).min(scan_rows);
        }
        Ok((selected, None))
    }

    /// #422 LN-WS (R2): the rows of one span of a view page, after `range.0` through `range.1`,
    /// added to `page.1` until it holds `page.0`; at most `read.1` rows per statement. #422
    /// IDLE-OV (M1): `lab.1`'s relations are read when the span selects the page's first row that
    /// needs them (`LinkedRelations::read_at`).
    fn select_span(
        &self,
        connection: &Connection,
        (selection, view): (&HistorySelection<'_>, Option<&ViewCondition>),
        (after, end): (u64, u64),
        (limit, selected): (usize, &mut Vec<LedgerEventMetadata>),
        (lab, mut linked, mut runs): (
            &LabRelations,
            Option<&mut LinkedRelations>,
            Option<&mut PolicyTaskRuns<'_>>,
        ),
        (work, page_rows): (&ReadWork, usize),
    ) -> GlobalLedgerResult<SpanRead> {
        let query = selection.query;
        let mut cursor = after;
        loop {
            // #422 LN-TUNE: a statement asks for no more rows than the page can still select,
            // so no statement holds a row past the one the limit is reached at; the next page
            // starts after that row, and each row is read and authenticated once.
            let rows = page_rows.min(limit.saturating_sub(selected.len()));
            let page = match read_history_rows(
                self.database,
                connection,
                (selection, view),
                (cursor, end),
                rows,
            ) {
                Ok(page) => page,
                // R1: every sequence through the last whole statement was examined.
                Err(error) if work.interrupted(&error) => return Ok(SpanRead::Stopped(cursor)),
                Err(error) => return Err(error),
            };
            let full = page.len() >= rows;
            for event in page {
                cursor = event.sequence();
                let going_on = work.visit();
                let mut kept = selection.selects(&event) && in_view(query.view, &event, lab);
                // Workflow #512: the row's run, judged once per page by its first dispatch intent
                // at the snapshot. A lookup the bound interrupts ends the page before the row:
                // every sequence before it was examined. (A page's first span, of one sequence,
                // runs its lookup past the budget, `ReadWork::exempt`, so the page always goes
                // past its cursor.)
                if kept && let Some(runs) = runs.as_deref_mut() {
                    kept = match runs.admits(&event, |run, through| {
                        run_policy_task_id(self.database, connection, run, through)
                    }) {
                        Ok(admitted) => admitted,
                        Err(error) if work.interrupted(&error) => {
                            return Ok(SpanRead::Stopped(cursor.saturating_sub(1)));
                        }
                        Err(error) => return Err(error),
                    };
                }
                if kept {
                    // M1: the page's first own row that names a request, a correlation or a run
                    // reads the relations; a cut read ends the page before it.
                    if let Some(linked) = linked.as_deref_mut()
                        && linked.needs(selected.len(), &event)
                        && let Some(stop) = linked.read_at(connection, work, event.sequence())?
                    {
                        return Ok(SpanRead::Stopped(stop));
                    }
                    selected.push(event);
                    if selected.len() == limit {
                        return Ok(SpanRead::Full);
                    }
                }
                if !going_on {
                    return Ok(SpanRead::Stopped(cursor));
                }
            }
            if !full {
                return Ok(SpanRead::Whole);
            }
        }
    }

    /// The records of `run` at or before `snapshot` in ledger order, at most one more than a
    /// page's recovery context holds (`MAX_QUERY_PAGE_EVENTS`), through the run's link index.
    /// #422 LN-WS: each statement spans at most `read.2` sequences (R2) and holds at most
    /// `read.1` rows; once `read.0`'s budget is spent the read reads no further statement, and a
    /// statement its bound interrupts (R1) ends it: the records read so far come back with
    /// `true`, and the run's recovery context is limited (`context_limit`).
    fn run_rows(
        &self,
        connection: &Connection,
        run: &RunId,
        snapshot: u64,
        (work, page_rows, scan_rows): (&ReadWork, usize, usize),
    ) -> GlobalLedgerResult<(Vec<LedgerEventMetadata>, bool)> {
        let query = EventQuery {
            run_id: Some(*run),
            ..EventQuery::default()
        };
        let selection = HistorySelection::of(&query);
        let wanted = MAX_QUERY_PAGE_EVENTS + 1;
        let span = u64::try_from(scan_rows).unwrap_or(u64::MAX).max(1);
        let mut cursor = 0;
        let mut events = Vec::new();
        while cursor < snapshot && events.len() < wanted {
            if work.spent_now() {
                return Ok((events, true));
            }
            let end = cursor.saturating_add(span).min(snapshot);
            let rows = page_rows.min(wanted - events.len());
            let page = match read_history_rows(
                self.database,
                connection,
                (&selection, None),
                (cursor, end),
                rows,
            ) {
                Ok(page) => page,
                Err(error) if work.interrupted(&error) => return Ok((events, true)),
                Err(error) => return Err(error),
            };
            let full = page.len() >= rows;
            cursor = match page.last() {
                Some(last) if full => last.sequence(),
                _ => end,
            };
            events.extend(page.into_iter().filter(|event| selection.selects(event)));
        }
        Ok((events, false))
    }
}

impl SqliteStorage {
    /// #422 LN-WS (R1): one history page of a read that `work` bounds, in its own read
    /// transaction: its statements run under the read's statement bound while it holds the
    /// connection, removed before the transaction ends; `None` when the bound interrupted it.
    fn history_page_bounded(
        &self,
        selection: &HistorySelection<'_>,
        range: (u64, u64),
        rows: usize,
        retention: &RetentionIndex,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Option<Vec<PersistedEvent>>> {
        self.history_page_checked(selection, range, rows, retention, work, |_, _| Ok(()))
    }

    /// [`Self::history_page_bounded`] whose records `check` looks at in the page's own read
    /// transaction.
    fn history_page_checked(
        &self,
        selection: &HistorySelection<'_>,
        (after, through): (u64, u64),
        rows: usize,
        retention: &RetentionIndex,
        work: &ReadWork,
        check: impl FnOnce(&Connection, &[LedgerEventMetadata]) -> GlobalLedgerResult<()>,
    ) -> GlobalLedgerResult<Option<Vec<PersistedEvent>>> {
        let through = through.min(self.head);
        if after >= through || rows == 0 {
            return Ok(Some(Vec::new()));
        }
        let mut connection = self
            .database
            .connection(LedgerLocation::ReadSqliteSnapshot.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
        let operation = LedgerLocation::ReadSqliteSnapshot.location();
        let read = StatementGuard::install(&transaction, work, operation).and_then(|guard| {
            let read = read_history_rows(
                &self.database,
                &transaction,
                (selection, None),
                (after, through),
                rows,
            );
            guard.remove(operation).and(read)
        });
        let read = read.and_then(|metadata| {
            check(&transaction, &metadata)?;
            Ok(metadata)
        });
        let metadata = match read {
            Ok(metadata) => metadata,
            Err(error) => {
                let closed = transaction.rollback().map_err(|error| {
                    sql_error(error, LedgerLocation::CloseSqliteSnapshot.location())
                });
                if work.interrupted(&error) {
                    closed?;
                    return Ok(None);
                }
                return Err(error.with_close_result(closed));
            }
        };
        transaction
            .commit()
            .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
        drop(connection);
        metadata
            .into_iter()
            .map(|event| {
                event
                    .into_event_with_artifact_availability(&mut |reference| {
                        retention.proven_availability(reference)
                    })
                    .map_err(|error| {
                        failure(
                            error.code(),
                            LedgerLocation::ValidatePersistedEvent.location(),
                        )
                    })
            })
            .collect::<GlobalLedgerResult<Vec<_>>>()
            .map(Some)
    }
}

/// #422 LN-WS (R2): how far one span of a view page's selection got.
enum SpanRead {
    /// Every sequence of the span was examined.
    Whole,
    /// The page holds its rows (its count and one of lookahead).
    Full,
    /// The read stopped at its budget; every sequence through this one was examined.
    Stopped(u64),
}

/// #422 QR-2 fix 1 (review M1): the snapshots one reader-pool thread's [`SnapshotMemo`] keeps,
/// the least recently used dropped first. Between two pages of one caller the thread may read
/// pages of other callers (another overview, `ac_get_run` polling, the UI, a Lab subscription)
/// at their own snapshots; with room for a few snapshots, those pages no longer drop the
/// caller's.
const MEMO_SNAPSHOTS: usize = 4;
/// #422 QR-2 fix 1: the window starts one reader-pool thread's [`SnapshotMemo`] keeps the first
/// record of (exact at every snapshot), the least recently used dropped first.
const MEMO_WINDOW_STARTS: usize = 4;

/// #422 QR-2: what one reader-pool thread keeps from one of its view pages to the next (each
/// reader has its own; the writer's own pages keep none):
/// - for each of at most `MEMO_SNAPSHOTS` snapshots (fix 1), the least recently used dropped
///   first:
///   - the Lab relations through the snapshot (`read_lab_relations`, every Lab anchor of the
///     history). They are made of records at or before the snapshot, which never change, so
///     every page at that snapshot has the same ones;
///   - a window start (`from_timestamp_unix_ms`) whose lookup (`time_start`) found no record. A
///     later lookup finds none, or a record committed after the lookup, which is past the
///     snapshot, so the page selects no row either way;
/// - for each of at most `MEMO_WINDOW_STARTS` window starts (fix 1), the least recently used
///   dropped first, the first record a lookup found, at any snapshot. A `ledger_events` row, and
///   so its entry of the time index the lookup reads (`ledger_view_index_time_v1`), is only
///   ever added, with a sequence past every row committed before it: no code deletes or rewrites
///   one (retention and eviction trim `ledger_frame_refs` and `ledger_index` only, and an import
///   fills an empty database before any writer opens it). So the least sequence at or after a
///   time, once found, is what every later lookup finds, whatever the page's snapshot.
///
/// A lookup the read's bound interrupted is not kept.
///
/// Memory, per reader: at most `MEMO_SNAPSHOTS` Lab relation sets (each the set one page already
/// builds, so its size follows the history's Lab anchors, not the pages read) and
/// `MEMO_SNAPSHOTS` + `MEMO_WINDOW_STARTS` small entries; a pool has at most
/// `MAX_READER_THREADS` readers (`reader_pool.rs`).
///
/// A page that uses it, when the read budget does not stop it, has the rows, views, cursor and
/// scope it has without it. When the budget binds, the reads it saves leave more of the budget
/// to the selection: such a page may reach further (more rows, a later cursor), and a page
/// whose Lab relations' read the budget would have cut is answered.
#[derive(Default)]
pub(super) struct SnapshotMemo {
    /// The kept snapshots' values, the most recently used last.
    snapshots: VecDeque<SnapshotValues>,
    /// Window starts and the first record a lookup found at or after each, the most recently
    /// used last.
    window_starts: VecDeque<(u64, u64)>,
    /// #422 RB-1: the Lab relations of the reader's pool, shared by its readers
    /// (`lab_relations::LabRelationCell`); relations taken from it are kept per snapshot above.
    lab_relations: Option<Arc<lab_relations::LabRelationCell>>,
}

/// What a [`SnapshotMemo`] keeps at one snapshot.
struct SnapshotValues {
    snapshot: u64,
    lab: Option<Arc<LabRelations>>,
    /// A window start whose lookup found no record.
    empty_window: Option<u64>,
}

impl SnapshotMemo {
    /// #422 RB-1: the memo of a reader of the pool whose Lab relations `cell` holds.
    pub(super) fn with_lab_relations(cell: Arc<lab_relations::LabRelationCell>) -> Self {
        Self {
            lab_relations: Some(cell),
            ..Self::default()
        }
    }

    /// #422 RB-1: the Lab relations of the reader's pool.
    fn lab_relations(&self) -> Option<Arc<lab_relations::LabRelationCell>> {
        self.lab_relations.clone()
    }

    /// The Lab relations kept at `snapshot`.
    fn lab(&self, snapshot: u64) -> Option<Arc<LabRelations>> {
        self.values(snapshot).and_then(|values| values.lab.clone())
    }

    /// Keeps `lab`, the Lab relations through `snapshot`.
    fn keep_lab(&mut self, snapshot: u64, lab: &Arc<LabRelations>) {
        let lab = Arc::clone(lab);
        self.keep(snapshot, |values| values.lab = Some(lab));
    }

    /// The first record of the window that starts at `since`, for a page at `snapshot`, when
    /// this memo holds it (`Some(None)`: no record is that late).
    fn window_start(&self, snapshot: u64, since: u64) -> Option<Option<u64>> {
        self.window_starts
            .iter()
            .find(|(known, _)| *known == since)
            .map(|(_, first)| Some(*first))
            .or_else(|| {
                self.values(snapshot)
                    .filter(|values| values.empty_window == Some(since))
                    .map(|_| None)
            })
    }

    /// Keeps `first`, what a lookup at `snapshot` found as the first record of the window that
    /// starts at `since`: a record for every snapshot, no record for `snapshot` only.
    fn keep_window_start(&mut self, snapshot: u64, since: u64, first: Option<u64>) {
        match first {
            Some(first) => {
                self.window_starts.retain(|(known, _)| *known != since);
                if self.window_starts.len() >= MEMO_WINDOW_STARTS {
                    self.window_starts.pop_front();
                }
                self.window_starts.push_back((since, first));
            }
            None => self.keep(snapshot, |values| values.empty_window = Some(since)),
        }
    }

    fn values(&self, snapshot: u64) -> Option<&SnapshotValues> {
        self.snapshots
            .iter()
            .find(|values| values.snapshot == snapshot)
    }

    /// Updates the values kept at `snapshot`, which become the most recently used; a snapshot
    /// not kept yet gets new values, and the least recently used one is dropped when
    /// `MEMO_SNAPSHOTS` are kept.
    fn keep(&mut self, snapshot: u64, update: impl FnOnce(&mut SnapshotValues)) {
        let index = self
            .snapshots
            .iter()
            .position(|values| values.snapshot == snapshot);
        let kept = index.and_then(|index| self.snapshots.remove(index));
        let mut values = kept.unwrap_or(SnapshotValues {
            snapshot,
            lab: None,
            empty_window: None,
        });
        update(&mut values);
        if self.snapshots.len() >= MEMO_SNAPSHOTS {
            self.snapshots.pop_front();
        }
        self.snapshots.push_back(values);
    }
}

/// #422 IDLE-OV (M1): the Lab relations of a view page outside the Lab view. They are read at
/// the first row its selection selects among the page's own rows (`rows`, not its lookahead)
/// that names a request, a correlation or a run, so a page reads them no later in its work than
/// at that row, and a page without such a row never reads them (`relations` stays `None`).
/// #422 QR-2: a reader-pool page starts with the relations its thread kept at the page's
/// snapshot (`SnapshotMemo`), when it has them, and then reads none. #422 RB-1: a reader-pool
/// page reads them from its pool's index (`cell`) once that is built.
struct LinkedRelations {
    /// The page's own rows (its `limit`).
    rows: usize,
    /// The page's cursor (0 on a first page).
    after: u64,
    snapshot: u64,
    relations: Option<Arc<LabRelations>>,
    /// #422 RB-1: the Lab relations of the reader's pool; a writer's page has none.
    cell: Option<Arc<lab_relations::LabRelationCell>>,
}

impl LinkedRelations {
    /// Whether `event`, about to be the page's row after its `selected` rows, reads the
    /// relations: none was read yet, it is one of the page's own rows and it names a link a
    /// relation reads.
    fn needs(&self, selected: usize, event: &LedgerEventMetadata) -> bool {
        self.relations.is_none()
            && selected < self.rows
            && LabKeys::of(event.links()).names_a_relation_link()
    }

    /// Reads the relations at the selected row `sequence`. `Some(stop)` when the read's bound cut
    /// them off: the page ends just before that row (`stop`, the sequence before it, through
    /// which every sequence was examined) and answers incomplete with the rows before it. When
    /// no sequence after the page's cursor precedes the row, the page could not go on past it,
    /// and the cut is the page's refusal (`ledger_read_budget_exceeded`), as a page that read
    /// its relations before its selection was refused when they were cut.
    fn read_at(
        &mut self,
        connection: &Connection,
        work: &ReadWork,
        sequence: u64,
    ) -> GlobalLedgerResult<Option<u64>> {
        // A page's first span runs past the budget (`ReadWork::exempt`); its relations, a
        // statement of their own, never do. #422 RB-1: from the pool's index once it is built.
        let exempt = work.is_exempt();
        work.exempt(false);
        let read = lab_relations::relations_at(connection, self.snapshot, self.cell.as_deref());
        work.exempt(exempt);
        let stop = sequence.saturating_sub(1);
        match read {
            Ok(relations) => {
                self.relations = Some(Arc::new(relations));
                Ok(None)
            }
            Err(error) if work.interrupted(&error) && stop > self.after => Ok(Some(stop)),
            Err(error) => Err(error),
        }
    }
}

/// #422 LN-WS (R3): the statement of a window's first record: the least sequence among every
/// record at or after a time, through the time index alone (`ledger_view_index_time_v1`, index
/// `(timestamp_unix_ms, sequence)`); its work follows the records at or after that time, and it
/// is exact whatever the records' order of times.
const TIME_START: &str = "SELECT MIN(sequence) FROM ledger_events INDEXED BY ledger_view_index_time_v1 WHERE timestamp_unix_ms>=?";

/// #422 LN-WS (R3): the sequence of the first record at or after `since`; `None` when there is
/// none.
fn time_start(connection: &Connection, since: u64) -> GlobalLedgerResult<Option<u64>> {
    let rows = read_rows_bound(
        connection,
        TIME_START,
        &[SqlValue::Integer(encode(since))],
        None,
        &mut 0,
        false,
    )?;
    match rows.as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Null] => Ok(None),
            [SqlValue::Integer(sequence)] => Ok(Some(decode(*sequence))),
            _ => Err(failure(
                LedgerCode::InvalidEventInteger.code(),
                LedgerLocation::ReadSqliteRow.location(),
            )),
        },
        _ => Err(failure(
            LedgerCode::InvalidEventInteger.code(),
            LedgerLocation::ReadSqliteRow.location(),
        )),
    }
}

/// Workflow #512: the policy task id of `run` as of `through` (`PolicyTaskRuns`): the `task_id`
/// of the run's first `policy.dispatch_intent` at or before `through`, `None` for a run without
/// one. One statement driven by the run's link index (`ledger_links_run`, the event type written
/// with a `+`, `history_statement`), as a query by the run reads it: it reads the run's link rows
/// in ledger order up to its first intent, which the Runtime records as the run's first record,
/// or all of them through `through` for a run without one, and authenticates at most one record.
fn run_policy_task_id(
    database: &RuntimeDatabase,
    connection: &Connection,
    run: &RunId,
    through: u64,
) -> GlobalLedgerResult<Option<String>> {
    let query = PolicyTaskRuns::intent_query(*run);
    let intents = read_history_rows(
        database,
        connection,
        (&HistorySelection::of(&query), None),
        (0, through),
        1,
    )?;
    Ok(intents
        .first()
        .and_then(dispatched_task_id)
        .map(str::to_owned))
}

/// #422 LN-WS (R1): the statement bound of a read on the shared connection, installed while the
/// read holds the connection (`sqlite3_progress_handler`) and removed before it lets the
/// connection go, so no write ever runs under it; another thread never interrupts the connection
/// (an interrupt from elsewhere could hit the writer's next commit).
struct StatementGuard<'c> {
    connection: Option<&'c Connection>,
}

impl<'c> StatementGuard<'c> {
    /// Installs `work`'s statement bound on `connection`; a read without one installs nothing.
    fn install(
        connection: &'c Connection,
        work: &ReadWork,
        operation: Location,
    ) -> GlobalLedgerResult<Self> {
        let Some(bound) = work.statement_bound() else {
            return Ok(Self { connection: None });
        };
        let bound = Arc::clone(bound);
        connection
            .progress_handler(bound.check_vm_steps(), Some(move || bound.progress()))
            .map_err(|error| sql_error(error, operation))?;
        Ok(Self {
            connection: Some(connection),
        })
    }

    /// Removes the bound; a removal that fails is the read's failure.
    fn remove(mut self, operation: Location) -> GlobalLedgerResult<()> {
        match self.connection.take() {
            Some(connection) => connection
                .progress_handler(0, None::<fn() -> bool>)
                .map_err(|error| sql_error(error, operation)),
            None => Ok(()),
        }
    }
}

impl Drop for StatementGuard<'_> {
    /// Only a read that unwinds leaves its bound installed until here. The removal cannot fail
    /// for a connection that owns its handle (rusqlite checks only that), and no caller is left
    /// to answer.
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take() {
            let _ = connection.progress_handler(0, None::<fn() -> bool>);
        }
    }
}

/// Whether `event` is in `view` at a page's snapshot (`lab`: the Lab relations through it).
fn in_view<E: LedgerEventRead>(view: Option<LedgerView>, event: &E, lab: &LabRelations) -> bool {
    view.is_none_or(|view| {
        view.contains(
            event.event_type(),
            event.severity(),
            event.origin().source(),
            view == LedgerView::Lab && lab.related(&LabKeys::of(event.links())),
        )
    })
}

/// Creates the stored views a database lacks over the history its writer open verified (`head`
/// and its record hash `hash`). LN-8 (#422, LEAN-L §3.2 step 2): no history row is read again;
/// in the write transaction the keyed meta row must still name that head and hash, and the
/// stored rows must end at that head.
fn upgrade_views(
    database: &RuntimeDatabase,
    head: u64,
    hash: Option<&str>,
) -> GlobalLedgerResult<()> {
    let mut connection = database.connection(LedgerLocation::UpgradeLedgerViews.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, LedgerLocation::BeginLedgerViewUpgrade.location()))?;
    let result = (|| {
        refuse_unsupported_format(&transaction)?;
        if !views::installed(&transaction)? {
            let current = authenticated_extent(database, &transaction)?.map(|(_, current)| current);
            if current != Some(head)
                || meta_head_hash(&transaction, head)?.as_deref() != hash
                || !rows_end_at(&transaction, head, None)?
            {
                return Err(failure(
                    LedgerCode::LedgerSnapshotBoundaryMismatch.code(),
                    LedgerLocation::UpgradeLedgerViews.location(),
                ));
            }
            views::deploy(&transaction)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => transaction
            .commit()
            .map_err(|error| sql_error(error, LedgerLocation::CommitLedgerViewUpgrade.location())),
        Err(error) => Err(
            error.with_close_result(transaction.rollback().map_err(|error| {
                sql_error(error, LedgerLocation::RollbackLedgerViewUpgrade.location())
            })),
        ),
    }
}

/// Verified immutable candidate facts. Physical observations belong to their backend.
pub struct SqliteLedgerReadOnly {
    events: Vec<PersistedEvent>,
    indexes: EventIndexes,
    /// Workflow #285 R2: see [`Self::unreadable_segments`].
    unreadable_segments: u64,
}

impl SqliteLedgerReadOnly {
    pub(super) fn open<F>(
        config: GlobalLedgerReadOnlyConfig,
        database: Arc<RuntimeDatabase>,
        mut verifier: F,
    ) -> GlobalLedgerResult<Self>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        validate_root(&config.root, &database)?;
        let raw = read_snapshot(&database, config.budget)?;
        let unreadable_segments = raw.reclaimed.unreadable_through(u64::MAX);
        let (events, _) = verify_snapshot(&database, raw, &mut Some(&mut verifier))?;
        Ok(Self {
            indexes: EventIndexes::from_events(&events),
            events,
            unreadable_segments,
        })
    }

    pub(super) fn open_formal<F>(
        database: &RuntimeDatabase,
        budget: ReadBudget,
        mut verifier: F,
    ) -> GlobalLedgerResult<Self>
    where
        F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
    {
        let raw = read_snapshot(database, budget)?;
        let marker = SqliteMarker::parse(&raw.meta)?;
        let unreadable_segments = raw.reclaimed.unreadable_through(u64::MAX);
        let (events, _) = verify_snapshot(database, raw, &mut Some(&mut verifier))?;
        if marker.state != "ready" {
            return Err(failure(
                LedgerCode::LedgerCandidateNotProduction.code(),
                LedgerLocation::OpenRuntimeEvidence.location(),
            ));
        }
        Ok(Self {
            indexes: EventIndexes::from_events(&events),
            events,
            unreadable_segments,
        })
    }

    /// Workflow #375 R5a: `open_formal` for the maintenance binding read, which reads no
    /// artifact material; a reference without an eviction proof stays `Unrecorded`.
    pub(super) fn open_formal_unread(
        database: &RuntimeDatabase,
        budget: ReadBudget,
    ) -> GlobalLedgerResult<Self> {
        let raw = read_snapshot(database, budget)?;
        let marker = SqliteMarker::parse(&raw.meta)?;
        let unreadable_segments = raw.reclaimed.unreadable_through(u64::MAX);
        let (events, _) = verify_snapshot_unread(database, raw, &mut LedgerOpenTiming::default())?;
        if marker.state != "ready" {
            return Err(failure(
                LedgerCode::LedgerCandidateNotProduction.code(),
                LedgerLocation::OpenRuntimeEvidence.location(),
            ));
        }
        Ok(Self {
            indexes: EventIndexes::from_events(&events),
            events,
            unreadable_segments,
        })
    }

    /// #422 LN-VERIFY: `ledger-maintenance verify` without flags on a formal root: the start's
    /// verification of its ledger (`verify_open_tail`: the format and the views, the keyed meta row
    /// and head, the stored rows ending at that head, their contiguity, and the newest `tail` rows
    /// authenticated with this binary's decoder), in one read transaction, holding one chunk of
    /// rows at a time. It takes none of the writer's steps after that (no view or index build, no
    /// frame index fill, no retention read, no dump import, no record) and reads no other row.
    /// Returns the root's storage status at that head.
    pub(super) fn verify_formal_bounded(
        database: &RuntimeDatabase,
        deadline: Instant,
        tail: usize,
        timing: &mut LedgerOpenTiming,
    ) -> GlobalLedgerResult<super::LedgerStorageStatus> {
        let verified = verify_open_tail(
            database,
            (Instant::now(), deadline),
            (tail, TailOpen::Maintenance),
            timing,
        )?;
        Ok(verified.marker.status_at(
            verified.head,
            verified.head_hash,
            verified.unreadable_segments,
        ))
    }

    /// Workflow #375 H2: the single complete read of `ledger-maintenance verify --full` on a formal
    /// root. Like the writer open it is bounded by the head of the keyed meta row,
    /// authenticated first in the same read transaction, and by the deadline; it has no
    /// event or byte cap. Returns the restored events and the root's storage status (the
    /// receipt's `ledger`, as `status` computes it). Workflow #375 R5a: it reads no artifact
    /// material. `timing` keeps the phases that ran, also when an error is returned.
    pub(super) fn read_formal_verified(
        database: &RuntimeDatabase,
        deadline: Instant,
        timing: &mut LedgerOpenTiming,
    ) -> GlobalLedgerResult<(Vec<PersistedEvent>, super::LedgerStorageStatus)> {
        let started = Instant::now();
        let raw = read_formal_snapshot(database, deadline);
        timing.sql_read_ms = elapsed_ms(started);
        let (raw, stored_refs, stored_facts) = raw?;
        timing.events = raw.events.len() as u64;
        let marker = SqliteMarker::parse(&raw.meta)?;
        let unreadable_segments = raw.reclaimed.unreadable_through(u64::MAX);
        let (events, hash) = verify_snapshot_unread(database, raw, timing)?;
        // #422 LN-7c R (final-query.md §3.4): the frame index rows inside their extent. A
        // difference marks the extent untrusted (the next writer open rebuilds the index) and
        // still fails the tool run.
        if let Some(stored_refs) = &stored_refs
            && let Err(mut error) = frame_refs::verify_stored(&events, stored_refs)
        {
            append_detail(
                &mut error,
                match frame_refs::mark_untrusted(database) {
                    Ok(()) => "extent=untrusted",
                    Err(_) => "extent_mark_failed",
                },
            );
            return Err(error);
        }
        // Workflow #468 S2b (ledger-observer.md §11.9): the run index rows inside their extent. A
        // difference fails the tool run, which writes nothing (the Runtime's fill resets the
        // index); a root without the extent is not compared.
        if let Some(stored_facts) = &stored_facts {
            run_facts::verify_stored(&events, stored_facts)?;
        }
        let status = marker.status(&events, hash, unreadable_segments);
        Ok((events, status))
    }

    /// Workflow #285 R2: how many segments the read found whose row of `ledger_reclaimed` cannot be
    /// trusted (`Reclaimed::unreadable_through`).
    pub(super) fn unreadable_segments(&self) -> u64 {
        self.unreadable_segments
    }
    pub fn events(&self) -> &[PersistedEvent] {
        &self.events
    }
    pub fn query(&self, query: &EventQuery) -> Vec<PersistedEvent> {
        self.indexes.query(&self.events, query)
    }
    pub fn query_page(
        &self,
        query: &EventQuery,
        after: u64,
        through: u64,
        limit: usize,
    ) -> GlobalLedgerResult<Vec<PersistedEvent>> {
        if !(1..=MAX_QUERY_PAGE_EVENTS).contains(&limit) || after > through {
            return Err(GlobalLedgerError::request(
                LedgerCode::InvalidQueryPage.code(),
                LedgerLocation::QueryReadOnlyEventPage.location(),
            ));
        }
        Ok(self
            .indexes
            .query_page(&self.events, query, after, through, limit))
    }
    pub fn latest_sequence(&self) -> u64 {
        self.events.last().map_or(0, PersistedEvent::sequence)
    }
}

fn validate_root(root: &std::path::Path, database: &RuntimeDatabase) -> GlobalLedgerResult<()> {
    let root = root.canonicalize().map_err(|error| {
        GlobalLedgerError::io(
            LedgerCode::LedgerIo.code(),
            LedgerLocation::ResolveCandidateRoot.location(),
            &error,
        )
    })?;
    if root.join("segments").exists() {
        return Err(failure(
            LedgerCode::CandidateSegmentRootPresent.code(),
            LedgerLocation::OpenSqliteLedger.location(),
        ));
    }
    let database_root = database.root().canonicalize().map_err(|error| {
        GlobalLedgerError::io(
            LedgerCode::LedgerIo.code(),
            LedgerLocation::ResolveDatabaseRoot.location(),
            &error,
        )
    })?;
    if root != database_root {
        return Err(failure(
            LedgerCode::LedgerDatabaseRootMismatch.code(),
            LedgerLocation::OpenSqliteLedger.location(),
        ));
    }
    Ok(())
}

fn initialize(database: &RuntimeDatabase, first_use: bool) -> GlobalLedgerResult<()> {
    let mut connection = database.connection(LedgerLocation::InitializeSqliteLedger.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| sql_error(error, LedgerLocation::BeginLedgerSchema.location()))?;
    let result = (|| {
        refuse_unsupported_format(&transaction)?;
        let tables: i64 = transaction.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('ledger_events','ledger_links','ledger_artifacts','ledger_meta')", [], |row| row.get(0))
        .map_err(|error| sql_error(error, LedgerLocation::InspectLedgerSchema.location()))?;
        match tables {
            0 if first_use => {
                require_empty_format(&transaction)?;
                transaction
                    .execute_batch(include_str!("sqlite/schema.sql"))
                    .map_err(|error| {
                        sql_error(error, LedgerLocation::InitializeLedgerSchema.location())
                    })?;
                views::deploy(&transaction)?;
                frame_refs::insert_extent(&transaction, 1, 0)?;
                run_facts::insert_extent(&transaction, 1, 0)?;
                insert_row(
                    &transaction,
                    "ledger_meta",
                    META_COLUMNS,
                    &meta_row(database, 1, 0, None),
                )?;
            }
            4 => {}
            _ => {
                return Err(failure(
                    LedgerCode::LedgerSchemaIncomplete.code(),
                    LedgerLocation::InitializeSqliteLedger.location(),
                ));
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => transaction
            .commit()
            .map_err(|error| sql_error(error, LedgerLocation::CommitLedgerSchema.location())),
        Err(error) => Err(error.with_close_result(
            transaction
                .rollback()
                .map_err(|error| sql_error(error, LedgerLocation::RollbackLedgerSchema.location())),
        )),
    }
}

struct RawSnapshot {
    format_version: i64,
    events: Vec<SqlRow>,
    links: Vec<SqlRow>,
    artifacts: Vec<SqlRow>,
    meta: SqlRow,
    budget: ReadBudget,
    bytes: u64,
    /// Present only for `read_prefix_snapshot`.
    bound: Option<PrefixBound>,
    /// Workflow #285 R2: the reclaimed records, read in the rows' own transaction.
    reclaimed: Reclaimed<'static>,
}

/// Workflow #363: the extent of a prefix read, taken from the keyed head row that was
/// authenticated in the same read transaction before any history row was read.
#[derive(Clone, Copy)]
struct PrefixBound {
    /// The last row read: the declared prefix, or a migrated root's cutover completion.
    through: u64,
    /// The authenticated head, at least `through`.
    head: u64,
}

fn read_snapshot(
    database: &RuntimeDatabase,
    budget: ReadBudget,
) -> GlobalLedgerResult<RawSnapshot> {
    check_read_budget(budget, 0, 0)?;
    let mut connection = database.connection(LedgerLocation::ReadSqliteSnapshot.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let raw = read_snapshot_connection(database, &transaction, budget)?;
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(raw)
}

/// `read_snapshot` for `ledger-maintenance verify --full` (LN-8: the writer open reads only the
/// tail, `verify_open_tail`; #422 LN-VERIFY: so does `verify` without flags): the keyed meta row
/// is authenticated first in the same read transaction,
/// and the read is bounded by its head sequence and the caller's deadline rather than by
/// maintenance material limits. #422 LN-7c R: the frame index's extent and rows are read in the
/// same transaction; Workflow #468 S2b: so are the run index's.
fn read_formal_snapshot(
    database: &RuntimeDatabase,
    deadline: Instant,
) -> GlobalLedgerResult<FormalSnapshot> {
    check_read_budget(Some((u64::MAX, usize::MAX, deadline)), 0, 0)?;
    let mut connection = database.connection(LedgerLocation::ReadSqliteSnapshot.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let head = match authenticated_extent(database, &transaction)? {
        Some((marker, head)) if marker.state == "ready" => head,
        _ => {
            return Err(failure(
                SharedCode::LedgerMigrationRequired.code(),
                LedgerLocation::OpenRuntimeLedger.location(),
            ));
        }
    };
    let head = usize::try_from(head).map_err(|_| {
        failure(
            LedgerCode::LedgerSnapshotOverflow.code(),
            LedgerLocation::BoundSqliteSnapshot.location(),
        )
    })?;
    let raw = read_snapshot_connection(database, &transaction, Some((u64::MAX, head, deadline)))?;
    let stored_refs = frame_refs::read_stored(&transaction)?;
    let stored_facts = run_facts::read_stored(&transaction)?;
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok((raw, stored_refs, stored_facts))
}

/// What `read_formal_snapshot` read: the rows, the frame index (#422 LN-7c R) and the run index
/// (Workflow #468 S2b) of a root that has them.
type FormalSnapshot = (
    RawSnapshot,
    Option<frame_refs::StoredFrameRefs>,
    Option<run_facts::StoredRunFacts>,
);

/// Workflow #363: `read_snapshot` bounded by a declared prefix. In one read transaction the
/// keyed meta row is authenticated first, then only the rows `1..=L` of the three tables are
/// read, where `L` is `through` or, on a migrated root, at least its cutover completion
/// (the marker check needs it). Rows after `L` are never read.
fn read_prefix_snapshot(
    database: &RuntimeDatabase,
    budget: ReadBudget,
    through: u64,
) -> GlobalLedgerResult<RawSnapshot> {
    check_read_budget(budget, 0, 0)?;
    let mut connection = database.connection(LedgerLocation::ReadSqliteSnapshot.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    refuse_unsupported_format(&transaction)?;
    views::installed(&transaction)?;
    // The caller found the four ledger tables; their absence now is a fatal inconsistency.
    let Some((marker, head)) = authenticated_extent(database, &transaction)? else {
        return Err(failure(
            LedgerCode::LedgerMetaMissing.code(),
            LedgerLocation::ReadSqlitePrefix.location(),
        ));
    };
    if marker.state != "ready" {
        return Err(failure(
            LedgerCode::LedgerCandidateNotProduction.code(),
            LedgerLocation::OpenRuntimeEvidence.location(),
        ));
    }
    if through > head {
        return Err(GlobalLedgerError::request(
            LedgerCode::LedgerPrefixBeyondHead.code(),
            LedgerLocation::ReadSqlitePrefix.location(),
        )
        .with_detail(format!("through_sequence {through} exceeds head {head}")));
    }
    let through = marker
        .migration
        .as_ref()
        .map_or(through, |record| through.max(record.cutover_sequence));
    let last = encode(through);
    let mut bytes = 0;
    let meta = read_meta_with_budget(&transaction, budget, &mut bytes)?;
    let events = read_rows(
        &transaction,
        &format!(
            "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence<={last} ORDER BY sequence"
        ),
        budget,
        &mut bytes,
        true,
    )?;
    let links = read_rows(
        &transaction,
        &format!(
            "SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence<={last} ORDER BY sequence"
        ),
        budget,
        &mut bytes,
        false,
    )?;
    let artifacts = read_rows(
        &transaction,
        &format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence<={last} ORDER BY sequence,ordinal"
        ),
        budget,
        &mut bytes,
        false,
    )?;
    let format_version = format_version(&transaction)?;
    let reclaimed =
        Reclaimed::snapshot(format_version, database, &transaction, budget, &mut bytes)?;
    let raw = RawSnapshot {
        format_version,
        events,
        links,
        artifacts,
        meta,
        budget,
        bytes,
        bound: Some(PrefixBound { through, head }),
        reclaimed,
    };
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(raw)
}

/// What one `read_selected` read (Workflow #375 R375-3).
pub(super) struct SelectedRead {
    /// The authenticated rows of the selected types, in ledger order.
    pub(super) events: Vec<LedgerEventMetadata>,
    /// The authenticated head of the keyed meta row.
    pub(super) head_sequence: u64,
}

/// Workflow #375 R375-3: in one read transaction, the keyed meta row, the contiguity of the
/// stored sequences (`1..=head`), the head row and the rows of `event_types`, each read and
/// authenticated once on its own (decode, metadata, stored sequence, predecessor hash, tag and
/// index columns) with its link and artifact rows. Rows of other types are never read, so this
/// read does not establish their integrity; the migrated-prefix digest is not run.
pub(super) fn read_selected(
    database: &RuntimeDatabase,
    event_types: &[EventType],
    budget: ReadBudget,
) -> GlobalLedgerResult<SelectedRead> {
    check_read_budget(budget, 0, 0)?;
    let mut connection = database.connection(LedgerLocation::ReadSqliteSnapshot.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let read = read_selected_rows(database, &transaction, event_types, budget)?;
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(read)
}

fn read_selected_rows(
    database: &RuntimeDatabase,
    connection: &Connection,
    event_types: &[EventType],
    budget: ReadBudget,
) -> GlobalLedgerResult<SelectedRead> {
    refuse_unsupported_format(connection)?;
    // A different view schema refuses; absent views leave the selection to a table scan.
    views::installed(connection)?;
    let (head, head_hash) = authenticated_head(database, connection)?;
    let mut reader = RowReader::new(database, connection, budget);
    verify_sequence_extent(
        &mut reader.reclaimed,
        connection,
        head,
        budget,
        &mut reader.bytes,
    )?;
    let mut types = Vec::with_capacity(event_types.len());
    for event_type in event_types {
        types.push(SqlValue::Text(views::key(event_type)?));
    }
    let placeholders = vec!["?"; types.len()].join(",");
    let selected =
        format!("SELECT sequence FROM ledger_events WHERE event_type IN ({placeholders})");
    let mut rows = read_rows_bound(
        connection,
        &format!(
            "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE event_type IN ({placeholders}) ORDER BY sequence"
        ),
        &types,
        budget,
        &mut reader.bytes,
        true,
    )?;
    let selected_count = rows.len();
    let head_value = [SqlValue::Integer(encode(head))];
    // The head is read once: a selected head is already the last selected row.
    let head_unselected =
        head != 0 && rows.last().and_then(|row| row.first()) != Some(&head_value[0]);
    if head_unselected {
        let head_rows = read_rows_bound(
            connection,
            &format!("SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence=?"),
            &head_value,
            budget,
            &mut reader.bytes,
            true,
        )?;
        let [head_row] = <[SqlRow; 1]>::try_from(head_rows).map_err(|_| {
            failure(
                LedgerCode::SequenceDiscontinuity.code(),
                LedgerLocation::RecoverSequence.location(),
            )
        })?;
        rows.push(head_row);
    }
    let mut metadata = Vec::with_capacity(rows.len());
    let mut expected_links = Vec::with_capacity(rows.len());
    let mut expected_artifacts = Vec::new();
    for row in rows {
        let (event, links, artifacts) = reader.authenticate(row, metadata.len() + 1)?;
        expected_links.push(links);
        expected_artifacts.extend(artifacts);
        metadata.push(event);
    }
    let mut links = read_rows_bound(
        connection,
        &format!(
            "SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence IN ({selected}) ORDER BY sequence"
        ),
        &types,
        budget,
        &mut reader.bytes,
        false,
    )?;
    let mut artifacts = read_rows_bound(
        connection,
        &format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence IN ({selected}) ORDER BY sequence,ordinal"
        ),
        &types,
        budget,
        &mut reader.bytes,
        false,
    )?;
    if head_unselected {
        links.extend(read_rows_bound(
            connection,
            &format!("SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence=?"),
            &head_value,
            budget,
            &mut reader.bytes,
            false,
        )?);
        artifacts.extend(read_rows_bound(
            connection,
            &format!(
                "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence=? ORDER BY ordinal"
            ),
            &head_value,
            budget,
            &mut reader.bytes,
            false,
        )?);
    }
    if links != expected_links || artifacts != expected_artifacts {
        return Err(failure(
            LedgerCode::LedgerIndexMismatch.code(),
            LedgerLocation::VerifySqliteRelations.location(),
        ));
    }
    // The last row read is the head: its authenticated hash is the meta row's head hash.
    if reader.last.take().map(|(_, hash)| hash) != head_hash {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    check_read_budget(budget, reader.bytes, metadata.len())?;
    metadata.truncate(selected_count);
    Ok(SelectedRead {
        events: metadata,
        head_sequence: head,
    })
}

/// Rows per statement of a newest-first read (RL-1c fix 2), as a range read's chunks.
const NEWEST_CHUNK_ROWS: usize = RANGE_CHUNK_ROWS;

/// ROUT-L RL-1c fix 2 (#411 M2): the statement of one chunk of a newest-first read: the rows of a
/// type at or below a sequence, newest first, through the type index (`ledger_view_index_type_v1`,
/// `event_type=? AND sequence<?`, no sort).
fn newest_statement() -> String {
    format!(
        "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE event_type=? AND sequence<=? ORDER BY sequence DESC LIMIT {NEWEST_CHUNK_ROWS}"
    )
}

/// ROUT-L RL-1c fix 3 (#411 M1): the ledger's latest time, one entry of the time index
/// (`ledger_view_index_time_v1`, `timestamp_unix_ms, sequence`).
const LATEST_TIME: &str = "SELECT MAX(timestamp_unix_ms) FROM ledger_events";

/// ROUT-L RL-1c fix 3 (#411 M1): the newest row at a time, through the time index
/// (`timestamp_unix_ms=?`, its sequences newest first, no sort).
fn latest_time_row_statement() -> String {
    format!(
        "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE timestamp_unix_ms=? ORDER BY sequence DESC LIMIT 1"
    )
}

/// ROUT-L RL-1c fix 2 (#411 M2, A24): the ledger's latest time, the maximum `timestamp_unix_ms`
/// of the rows of this read transaction. RL-1c fix 3 (#411 M1): both statements read through the
/// time index (`ledger_view_index_time_v1`, `timestamp_unix_ms, sequence`): [`LATEST_TIME`], one
/// index entry, then the newest row at that time, one row, authenticated on its own with its link
/// and artifact rows.
fn read_latest_time(
    database: &RuntimeDatabase,
    connection: &Connection,
    budget: ReadBudget,
) -> GlobalLedgerResult<Option<u64>> {
    let mut reader = RowReader::new(database, connection, budget);
    let maximum = read_rows(connection, LATEST_TIME, budget, &mut reader.bytes, false)?;
    let time = match maximum.as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Null] => None,
            [SqlValue::Integer(time)] => Some(*time),
            _ => {
                return Err(failure(
                    LedgerCode::InvalidEventInteger.code(),
                    LedgerLocation::ReadSqliteRow.location(),
                ));
            }
        },
        _ => {
            return Err(failure(
                LedgerCode::InvalidEventInteger.code(),
                LedgerLocation::ReadSqliteRow.location(),
            ));
        }
    };
    let Some(time) = time else {
        return Ok(None);
    };
    let rows = read_rows_bound(
        connection,
        &latest_time_row_statement(),
        &[SqlValue::Integer(time)],
        budget,
        &mut reader.bytes,
        false,
    )?;
    // The maximum was read in this transaction, so a row holds it; none is a broken index.
    let Some(row) = rows.into_iter().next() else {
        return Err(failure(
            LedgerCode::LedgerIndexMismatch.code(),
            LedgerLocation::ReadSqliteRow.location(),
        ));
    };
    let (event, links, artifacts) = reader.authenticate(row, 1)?;
    let latest = event.timestamp_unix_ms();
    check_row_relations(&mut reader, event.sequence(), links, artifacts)?;
    Ok(Some(latest))
}

/// The link and artifact rows of one row read on its own (`sequence`) must be the ones it
/// requires (`links`, `artifacts`), as the head row's are checked.
fn check_row_relations(
    reader: &mut RowReader<'_>,
    sequence: u64,
    links: SqlRow,
    artifacts: Vec<SqlRow>,
) -> GlobalLedgerResult<()> {
    let value = [SqlValue::Integer(encode(sequence))];
    let stored_links = read_rows_bound(
        reader.connection,
        &format!("SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence=?"),
        &value,
        reader.budget,
        &mut reader.bytes,
        false,
    )?;
    let stored_artifacts = read_rows_bound(
        reader.connection,
        &format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence=? ORDER BY ordinal"
        ),
        &value,
        reader.budget,
        &mut reader.bytes,
        false,
    )?;
    if stored_links != [links] || stored_artifacts != artifacts {
        return Err(failure(
            LedgerCode::LedgerIndexMismatch.code(),
            LedgerLocation::VerifySqliteRelations.location(),
        ));
    }
    Ok(())
}

/// The keyed meta row of a ready ledger, authenticated in this read transaction: its head
/// sequence and head record hash (Workflow #375 R375-3; shared with Workflow #411 A4). No history
/// row is read.
fn authenticated_head(
    database: &RuntimeDatabase,
    connection: &Connection,
) -> GlobalLedgerResult<(u64, Option<String>)> {
    let head = ready_sequence(authenticated_extent(database, connection)?)?;
    Ok((head, meta_head_hash(connection, head)?))
}

fn ready_sequence(extent: Option<(SqliteMarker, u64)>) -> GlobalLedgerResult<u64> {
    let Some((marker, head)) = extent else {
        return Err(failure(
            LedgerCode::LedgerMetaMissing.code(),
            LedgerLocation::ReadSqliteMeta.location(),
        ));
    };
    if marker.state != "ready" {
        return Err(failure(
            LedgerCode::LedgerCandidateNotProduction.code(),
            LedgerLocation::OpenRuntimeEvidence.location(),
        ));
    }
    Ok(head)
}

/// The head record hash of the keyed meta row whose head `authenticated_extent` authenticated in
/// this read transaction.
fn meta_head_hash(connection: &Connection, head: u64) -> GlobalLedgerResult<Option<String>> {
    match read_meta(connection)?.get(4) {
        Some(SqlValue::Text(hash)) if head != 0 => Ok(Some(hash.clone())),
        Some(SqlValue::Null) if head == 0 => Ok(None),
        _ => Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        )),
    }
}

/// Rows per statement of a range read (Workflow #411 A4).
#[cfg(not(test))]
const RANGE_CHUNK_ROWS: usize = 256;
/// Tests read their ranges in small chunks, so that a small root spans several.
#[cfg(test)]
const RANGE_CHUNK_ROWS: usize = 4;

/// Stored event rows read in one read transaction, each authenticated on its own (Workflow #375
/// R375-3; Workflow #411 A4 reads its range with it).
struct RowReader<'a> {
    database: &'a RuntimeDatabase,
    connection: &'a Connection,
    budget: ReadBudget,
    bytes: u64,
    ids: BTreeSet<EventId>,
    /// The sequence and authenticated record hash of the previous row read.
    last: Option<(u64, String)>,
    /// Workflow #285 R2: what tells a reclaimed record from a lost one.
    reclaimed: Reclaimed<'a>,
    /// Workflow #285 R4: whether what it reads is something a Runtime needs, which the log of the
    /// rows read counts; the background check's readers read every row there is and say no.
    noted: bool,
}

impl<'a> RowReader<'a> {
    fn new(database: &'a RuntimeDatabase, connection: &'a Connection, budget: ReadBudget) -> Self {
        Self {
            database,
            connection,
            budget,
            bytes: 0,
            ids: BTreeSet::new(),
            last: None,
            reclaimed: Reclaimed::of(database, connection),
            noted: true,
        }
    }

    /// One stored event row, decoded and authenticated on its own: its record decodes under the
    /// global schema and validates, its stored sequence is its record's, its event id is unique
    /// among the rows read, and the row equals its projection over the stored bytes chained from
    /// its predecessor's stored hash (the previous row read when that is the predecessor). Returns
    /// its metadata and the link and artifact rows it requires. `count` is the budget's event
    /// count with this row. Workflow #285 R2: a predecessor that was reclaimed leaves the hash the
    /// row was chained with in the row itself (`predecessor_hash`).
    fn authenticate(
        &mut self,
        row: impl AsRef<[SqlValue]>,
        count: usize,
    ) -> GlobalLedgerResult<(LedgerEventMetadata, SqlRow, Vec<SqlRow>)> {
        let row = row.as_ref();
        check_read_budget(self.budget, self.bytes, count)?;
        let Some(SqlValue::Blob(record)) = row.get(10) else {
            return Err(failure(
                LedgerCode::CorruptLedgerRecord.code(),
                LedgerLocation::ReadCanonicalRecord.location(),
            ));
        };
        let value = serde_json::from_slice::<UniqueJsonValue>(record)
            .map_err(|error| {
                GlobalLedgerError::json(
                    LedgerCode::CorruptLedgerRecord.code(),
                    LedgerLocation::ParseSqliteRecord.location(),
                    &error,
                )
            })?
            .0;
        if value.get("schema_version").and_then(Value::as_str) != Some(GLOBAL_EVENT_SCHEMA_VERSION)
        {
            return Err(failure(
                LedgerCode::UnsupportedEventSchema.code(),
                LedgerLocation::RecoverEventSchema.location(),
            ));
        }
        let stored: StoredEventRecord = serde_json::from_value(value).map_err(|error| {
            GlobalLedgerError::json(
                LedgerCode::CorruptLedgerRecord.code(),
                LedgerLocation::DecodeSqliteRecord.location(),
                &error,
            )
        })?;
        let event = stored.clone().into_metadata().map_err(|error| {
            failure(
                error.code(),
                LedgerLocation::ValidatePersistedEvent.location(),
            )
        })?;
        let Some(SqlValue::Integer(stored_sequence)) = row.first() else {
            return Err(failure(
                LedgerCode::InvalidEventInteger.code(),
                LedgerLocation::RecoverSqliteSequence.location(),
            ));
        };
        let sequence = event.sequence();
        if decode(*stored_sequence) != sequence {
            return Err(failure(
                LedgerCode::LedgerRecordMismatch.code(),
                LedgerLocation::RecoverSqliteSequence.location(),
            ));
        }
        if !self.ids.insert(*event.event_id()) {
            return Err(failure(
                LedgerCode::DuplicateEventId.code(),
                LedgerLocation::RecoverEventIds.location(),
            ));
        }
        // The predecessor's stored hash, as `verify_transaction_row` reads it; the previous
        // row read, when it is the predecessor, was authenticated with that same hash.
        let previous = match sequence.checked_sub(1) {
            Some(0) => None,
            Some(predecessor) => match self.last.take() {
                Some((read, hash)) if read == predecessor => Some(hash),
                _ => Some(self.predecessor_hash(row, predecessor)?),
            },
            None => {
                return Err(failure(
                    LedgerCode::SequenceDiscontinuity.code(),
                    LedgerLocation::RecoverSequence.location(),
                ));
            }
        };
        let projected =
            project_stored_bytes(self.database, &stored, record.clone(), previous.as_deref())?;
        if row != projected.event.as_slice() {
            return Err(failure(
                LedgerCode::LedgerRecordMismatch.code(),
                LedgerLocation::VerifySqliteRecord.location(),
            ));
        }
        check_read_budget(self.budget, self.bytes, count)?;
        if self.noted {
            self.database.note_read_row(sequence);
        }
        self.last = Some((sequence, projected.hash));
        Ok((event, projected.links, projected.artifacts))
    }

    /// The record hash `row` is chained with: its predecessor's stored one, or, when the record at
    /// `predecessor` was reclaimed (Workflow #285 R2), the one `row` holds itself, which its tag
    /// covers. A predecessor that is missing otherwise is `sequence_discontinuity`.
    fn predecessor_hash(
        &mut self,
        row: &[SqlValue],
        predecessor: u64,
    ) -> GlobalLedgerResult<String> {
        if let Some(hash) =
            find_record_hash(self.connection, predecessor, self.budget, &mut self.bytes)?
        {
            return Ok(hash);
        }
        self.reclaimed
            .require((predecessor, predecessor), sequence_discontinuity)?;
        chained_with(row)
    }

    /// Workflow #411 A4: the rows `after < sequence <= through` (only those whose type is one of
    /// `types` when it is not empty), read in chunks of `RANGE_CHUNK_ROWS` rows. Each row is
    /// authenticated on its own and each chunk's link and artifact rows must be the ones its rows
    /// require; then every row of the chunk is passed to `visit` in ledger order. No further chunk
    /// is read after a chunk in which `visit` returned false. A `contiguous` read requires each of
    /// the sequences `after + 1, after + 2, …` up to `through`: its row, or (Workflow #285 R2) its
    /// record as reclaimed, never both. Returns the sequence it saw everything through, which is no
    /// row's where the range ends with reclaimed records; `after` when it read nothing.
    fn read_chunks(
        &mut self,
        types: &[SqlValue],
        after: u64,
        through: u64,
        contiguous: bool,
        visit: &mut dyn FnMut(LedgerEventMetadata) -> GlobalLedgerResult<bool>,
    ) -> GlobalLedgerResult<u64> {
        let filter = if types.is_empty() {
            String::new()
        } else {
            format!("event_type IN ({}) AND ", vec!["?"; types.len()].join(","))
        };
        let events_sql = format!(
            "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE {filter}sequence>? AND sequence<=? ORDER BY sequence LIMIT {RANGE_CHUNK_ROWS}"
        );
        let selected =
            format!("SELECT sequence FROM ledger_events WHERE {filter}sequence>? AND sequence<=?");
        let links_sql = format!(
            "SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence IN ({selected}) ORDER BY sequence"
        );
        let artifacts_sql = format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence IN ({selected}) ORDER BY sequence,ordinal"
        );
        let bounded = |from: u64, to: u64| {
            let mut values = types.to_vec();
            values.push(SqlValue::Integer(encode(from)));
            values.push(SqlValue::Integer(encode(to)));
            values
        };
        let mut cursor = after;
        let mut more = true;
        while more && cursor < through {
            let rows = read_rows_bound(
                self.connection,
                &events_sql,
                &bounded(cursor, through),
                self.budget,
                &mut self.bytes,
                true,
            )?;
            if rows.is_empty() {
                if contiguous {
                    self.reclaimed
                        .require((cursor + 1, through), sequence_discontinuity)?;
                    cursor = through;
                }
                break;
            }
            let mut chunk = Vec::with_capacity(rows.len());
            let mut expected_links = Vec::with_capacity(rows.len());
            let mut expected_artifacts = Vec::new();
            let mut expected = cursor;
            for row in rows {
                let (event, links, artifacts) = self.authenticate(row, chunk.len() + 1)?;
                expected += 1;
                if contiguous {
                    // The rows ascend from the cursor, so a row that is not the expected one comes
                    // after it.
                    self.reclaimed
                        .require((expected, event.sequence() - 1), sequence_discontinuity)?;
                    self.reclaimed.refuse(event.sequence())?;
                    expected = event.sequence();
                }
                expected_links.push(links);
                expected_artifacts.extend(artifacts);
                chunk.push(event);
            }
            let chunk_last = chunk.last().map_or(cursor, |event| event.sequence());
            let stored_links = read_rows_bound(
                self.connection,
                &links_sql,
                &bounded(cursor, chunk_last),
                self.budget,
                &mut self.bytes,
                false,
            )?;
            let stored_artifacts = read_rows_bound(
                self.connection,
                &artifacts_sql,
                &bounded(cursor, chunk_last),
                self.budget,
                &mut self.bytes,
                false,
            )?;
            if stored_links != expected_links || stored_artifacts != expected_artifacts {
                return Err(failure(
                    LedgerCode::LedgerIndexMismatch.code(),
                    LedgerLocation::VerifySqliteRelations.location(),
                ));
            }
            for event in chunk {
                let wants_more = visit(event)?;
                more = more && wants_more;
            }
            cursor = chunk_last;
        }
        Ok(cursor)
    }
}

/// What one `read_range` read (Workflow #411 A4).
pub(super) struct RangeRead {
    /// The matching events in ledger order, with the eviction proofs of their artifacts when
    /// they were asked for.
    pub(super) events: Vec<PersistedEvent>,
    /// The authenticated head of the keyed meta row.
    pub(super) head_sequence: u64,
}

/// Workflow #411 A4: in one read transaction, the keyed meta row, the contiguity of the stored
/// sequences (`1..=head`) and the head row, then the rows `after < sequence <= bound` in chunks
/// until `request.matches` of them match `request.query` or `bound` is reached. `bound` is
/// `request.through_sequence`, else the head of this transaction, and never beyond that head.
/// With `request.eviction_proofs`, the eviction intent and outcome rows after the last row read
/// are read too (selected by their type) and give the matching events their eviction proofs, each
/// carrying this head. Every row is read and authenticated once, on its own, as `read_selected`
/// reads its rows. Other rows are never read, so this read does not establish their integrity;
/// there is no retention replay and no migrated-prefix digest.
pub(super) fn read_range(
    database: &RuntimeDatabase,
    request: &super::GlobalLedgerRangeRequest,
) -> GlobalLedgerResult<RangeRead> {
    let mut connection = database.connection(LedgerLocation::ReadSqliteSnapshot.location())?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let read = read_range_rows(database, &transaction, request)?;
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(read)
}

fn read_range_rows(
    database: &RuntimeDatabase,
    connection: &Connection,
    request: &super::GlobalLedgerRangeRequest,
) -> GlobalLedgerResult<RangeRead> {
    refuse_unsupported_format(connection)?;
    // A different view schema refuses; absent views leave the eviction rows to a table scan.
    views::installed(connection)?;
    let (head, head_hash) = authenticated_head(database, connection)?;
    let mut reader = RowReader::new(database, connection, None);
    verify_sequence_extent(
        &mut reader.reclaimed,
        connection,
        head,
        None,
        &mut reader.bytes,
    )?;
    // Workflow #411 A4: a test may let a writer append here; this read stays at `head`.
    #[cfg(test)]
    crate::read_count::range_head_read();
    let bound = request
        .through_sequence
        .map_or(head, |through| through.min(head));
    let mut proofs = super::retention::RangeProofs::new(head);
    let mut matched: Vec<LedgerEventMetadata> = Vec::new();
    let seen = reader.read_chunks(
        &[],
        request.after_sequence,
        bound,
        true,
        &mut |event: LedgerEventMetadata| -> GlobalLedgerResult<bool> {
            let matching = matched.len() < request.matches
                && super::projection::query_matches_fields(&request.query, &event);
            if request.eviction_proofs {
                if matching {
                    proofs.want(&event)?;
                }
                proofs.apply(&event)?;
            }
            if matching {
                matched.push(event);
            }
            Ok(matched.len() < request.matches)
        },
    )?;
    // The head's row, unless the range read it: a range that starts at the head saw everything
    // through it and read no row.
    let head_read = reader.last.as_ref().is_some_and(|(last, _)| *last == head);
    if head != 0 && !head_read {
        if request.eviction_proofs && proofs.wants_any() {
            // The eviction rows after what the range saw and before the head; the head follows.
            let types = [
                SqlValue::Text(views::key(EventType::ArtifactEvictionIntent)?),
                SqlValue::Text(views::key(EventType::ArtifactEvictionOutcome)?),
            ];
            reader.read_chunks(
                &types,
                seen,
                head - 1,
                false,
                &mut |event: LedgerEventMetadata| -> GlobalLedgerResult<bool> {
                    proofs.apply(&event)?;
                    Ok(true)
                },
            )?;
        }
        let head_value = [SqlValue::Integer(encode(head))];
        let head_rows = read_rows_bound(
            connection,
            &format!("SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence=?"),
            &head_value,
            None,
            &mut reader.bytes,
            true,
        )?;
        let [head_row] = <[SqlRow; 1]>::try_from(head_rows).map_err(|_| {
            failure(
                LedgerCode::SequenceDiscontinuity.code(),
                LedgerLocation::RecoverSequence.location(),
            )
        })?;
        let (event, links, artifacts) = reader.authenticate(head_row, 1)?;
        let stored_links = read_rows_bound(
            connection,
            &format!("SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence=?"),
            &head_value,
            None,
            &mut reader.bytes,
            false,
        )?;
        let stored_artifacts = read_rows_bound(
            connection,
            &format!(
                "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence=? ORDER BY ordinal"
            ),
            &head_value,
            None,
            &mut reader.bytes,
            false,
        )?;
        if stored_links != [links] || stored_artifacts != artifacts {
            return Err(failure(
                LedgerCode::LedgerIndexMismatch.code(),
                LedgerLocation::VerifySqliteRelations.location(),
            ));
        }
        if request.eviction_proofs && proofs.wants_any() {
            proofs.apply(&event)?;
        }
    }
    // The last row read is the head: its authenticated hash is the meta row's head hash.
    if reader.last.take().map(|(_, hash)| hash) != head_hash {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    let mut events = Vec::with_capacity(matched.len());
    for event in matched {
        let evictions = proofs.event_proofs(&event);
        let mut event = event
            .into_event_with_artifact_availability(&mut |reference| proofs.availability(reference))
            .map_err(|error| {
                failure(
                    error.code(),
                    LedgerLocation::ValidatePersistedEvent.location(),
                )
            })?;
        event.apply_artifact_evictions(evictions);
        events.push(event);
    }
    Ok(RangeRead {
        events,
        head_sequence: head,
    })
}

/// LN-5 (#422, LEAN-L §3.3): the index the history reads of artifact identities require
/// (`ledger_artifacts` by artifact id); a database without it gets it once, at the first writer
/// open of a build that requires it.
const HISTORY_INDEX: &str = "CREATE INDEX IF NOT EXISTS ledger_artifacts_artifact ON ledger_artifacts(artifact_id, sequence)";

/// #422 LN-7c F6 (final-query §1.1): capture frames by ingestion time, for the frame cleaner's
/// queries; nothing reads it yet. A plain partial index, never a `ledger_view_*` object, so an
/// older build opens, writes and scrubs a database that has it. A database without it gets it
/// once, at the first writer open of a build that has it; the text after its name is
/// `schema.sql`'s, so both keep the same definition.
const FRAME_TIME_INDEX: &str = "CREATE INDEX IF NOT EXISTS ledger_artifacts_created ON ledger_artifacts(created_at_unix_ms, sequence) WHERE kind = 'capture.frame'";

fn ensure_history_index(database: &RuntimeDatabase) -> GlobalLedgerResult<()> {
    let connection = database.connection(LedgerLocation::UpgradeLedgerViews.location())?;
    for index in [HISTORY_INDEX, FRAME_TIME_INDEX] {
        connection
            .execute_batch(index)
            .map_err(|error| sql_error(error, LedgerLocation::CreateLedgerViews.location()))?;
    }
    Ok(())
}

/// The JSON path of a policy dispatch or execution record's decision in its stored record.
const DECISION_PATH: &str = "$.payload.payload.data.decision_id";

/// LN-5 (#422, LEAN-L §3.3): one page of the committed rows `selection` selects with
/// `after < sequence <= through`, at most `rows`, in ledger order. The statement selects through
/// the indexes (the sequence key; the event type, origin, time and severity indexes; the link
/// indexes; a decision through the stored record); each row is then authenticated on its own
/// (`RowReader::authenticate`), and its link and artifact rows must be the ones it requires.
fn read_history_rows(
    database: &RuntimeDatabase,
    connection: &Connection,
    (selection, view): (&HistorySelection<'_>, Option<&ViewCondition>),
    range: (u64, u64),
    rows: usize,
) -> GlobalLedgerResult<Vec<LedgerEventMetadata>> {
    let (sql, values) = history_statement(selection, view, range, rows)?;
    read_statement_records(database, connection, &sql, &values)
}

/// The records a statement selects with `values`, in its order: it selects the event rows'
/// `EVENT_COLUMNS`, each written `e.<column>`. Each row is authenticated on its own
/// (`RowReader::authenticate`), and its link and artifact rows must be the ones it requires, as a
/// history page reads them (Workflow #468 S4a fix round 2: `QueryRuns` reads an instance's entry
/// facts so, by a statement of its own).
fn read_statement_records(
    database: &RuntimeDatabase,
    connection: &Connection,
    sql: &str,
    values: &[SqlValue],
) -> GlobalLedgerResult<Vec<LedgerEventMetadata>> {
    read_statement_records_within(database, connection, sql, values, None)
}

/// [`read_statement_records`] whose every row and column is checked against `budget` as it is
/// read. A statement that selects its rows newest first has its records in ledger order here: the
/// rows' links and artifacts are read in that order.
fn read_statement_records_within(
    database: &RuntimeDatabase,
    connection: &Connection,
    sql: &str,
    values: &[SqlValue],
    budget: ReadBudget,
) -> GlobalLedgerResult<Vec<LedgerEventMetadata>> {
    let mut reader = RowReader::new(database, connection, budget);
    let mut selected = read_rows_bound(connection, sql, values, budget, &mut reader.bytes, true)?;
    let newest_first = matches!(
        (
            selected.first().and_then(|row| row.first()),
            selected.last().and_then(|row| row.first()),
        ),
        (Some(SqlValue::Integer(first)), Some(SqlValue::Integer(last))) if first > last
    );
    if newest_first {
        selected.reverse();
    }
    let mut sequences = Vec::with_capacity(selected.len());
    let mut events = Vec::with_capacity(selected.len());
    let mut expected_links = Vec::with_capacity(selected.len());
    let mut expected_artifacts = Vec::new();
    for row in selected {
        let Some(sequence) = row.first().cloned() else {
            return Err(failure(
                LedgerCode::InvalidEventInteger.code(),
                LedgerLocation::RecoverSqliteSequence.location(),
            ));
        };
        let (event, links, artifacts) = reader.authenticate(row, events.len() + 1)?;
        sequences.push(sequence);
        expected_links.push(links);
        expected_artifacts.extend(artifacts);
        events.push(event);
    }
    if sequences.is_empty() {
        return Ok(events);
    }
    let placeholders = vec!["?"; sequences.len()].join(",");
    let stored_links = read_rows_bound(
        connection,
        &format!(
            "SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence IN ({placeholders}) ORDER BY sequence"
        ),
        &sequences,
        budget,
        &mut reader.bytes,
        false,
    )?;
    let stored_artifacts = read_rows_bound(
        connection,
        &format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence IN ({placeholders}) ORDER BY sequence,ordinal"
        ),
        &sequences,
        budget,
        &mut reader.bytes,
        false,
    )?;
    if stored_links != expected_links || stored_artifacts != expected_artifacts {
        return Err(failure(
            LedgerCode::LedgerIndexMismatch.code(),
            LedgerLocation::VerifySqliteRelations.location(),
        ));
    }
    Ok(events)
}

/// LN-6 (#422, LEAN-L §3.3): a view's condition on a history page: its SQL over the event row
/// `e` (and its link row `l` when `links`), with its bound values in placeholder order.
struct ViewCondition {
    clause: String,
    values: Vec<SqlValue>,
    links: bool,
}

impl ViewCondition {
    /// The condition of `view`: its stored view's predicate (`views::predicate`); for the Lab
    /// view, a Lab anchor or a record whose request, correlation or run is among `lab`'s.
    fn of(view: LedgerView, lab: &LabRelations) -> GlobalLedgerResult<Self> {
        if let Some(predicate) = views::predicate(view)? {
            return Ok(Self {
                clause: format!("({predicate})"),
                values: Vec::new(),
                links: false,
            });
        }
        let keys = |values: Vec<String>| {
            serde_json::to_string(&values)
                .map(SqlValue::Text)
                .map_err(|error| {
                    GlobalLedgerError::json(
                        LedgerCode::EventSerializationFailed.code(),
                        LedgerLocation::EncodeLedgerQuery.location(),
                        &error,
                    )
                })
        };
        Ok(Self {
            clause: "(e.origin_source=? OR e.event_type=? OR l.request_id IN (SELECT value FROM json_each(?)) OR l.correlation_id IN (SELECT value FROM json_each(?)) OR l.run_id IN (SELECT value FROM json_each(?)))".to_owned(),
            values: vec![
                SqlValue::Text(views::key(LAB_ANCHOR_SOURCE)?),
                SqlValue::Text(views::key(LAB_ANCHOR_TYPE)?),
                keys(lab.requests.iter().map(views::key).collect::<GlobalLedgerResult<_>>()?)?,
                keys(
                    lab.correlations
                        .iter()
                        .map(views::key)
                        .collect::<GlobalLedgerResult<_>>()?,
                )?,
                keys(lab.runs.iter().map(views::key).collect::<GlobalLedgerResult<_>>()?)?,
            ],
            links: true,
        })
    }
}

/// LN-7 (#422): the stored keys of `ids` as one JSON array for `json_each`; `None` when it has
/// none.
fn key_list<T: serde::Serialize>(ids: &BTreeSet<T>) -> GlobalLedgerResult<Option<SqlValue>> {
    if ids.is_empty() {
        return Ok(None);
    }
    let keys = ids
        .iter()
        .map(views::key)
        .collect::<GlobalLedgerResult<Vec<_>>>()?;
    serde_json::to_string(&keys)
        .map(|text| Some(SqlValue::Text(text)))
        .map_err(|error| {
            GlobalLedgerError::json(
                LedgerCode::EventSerializationFailed.code(),
                LedgerLocation::EncodeLedgerQuery.location(),
                &error,
            )
        })
}

/// LN-8d (#422): the condition of one history page of a link set that is the selection's only row
/// condition, with its bound values in placeholder order: the row is among the first `rows`
/// sequences after `after` through `through` of one of the set's dimensions, each dimension's
/// sequences picked in its own index (`ledger_links_<dimension>`, `ledger_artifacts_artifact`)
/// by a statement on that table alone, ordered by the index's sequence column and limited there.
/// SQLite stops each such statement after `rows` sequences; the earlier form (one join ordered
/// by the event row, as with every other condition) sorted every linked row after `after` in a
/// temporary B-tree on each page, so a read of `n` linked rows in pages of `rows` read about
/// `n² / (2·rows)` rows (the v0.12.14 start on the production ledger). The page's rows are the
/// same: the first `rows` of a union are among the first `rows` of each of its parts. An empty
/// set selects no row.
fn linked_page_sequences(
    set: &LinkSet,
    (after, through): (u64, u64),
    rows: usize,
) -> GlobalLedgerResult<(String, Vec<SqlValue>)> {
    let limit = SqlValue::Integer(i64::try_from(rows).map_err(|_| {
        failure(
            LedgerCode::InvalidPageLimit.code(),
            LedgerLocation::EncodeLedgerQuery.location(),
        )
    })?);
    let mut arms = Vec::new();
    let mut values = Vec::new();
    for (column, keys) in [
        ("run_id", key_list(&set.runs)?),
        ("lease_id", key_list(&set.leases)?),
        ("frame_id", key_list(&set.frames)?),
        ("request_id", key_list(&set.requests)?),
        ("correlation_id", key_list(&set.correlations)?),
    ] {
        if let Some(keys) = keys {
            arms.push(format!(
                "SELECT sequence FROM (SELECT l.sequence FROM ledger_links l WHERE l.sequence>? AND l.sequence<=? AND l.{column} IN (SELECT value FROM json_each(?)) ORDER BY l.sequence LIMIT ?)"
            ));
            values.extend([
                SqlValue::Integer(encode(after)),
                SqlValue::Integer(encode(through)),
                keys,
                limit.clone(),
            ]);
        }
    }
    // A record may carry several of the set's artifacts: its sequence counts once.
    if let Some(keys) = key_list(&set.artifacts)? {
        arms.push(
            "SELECT sequence FROM (SELECT DISTINCT a.sequence FROM ledger_artifacts a WHERE a.sequence>? AND a.sequence<=? AND a.artifact_id IN (SELECT value FROM json_each(?)) ORDER BY a.sequence LIMIT ?)"
                .to_owned(),
        );
        values.extend([
            SqlValue::Integer(encode(after)),
            SqlValue::Integer(encode(through)),
            keys,
            limit,
        ]);
    }
    if arms.is_empty() {
        return Ok(("0".to_owned(), values));
    }
    Ok((
        format!("e.sequence IN ({})", arms.join(" UNION ALL ")),
        values,
    ))
}

/// The statement of one history page and its bound values: the query's conditions that have a
/// column or an index, and `view`'s, every value bound, in placeholder order.
fn history_statement(
    selection: &HistorySelection<'_>,
    view: Option<&ViewCondition>,
    (after, through): (u64, u64),
    rows: usize,
) -> GlobalLedgerResult<(String, Vec<SqlValue>)> {
    let query = selection.query;
    let columns = EVENT_COLUMNS
        .split(',')
        .map(|column| format!("e.{column}"))
        .collect::<Vec<_>>()
        .join(",");
    let mut clauses = vec!["e.sequence>?".to_owned(), "e.sequence<=?".to_owned()];
    let mut values = vec![
        SqlValue::Integer(encode(after)),
        SqlValue::Integer(encode(through)),
    ];
    // #419 DIAG-RUN (rd-1026/stop2/root-cause.md §5 R1; the production stop of 2026-10-26
    // 23:23:04): a query with an equality on a per-run link (every link but the instance) selects
    // at most that run's records, and that link's index must drive its statement. Without
    // statistics SQLite rates an equality on the event type index as it rates one on a link
    // index, and takes the type index because it also gives the ledger order: a task diagnostic's
    // read of its run's `artifact.verified` records walked every such record of the history from
    // sequence 0, inside its first step. So every other indexable term (event type, origin, time,
    // severity, instance) is written with a unary `+`, which no index serves; the rows and their
    // order are the same.
    //
    // #422 QP-1 (rd-1110/ledger-window-plan-findings.md): a statement's span (`e.sequence>?`,
    // `e.sequence<=?`) bounds it only when the index that drives it takes those bounds. Each view
    // and link index is (column, sequence): an equality on its column lets the span enter as its
    // second term, but a range on its column does not, and the time bounds are such a range on
    // the time index: a statement driven by it reads every record of its time range, however far
    // before the span. So a time term is written with a unary `+` in every statement, with a
    // per-run link or without, and no time bound drives a statement (the window start's lookup,
    // `TIME_START`, is a statement of its own). A statement without a per-run link also writes its
    // window's sequence terms (`from_sequence`, `to_sequence`) with a `+`: every caller's span
    // lies inside the window (it starts after `from_sequence - 1` and ends at `to_sequence` at the
    // latest), so they select nothing more, and the span's pair is then the only sequence range
    // an index can take, whichever index drives (a link index takes it through
    // `l.sequence=e.sequence`). The rows and their order are the same.
    let per_run = [
        query.request_id.is_some(),
        query.correlation_id.is_some(),
        query.causation_id.is_some(),
        query.task_id.is_some(),
        query.run_id.is_some(),
        query.lease_id.is_some(),
        query.frame_id.is_some(),
        query.action_id.is_some(),
        query.recognition_id.is_some(),
    ]
    .contains(&true);
    let unindexed = if per_run { "+" } else { "" };
    let window = if per_run { "" } else { "+" };
    for (clause, value) in [
        (format!("{window}e.sequence>=?"), query.from_sequence),
        (format!("{window}e.sequence<=?"), query.to_sequence),
        (
            "+e.timestamp_unix_ms>=?".to_owned(),
            query.from_timestamp_unix_ms,
        ),
        (
            "+e.timestamp_unix_ms<?".to_owned(),
            query.to_timestamp_unix_ms,
        ),
    ] {
        if let Some(value) = value {
            clauses.push(clause);
            values.push(SqlValue::Integer(encode(value)));
        }
    }
    if let Some(event_type) = query.event_type {
        clauses.push(format!("{unindexed}e.event_type=?"));
        values.push(SqlValue::Text(views::key(event_type)?));
    }
    for (event_types, operator) in [
        (&query.event_types, "IN"),
        (&query.exclude_event_types, "NOT IN"),
    ] {
        if event_types.is_empty() {
            continue;
        }
        clauses.push(format!(
            "{unindexed}e.event_type {operator} ({})",
            vec!["?"; event_types.len()].join(",")
        ));
        for event_type in event_types {
            values.push(SqlValue::Text(views::key(event_type)?));
        }
    }
    if let Some(source) = query.source {
        clauses.push(format!("{unindexed}e.origin_source=?"));
        values.push(SqlValue::Text(views::key(source)?));
    }
    if let Some(module) = query.origin_module {
        clauses.push(format!("{unindexed}e.origin_module=?"));
        values.push(SqlValue::Text(views::key(module)?));
    }
    if query.minimum_severity.is_some() || query.maximum_severity.is_some() {
        let allowed = views::severities(query.minimum_severity, query.maximum_severity)?;
        clauses.push(format!(
            "{unindexed}e.severity IN ({})",
            vec!["?"; allowed.len()].join(",")
        ));
        values.extend(allowed);
    }
    let mut links = false;
    for (column, value) in [
        ("l.instance_id", query.instance_id.as_ref().map(views::key)),
        ("l.request_id", query.request_id.as_ref().map(views::key)),
        (
            "l.correlation_id",
            query.correlation_id.as_ref().map(views::key),
        ),
        (
            "l.causation_id",
            query.causation_id.as_ref().map(views::key),
        ),
        ("l.task_id", query.task_id.as_ref().map(views::key)),
        ("l.run_id", query.run_id.as_ref().map(views::key)),
        ("l.lease_id", query.lease_id.as_ref().map(views::key)),
        ("l.frame_id", query.frame_id.as_ref().map(views::key)),
        ("l.action_id", query.action_id.as_ref().map(views::key)),
        (
            "l.recognition_id",
            query.recognition_id.as_ref().map(views::key),
        ),
    ] {
        if let Some(value) = value.transpose()? {
            links = true;
            let unindexed = if column == "l.instance_id" {
                unindexed
            } else {
                ""
            };
            clauses.push(format!("{unindexed}{column}=?"));
            values.push(SqlValue::Text(value));
        }
    }
    if !query.instance_ids.is_empty() {
        links = true;
        clauses.push(format!(
            "{unindexed}l.instance_id IN ({})",
            vec!["?"; query.instance_ids.len()].join(",")
        ));
        for instance_id in &query.instance_ids {
            values.push(SqlValue::Text(views::key(instance_id)?));
        }
    }
    // Workflow #512: a policy task prefix keeps only records of a run (the run's dispatch intent
    // is judged after the statement, `PolicyTaskRuns`). The term is written with a `+`, so the
    // run's link index never drives the statement for it: the query's instance condition, which
    // the prefix requires, or another indexed condition does.
    if query.policy_task_prefix.is_some() {
        links = true;
        clauses.push("+l.run_id IS NOT NULL".to_owned());
    }
    if let Some(decision) = selection.decision_id {
        clauses.push(format!(
            "json_extract(CAST(e.canonical_record AS TEXT),'{DECISION_PATH}')=?"
        ));
        values.push(SqlValue::Text(decision.to_owned()));
    }
    // LN-7 (#422, LEAN-L §3.5): a link set selects the rows linked to one of its identifiers,
    // each dimension through its link index, and the rows carrying one of its artifacts through
    // the `artifact_id` index of `ledger_artifacts`. An empty set selects no row.
    // LN-8d (#422): a link set with no other row condition picks the page's sequences in each
    // dimension's own index, ordered and limited there (`linked_page_sequences`), so a page reads
    // at most `rows` rows of each dimension, whatever the set selects after it. (#422 QP-1: a
    // window's sequence term written with a `+` is still a sequence condition.)
    if let Some(set) = selection.links
        && view.is_none()
        && clauses
            .iter()
            .all(|clause| clause.trim_start_matches('+').starts_with("e.sequence"))
    {
        let lower = query
            .from_sequence
            .map_or(after, |from| after.max(from.saturating_sub(1)));
        let upper = query.to_sequence.map_or(through, |to| through.min(to));
        let (clause, arm_values) = linked_page_sequences(set, (lower, upper), rows)?;
        clauses.push(clause);
        values.extend(arm_values);
    } else if let Some(set) = selection.links {
        let mut alternatives = Vec::new();
        for (column, keys) in [
            ("l.run_id", key_list(&set.runs)?),
            ("l.lease_id", key_list(&set.leases)?),
            ("l.frame_id", key_list(&set.frames)?),
            ("l.request_id", key_list(&set.requests)?),
            ("l.correlation_id", key_list(&set.correlations)?),
        ] {
            if let Some(keys) = keys {
                links = true;
                alternatives.push(format!("{column} IN (SELECT value FROM json_each(?))"));
                values.push(keys);
            }
        }
        if let Some(keys) = key_list(&set.artifacts)? {
            alternatives.push(
                "e.sequence IN (SELECT a.sequence FROM ledger_artifacts a WHERE a.artifact_id IN (SELECT value FROM json_each(?)))"
                    .to_owned(),
            );
            values.push(keys);
        }
        clauses.push(if alternatives.is_empty() {
            "0".to_owned()
        } else {
            format!("({})", alternatives.join(" OR "))
        });
    }
    if let Some(view) = view {
        links |= view.links;
        clauses.push(view.clause.clone());
        values.extend(view.values.iter().cloned());
    }
    values.push(SqlValue::Integer(i64::try_from(rows).map_err(|_| {
        failure(
            LedgerCode::InvalidPageLimit.code(),
            LedgerLocation::EncodeLedgerQuery.location(),
        )
    })?));
    let join = if links {
        " JOIN ledger_links l ON l.sequence=e.sequence"
    } else {
        ""
    };
    // P32 A-1 (#422 6468995196; design rd-1028/design-p32.md §1.3): a per-run statement is
    // driven by its link's index (`ledger_links_<link>(<link>, sequence)`, its sequence bounds
    // carried there through the join), which gives its rows in ledger order. Ordered by the
    // event row instead, SQLite does not see that order: it put every row of the run within the
    // span into a temporary B-tree and sorted them before it returned the first `rows`, on every
    // page (`USE TEMP B-TREE FOR ORDER BY`). Ordered by the link row's sequence, which equals the
    // event row's, it stops at the page's limit; the rows and their order are the same. A
    // statement without a per-run link keeps its order by the event row.
    let order = if per_run && links {
        "l.sequence"
    } else {
        "e.sequence"
    };
    Ok((
        format!(
            "SELECT {columns} FROM ledger_events e{join} WHERE {} ORDER BY {order} LIMIT ?",
            clauses.join(" AND ")
        ),
        values,
    ))
}

/// LN-5 (#422, LEAN-L §3.3): the Lab relations of the committed rows through `through`
/// (`LAB_RELATIONS`), selected through the view and link indexes as the stored Lab view selects
/// them: the requests and correlations of the Lab anchors, with `seed`'s; then the runs of the
/// rows that name one of them, with `seed`'s.
fn read_lab_relations(
    connection: &Connection,
    through: u64,
    seed: &LabRelations,
) -> GlobalLedgerResult<LabRelations> {
    let mut relations = seed.clone();
    let anchors = [
        SqlValue::Text(views::key(LAB_ANCHOR_SOURCE)?),
        SqlValue::Text(views::key(LAB_ANCHOR_TYPE)?),
        SqlValue::Integer(encode(through)),
    ];
    let anchored = |column: &str| {
        format!(
            "SELECT al.{column} FROM ledger_events a JOIN ledger_links al ON al.sequence=a.sequence WHERE a.origin_source=?1 AND a.sequence<=?3 AND al.{column} IS NOT NULL UNION SELECT al.{column} FROM ledger_events a JOIN ledger_links al ON al.sequence=a.sequence WHERE a.event_type=?2 AND a.sequence<=?3 AND al.{column} IS NOT NULL"
        )
    };
    for text in link_texts(read_rows_bound(
        connection,
        &anchored("request_id"),
        &anchors,
        None,
        &mut 0,
        false,
    )?)? {
        relations.requests.insert(id_from_text(&text)?);
    }
    for text in link_texts(read_rows_bound(
        connection,
        &anchored("correlation_id"),
        &anchors,
        None,
        &mut 0,
        false,
    )?)? {
        relations.correlations.insert(id_from_text(&text)?);
    }
    let requests = relations
        .requests
        .iter()
        .map(views::key)
        .collect::<GlobalLedgerResult<Vec<_>>>()?;
    let correlations = relations
        .correlations
        .iter()
        .map(views::key)
        .collect::<GlobalLedgerResult<Vec<_>>>()?;
    let encoded = |values: &[String]| {
        serde_json::to_string(values).map_err(|error| {
            GlobalLedgerError::json(
                LedgerCode::EventSerializationFailed.code(),
                LedgerLocation::EncodeLedgerQuery.location(),
                &error,
            )
        })
    };
    let runs = read_rows_bound(
        connection,
        "SELECT r.run_id FROM ledger_links r WHERE r.request_id IN (SELECT value FROM json_each(?2)) AND r.run_id IS NOT NULL AND r.sequence<=?1 UNION SELECT r.run_id FROM ledger_links r WHERE r.correlation_id IN (SELECT value FROM json_each(?3)) AND r.run_id IS NOT NULL AND r.sequence<=?1",
        &[
            SqlValue::Integer(encode(through)),
            SqlValue::Text(encoded(requests.as_slice())?),
            SqlValue::Text(encoded(correlations.as_slice())?),
        ],
        None,
        &mut 0,
        false,
    )?;
    for text in link_texts(runs)? {
        relations.runs.insert(id_from_text(&text)?);
    }
    Ok(relations)
}

/// #463 S1-10: one row when a Lab anchor of `read_lab_relations` (by source `?4` or type `?5`)
/// at or before `?3` names the request `?1` or the correlation `?2`, none otherwise. Each half
/// is driven by its link index (`ledger_links_request`, `ledger_links_correlation`) and reads the
/// rows of that one id through `?3` with their records by sequence; the unary `+` keeps the
/// source and type indexes out, as the frame cleaner's Lab terms do.
const LAB_ANCHOR_NAMING: &str = "SELECT 1 FROM ledger_links nl INDEXED BY ledger_links_request CROSS JOIN ledger_events n ON n.sequence=nl.sequence WHERE nl.request_id=?1 AND nl.sequence<=?3 AND (+n.origin_source=?4 OR +n.event_type=?5) UNION ALL SELECT 1 FROM ledger_links nl INDEXED BY ledger_links_correlation CROSS JOIN ledger_events n ON n.sequence=nl.sequence WHERE nl.correlation_id=?2 AND nl.sequence<=?3 AND (+n.origin_source=?4 OR +n.event_type=?5) LIMIT 1";

/// #463 S1-10: whether a committed Lab anchor through `through` names the request or the
/// correlation of `keys` (`LAB_ANCHOR_NAMING`, the ids as the link rows store them; an id `keys`
/// lacks is bound NULL and names nothing). It answers `read_lab_relations`'s first two relations
/// for that one request and correlation, without its read of every anchor and run.
fn read_lab_anchor_names(
    connection: &Connection,
    keys: &LabKeys,
    through: u64,
) -> GlobalLedgerResult<bool> {
    if keys.request.is_none() && keys.correlation.is_none() {
        return Ok(false);
    }
    let stored = |id: Option<String>| id.map_or(SqlValue::Null, SqlValue::Text);
    let request = keys.request.as_ref().map(views::key).transpose()?;
    let correlation = keys.correlation.as_ref().map(views::key).transpose()?;
    let rows = read_rows_bound(
        connection,
        LAB_ANCHOR_NAMING,
        &[
            stored(request),
            stored(correlation),
            SqlValue::Integer(encode(through)),
            SqlValue::Text(views::key(LAB_ANCHOR_SOURCE)?),
            SqlValue::Text(views::key(LAB_ANCHOR_TYPE)?),
        ],
        None,
        &mut 0,
        false,
    )?;
    Ok(!rows.is_empty())
}

/// The text of each one-column row.
fn link_texts(rows: Vec<SqlRow>) -> GlobalLedgerResult<Vec<String>> {
    rows.into_iter()
        .map(|row| match <[SqlValue; 1]>::try_from(row) {
            Ok([SqlValue::Text(text)]) => Ok(text),
            _ => Err(failure(
                LedgerCode::InvalidEventLink.code(),
                LedgerLocation::ReadLedgerView.location(),
            )),
        })
        .collect()
}

/// LN-7 (#422, LEAN-L §3.5): the closure scopes of the rows with a sequence in `?1..=?2` that
/// are no retention fact (`?3` to `?6`), grouped by instance, run and lease link and, without a
/// run, request and correlation link, as a replay keys them; each with its first row's sequence
/// and event id and its last row's sequence, in the order of their first rows.
const SCOPE_EXTENTS: &str = "SELECT g.instance_id, g.run_id, g.lease_id, g.request_id, g.correlation_id, g.first_sequence, f.event_id, g.last_sequence FROM (SELECT l.instance_id AS instance_id, l.run_id AS run_id, l.lease_id AS lease_id, CASE WHEN l.run_id IS NULL THEN l.request_id END AS request_id, CASE WHEN l.run_id IS NULL THEN l.correlation_id END AS correlation_id, MIN(e.sequence) AS first_sequence, MAX(e.sequence) AS last_sequence FROM ledger_events e JOIN ledger_links l ON l.sequence=e.sequence WHERE e.sequence>=?1 AND e.sequence<=?2 AND l.instance_id IS NOT NULL AND (l.run_id IS NOT NULL OR (l.request_id IS NOT NULL AND l.correlation_id IS NOT NULL)) AND e.event_type NOT IN (?3,?4,?5,?6) GROUP BY l.instance_id, l.run_id, l.lease_id, CASE WHEN l.run_id IS NULL THEN l.request_id END, CASE WHEN l.run_id IS NULL THEN l.correlation_id END) g JOIN ledger_events f ON f.sequence=g.first_sequence ORDER BY g.first_sequence";

/// What `SCOPE_EXTENTS` is asked with for the records `from..=through`.
fn scope_extent_values((from, through): (u64, u64)) -> GlobalLedgerResult<Vec<SqlValue>> {
    let mut parameters = vec![
        SqlValue::Integer(encode(from)),
        SqlValue::Integer(encode(through)),
    ];
    for event_type in [
        EventType::ArtifactPinRecorded,
        EventType::ArtifactPinReleased,
        EventType::ArtifactEvictionIntent,
        EventType::ArtifactEvictionOutcome,
    ] {
        parameters.push(SqlValue::Text(views::key(event_type)?));
    }
    Ok(parameters)
}

/// LN-7: one row of `SCOPE_EXTENTS`.
fn scope_extent(row: SqlRow) -> GlobalLedgerResult<ScopeExtent> {
    let invalid = || {
        failure(
            LedgerCode::InvalidEventLink.code(),
            LedgerLocation::ReadLedgerView.location(),
        )
    };
    let Ok(
        [
            SqlValue::Text(instance),
            run,
            lease,
            request,
            correlation,
            SqlValue::Integer(first),
            SqlValue::Text(event_id),
            SqlValue::Integer(last),
        ],
    ) = <[SqlValue; 8]>::try_from(row)
    else {
        return Err(invalid());
    };
    let optional = |value: SqlValue| match value {
        SqlValue::Null => Ok(None),
        SqlValue::Text(text) => Ok(Some(text)),
        _ => Err(invalid()),
    };
    Ok(ScopeExtent {
        instance: id_from_text(&instance)?,
        run: optional(run)?.map(|text| id_from_text(&text)).transpose()?,
        lease: optional(lease)?
            .map(|text| id_from_text(&text))
            .transpose()?,
        request: optional(request)?
            .map(|text| id_from_text(&text))
            .transpose()?,
        correlation: optional(correlation)?
            .map(|text| id_from_text(&text))
            .transpose()?,
        first: actingcommand_contract::TerminalEvent {
            event_id: id_from_text(&event_id)?,
            sequence: decode(first),
        },
        last: decode(last),
    })
}

/// Workflow #485 START-1 (`contracts/ledger-store.md`, "The runs of a range"): the runs of the link
/// rows with a sequence in `?1 < sequence <= ?2`, each with its first sequence there, in the order
/// of those sequences. The link table is read through its integer primary key alone: `NOT INDEXED`
/// keeps every index from driving the statement (the run link's index would serve the grouping by
/// walking every row of the history), so the statement reads the range's link rows and nothing
/// else; no record row is read.
const RUN_STARTS: &str = "SELECT run_id, MIN(sequence) AS first_sequence FROM ledger_links NOT INDEXED WHERE sequence>?1 AND sequence<=?2 AND run_id IS NOT NULL GROUP BY run_id ORDER BY first_sequence";

/// Workflow #485 START-1: one row of `RUN_STARTS`.
fn run_start(row: SqlRow) -> GlobalLedgerResult<super::LedgerRunStart> {
    let Ok([SqlValue::Text(run), SqlValue::Integer(first)]) = <[SqlValue; 2]>::try_from(row) else {
        return Err(failure(
            LedgerCode::InvalidEventLink.code(),
            LedgerLocation::ReadLedgerView.location(),
        ));
    };
    Ok(super::LedgerRunStart {
        run_id: id_from_text(&run)?,
        first_sequence: decode(first),
    })
}

/// An identifier from its stored text (its serialization).
fn id_from_text<T: serde::de::DeserializeOwned>(text: &str) -> GlobalLedgerResult<T> {
    serde_json::from_value(Value::String(text.to_owned())).map_err(|_| {
        failure(
            LedgerCode::InvalidEventLink.code(),
            LedgerLocation::ReadLedgerView.location(),
        )
    })
}

/// Whether the stored rows end at `head` (none for a head of 0): `MAX(sequence)`, answered from
/// the primary key (LN-6, LN-8).
fn rows_end_at(connection: &Connection, head: u64, budget: ReadBudget) -> GlobalLedgerResult<bool> {
    let last = read_rows(
        connection,
        "SELECT MAX(sequence) FROM ledger_events",
        budget,
        &mut 0,
        false,
    )?;
    let expected = if head == 0 {
        SqlValue::Null
    } else {
        SqlValue::Integer(encode(head))
    };
    Ok(last == [vec![expected]])
}

/// `sequence_discontinuity`: a record that must be there is not.
fn sequence_discontinuity() -> GlobalLedgerError {
    failure(
        LedgerCode::SequenceDiscontinuity.code(),
        LedgerLocation::RecoverSequence.location(),
    )
}

/// The stored sequences are exactly `1..=head`: `sequence` is the integer primary key, so
/// its values are distinct, and the encoding preserves order. Answered from an index. Workflow
/// #285 R2: fewer are enough when the ledger records the others as reclaimed
/// (`Reclaimed::account` of the reader's own `reclaimed`); the head itself is always stored.
fn verify_sequence_extent(
    reclaimed: &mut Reclaimed<'_>,
    connection: &Connection,
    head: u64,
    budget: ReadBudget,
    bytes: &mut u64,
) -> GlobalLedgerResult<()> {
    let rows = read_rows(
        connection,
        "SELECT COUNT(*),MIN(sequence),MAX(sequence) FROM ledger_events",
        budget,
        bytes,
        false,
    )?;
    let (count, first, last) = match rows.as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Integer(count), SqlValue::Null, SqlValue::Null] => (*count, None, None),
            [
                SqlValue::Integer(count),
                SqlValue::Integer(first),
                SqlValue::Integer(last),
            ] => (*count, Some(decode(*first)), Some(decode(*last))),
            _ => return Err(sequence_discontinuity()),
        },
        _ => return Err(sequence_discontinuity()),
    };
    // Rows past the meta head, as the full read reports them.
    if last.is_some_and(|last| last > head) || (head == 0 && count != 0) {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    let stored = u64::try_from(count).map_err(|_| sequence_discontinuity())?;
    if head != 0 && (last != Some(head) || first == Some(0)) {
        return Err(sequence_discontinuity());
    }
    if stored == head {
        return Ok(());
    }
    reclaimed.account(head, stored, budget, bytes, sequence_discontinuity)
}

/// One stored record hash, read by its sequence.
fn stored_record_hash(
    connection: &Connection,
    sequence: u64,
    budget: ReadBudget,
    bytes: &mut u64,
) -> GlobalLedgerResult<String> {
    find_record_hash(connection, sequence, budget, bytes)?.ok_or_else(sequence_discontinuity)
}

/// The record hash the row of a record with a reclaimed predecessor was chained with (Workflow #285
/// R2): its own `previous_record_sha256`, which its tag covers.
fn chained_with(row: &[SqlValue]) -> GlobalLedgerResult<String> {
    match row.get(12) {
        Some(SqlValue::Text(hash)) => Ok(hash.clone()),
        _ => Err(failure(
            LedgerCode::LedgerRecordMismatch.code(),
            LedgerLocation::VerifySqliteRecord.location(),
        )),
    }
}

/// `stored_record_hash`, `None` for a record without a row.
fn find_record_hash(
    connection: &Connection,
    sequence: u64,
    budget: ReadBudget,
    bytes: &mut u64,
) -> GlobalLedgerResult<Option<String>> {
    let rows = read_rows_bound(
        connection,
        "SELECT record_sha256 FROM ledger_events WHERE sequence=?",
        &[SqlValue::Integer(encode(sequence))],
        budget,
        bytes,
        false,
    )?;
    match rows.as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Text(hash)] => Ok(Some(hash.clone())),
            _ => Err(failure(
                LedgerCode::LedgerRecordMismatch.code(),
                LedgerLocation::VerifySqliteRecord.location(),
            )),
        },
        _ => Ok(None),
    }
}

fn read_snapshot_connection(
    database: &RuntimeDatabase,
    connection: &Connection,
    budget: ReadBudget,
) -> GlobalLedgerResult<RawSnapshot> {
    refuse_unsupported_format(connection)?;
    views::installed(connection)?;
    let mut bytes = 0;
    let meta = read_meta_with_budget(connection, budget, &mut bytes)?;
    let events = read_rows(
        connection,
        &format!("SELECT {EVENT_COLUMNS} FROM ledger_events ORDER BY sequence"),
        budget,
        &mut bytes,
        true,
    )?;
    let links = read_rows(
        connection,
        &format!("SELECT {LINK_COLUMNS} FROM ledger_links ORDER BY sequence"),
        budget,
        &mut bytes,
        false,
    )?;
    let artifacts = read_rows(
        connection,
        &format!("SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts ORDER BY sequence,ordinal"),
        budget,
        &mut bytes,
        false,
    )?;
    let format_version = format_version(connection)?;
    let reclaimed = Reclaimed::snapshot(format_version, database, connection, budget, &mut bytes)?;
    Ok(RawSnapshot {
        format_version,
        events,
        links,
        artifacts,
        meta,
        budget,
        bytes,
        bound: None,
        reclaimed,
    })
}

fn read_rows(
    connection: &Connection,
    sql: &str,
    budget: ReadBudget,
    bytes: &mut u64,
    count_events: bool,
) -> GlobalLedgerResult<Vec<SqlRow>> {
    read_rows_bound(connection, sql, &[], budget, bytes, count_events)
}

/// `read_rows` with bound parameter values; values are never interpolated into the SQL.
fn read_rows_bound(
    connection: &Connection,
    sql: &str,
    parameters: &[SqlValue],
    budget: ReadBudget,
    bytes: &mut u64,
    count_events: bool,
) -> GlobalLedgerResult<Vec<SqlRow>> {
    let mut statement = connection
        .prepare(sql)
        .map_err(|error| sql_error(error, LedgerLocation::PrepareSqliteRead.location()))?;
    let columns = statement.column_count();
    let mut rows = statement
        .query(params_from_iter(parameters.iter()))
        .map_err(|error| sql_error(error, LedgerLocation::QuerySqliteRows.location()))?;
    let mut result = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|error| sql_error(error, LedgerLocation::ReadSqliteRow.location()))?
    {
        check_read_budget(
            budget,
            *bytes,
            if count_events { result.len() + 1 } else { 0 },
        )?;
        let mut values = Vec::with_capacity(columns);
        for index in 0..columns {
            let value = row
                .get_ref(index)
                .map_err(|error| sql_error(error, LedgerLocation::DecodeSqliteColumn.location()))?;
            let length = match value {
                ValueRef::Null => 0,
                ValueRef::Integer(_) | ValueRef::Real(_) => 8,
                ValueRef::Text(value) | ValueRef::Blob(value) => value.len() as u64,
            };
            *bytes = bytes.checked_add(length).ok_or_else(|| {
                failure(
                    LedgerCode::LedgerSnapshotOverflow.code(),
                    LedgerLocation::CountSqliteBytes.location(),
                )
            })?;
            check_read_budget(budget, *bytes, 0)?;
            values.push(SqlValue::try_from(value).map_err(|_| {
                failure(
                    LedgerCode::InvalidSqliteValue.code(),
                    LedgerLocation::DecodeSqliteColumn.location(),
                )
            })?);
        }
        // Workflow #382 L-3 (LED-I5): counts the row on this thread while a counter runs.
        #[cfg(test)]
        crate::read_count::row_read(sql, &values);
        result.push(values);
    }
    // #422 LN-8d: the statement's SQLite work, on this thread while a counter runs; #422 LN-WS:
    // and while a writer's statements are recorded.
    #[cfg(any(test, feature = "test-hooks"))]
    {
        drop(rows);
        let steps = statement.get_status(rusqlite::StatementStatus::VmStep);
        #[cfg(test)]
        crate::read_count::statement_steps(steps);
        crate::writer_statements::statement_done(sql, parameters, steps, result.len());
    }
    Ok(result)
}

fn read_meta(connection: &Connection) -> GlobalLedgerResult<SqlRow> {
    read_meta_with_budget(connection, None, &mut 0)
}

fn read_meta_with_budget(
    connection: &Connection,
    budget: ReadBudget,
    bytes: &mut u64,
) -> GlobalLedgerResult<SqlRow> {
    let has_marker = ledger_meta_has_marker(connection)?;
    read_meta_columns(connection, has_marker, budget, bytes)
}

/// Whether `ledger_meta` has the `migration_record` column.
fn ledger_meta_has_marker(connection: &Connection) -> GlobalLedgerResult<bool> {
    connection
        .prepare("PRAGMA table_info(ledger_meta)")
        .and_then(|mut statement| {
            let columns = statement
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(columns.iter().any(|column| column == "migration_record"))
        })
        .map_err(|error| sql_error(error, LedgerLocation::InspectLedgerMarkerSchema.location()))
}

/// Reads the single meta row with the given column set; a missing marker reads as Null.
fn read_meta_columns(
    connection: &Connection,
    has_marker: bool,
    budget: ReadBudget,
    bytes: &mut u64,
) -> GlobalLedgerResult<SqlRow> {
    let columns = if has_marker {
        META_COLUMNS
    } else {
        META_COLUMNS.trim_end_matches(",migration_record")
    };
    let mut rows = read_rows(
        connection,
        &format!("SELECT {columns} FROM ledger_meta ORDER BY singleton"),
        budget,
        bytes,
        false,
    )?;
    if rows.len() != 1 {
        return Err(failure(
            LedgerCode::LedgerMetaMissing.code(),
            LedgerLocation::ReadSqliteMeta.location(),
        ));
    }
    let mut row = rows.remove(0);
    if !has_marker {
        row.push(SqlValue::Null);
    }
    Ok(row)
}

fn verify_snapshot<F>(
    database: &RuntimeDatabase,
    raw: RawSnapshot,
    verifier: &mut Option<F>,
) -> GlobalLedgerResult<(Vec<PersistedEvent>, Option<String>)>
where
    F: FnMut(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>,
{
    let budget = raw.budget;
    let bytes = raw.bytes;
    // Workflow #382 L-3 (LED-I5): counts the material files the verifier is asked to open.
    #[cfg(test)]
    let verifier = &mut crate::read_count::counting_material(verifier);
    let VerifiedSnapshotRecords {
        records,
        head_hash: hash,
        ..
    } = verify_snapshot_records(database, raw)?;
    let events =
        super::retention::restore_records(records, ReplayedRecords::Stored, verifier, |count| {
            check_read_budget(budget, bytes, count)
        })?;
    Ok((events, hash))
}

/// Workflow #375 R5a: `verify_snapshot` for a formal opening, which reads no artifact
/// material: a reference without an eviction proof stays `Unrecorded`. The retention index
/// is derived from the metadata authenticated with the records. `timing` keeps the phases that
/// ran, also when an error is returned.
fn verify_snapshot_unread(
    database: &RuntimeDatabase,
    raw: RawSnapshot,
    timing: &mut LedgerOpenTiming,
) -> GlobalLedgerResult<(Vec<PersistedEvent>, Option<String>)> {
    let budget = raw.budget;
    let bytes = raw.bytes;
    let mut check = move |count: usize| check_read_budget(budget, bytes, count);
    let started = Instant::now();
    let verified = verify_snapshot_records(database, raw).and_then(|verified| {
        let retention = RetentionIndex::from_events_checked(
            &verified.metadata,
            ReplayedRecords::Stored,
            &mut check,
        )?;
        Ok((verified.records, verified.head_hash, retention))
    });
    timing.verify_ms = elapsed_ms(started);
    let (records, hash, retention) = verified?;
    let events = super::retention::restore_records_unread(&retention, records, check, timing)?;
    Ok((events, hash))
}

/// Returned only after complete row, relation, head and marker authentication.
/// A query still checks its requested prefix before consuming the retained metadata.
struct VerifiedSnapshotRecords {
    records: Vec<StoredEventRecord>,
    metadata: Vec<LedgerEventMetadata>,
    head_hash: Option<String>,
}

/// Authenticates the complete ledger snapshot without opening referenced material; for a
/// prefix read (Workflow #363), the complete prefix and the already authenticated head row.
fn verify_snapshot_records(
    database: &RuntimeDatabase,
    raw: RawSnapshot,
) -> GlobalLedgerResult<VerifiedSnapshotRecords> {
    let marker = SqliteMarker::parse(&raw.meta)?;
    if !marker.fits(raw.format_version) {
        return Err(failure(
            LedgerCode::LedgerFormatMarkerMismatch.code(),
            LedgerLocation::VerifyDatabaseFormat.location(),
        ));
    }
    // The migrated prefix identity over the stored bytes, before the rows are consumed. It
    // is compared only after every row, relation and the meta row are authenticated; a
    // non-Blob row stops the walk and is reported by the row checks below.
    let prefix = marker.migration.as_ref().map(|record| {
        let mut digest = super::migration::PrefixDigest::new();
        for row in &raw.events {
            if digest.count() == record.source_event_count {
                break;
            }
            let Some(SqlValue::Blob(bytes)) = row.get(10) else {
                break;
            };
            digest.push(bytes);
        }
        digest.finish()
    });
    let mut reclaimed = raw.reclaimed;
    let mut next = 1;
    let mut head_hash: Option<String> = None;
    let VerifiedRows {
        records: events,
        metadata,
        links: expected_links,
        artifacts: expected_artifacts,
    } = verify_event_rows(
        database,
        raw.events,
        raw.budget,
        raw.bytes,
        &mut next,
        &mut head_hash,
        &mut reclaimed,
    )?;
    if raw.links != expected_links || raw.artifacts != expected_artifacts {
        return Err(failure(
            LedgerCode::LedgerIndexMismatch.code(),
            LedgerLocation::VerifySqliteRelations.location(),
        ));
    }
    let last = events.last().map_or(0, StoredEventRecord::sequence);
    // Workflow #363: a prefix read authenticates every row through its bound. Workflow #285 R2: no
    // row was read after it, and the records between the last one and it may be reclaimed.
    if let Some(bound) = raw.bound {
        reclaimed.require((last.saturating_add(1), bound.through), || {
            failure(
                LedgerCode::LedgerPrefixIncomplete.code(),
                LedgerLocation::VerifySqlitePrefix.location(),
            )
        })?;
    }
    match raw.bound {
        // The keyed head row, authenticated in this read transaction before any history row,
        // records a head after the prefix; the later rows were not read.
        Some(bound) if bound.through < bound.head => {}
        // A full read, or a prefix at the head: the meta row must equal the head computed
        // from the rows.
        _ => {
            if raw.meta != meta_row_with_marker(database, next, last, head_hash.as_deref(), &marker)
            {
                return Err(failure(
                    LedgerCode::LedgerMetaMismatch.code(),
                    LedgerLocation::VerifySqliteHead.location(),
                ));
            }
        }
    }
    if marker.prefix_reclaimed(&events, StoredEventRecord::sequence) {
        marker.verify_completion(&events)?;
    } else {
        marker.verify_records(&events, prefix.as_ref())?;
    }
    Ok(VerifiedSnapshotRecords {
        records: events,
        metadata,
        head_hash,
    })
}

/// Rows authenticated as one continuation of a hash chain, with the link and artifact
/// rows their records project.
struct VerifiedRows {
    records: Vec<StoredEventRecord>,
    metadata: Vec<LedgerEventMetadata>,
    links: Vec<SqlRow>,
    artifacts: Vec<SqlRow>,
}

/// The per-row checks of full verification: record schema, sequence continuity from `next`, unique
/// event ids, and each row equal to its projection over the stored bytes chained from `head_hash`.
/// Budget event counts are those of `rows`. Workflow #285 R2: a sequence without its row must be one
/// of `reclaimed`, and the row after it goes on with the hash it was chained with.
fn verify_event_rows(
    database: &RuntimeDatabase,
    rows: Vec<SqlRow>,
    budget: ReadBudget,
    read_bytes: u64,
    next: &mut u64,
    head_hash: &mut Option<String>,
    reclaimed: &mut Reclaimed<'_>,
) -> GlobalLedgerResult<VerifiedRows> {
    let mut ids = BTreeSet::new();
    let mut events = Vec::with_capacity(rows.len());
    let mut metadata = Vec::with_capacity(rows.len());
    let mut expected_links = Vec::new();
    let mut expected_artifacts = Vec::new();
    for row in rows {
        check_read_budget(budget, read_bytes, events.len() + 1)?;
        let Some(SqlValue::Blob(bytes)) = row.get(10) else {
            return Err(failure(
                LedgerCode::CorruptLedgerRecord.code(),
                LedgerLocation::ReadCanonicalRecord.location(),
            ));
        };
        let value = serde_json::from_slice::<UniqueJsonValue>(bytes)
            .map_err(|error| {
                GlobalLedgerError::json(
                    LedgerCode::CorruptLedgerRecord.code(),
                    LedgerLocation::ParseSqliteRecord.location(),
                    &error,
                )
            })?
            .0;
        if value.get("schema_version").and_then(Value::as_str) != Some(GLOBAL_EVENT_SCHEMA_VERSION)
        {
            return Err(failure(
                LedgerCode::UnsupportedEventSchema.code(),
                LedgerLocation::RecoverEventSchema.location(),
            ));
        }
        let stored: StoredEventRecord = serde_json::from_value(value).map_err(|error| {
            GlobalLedgerError::json(
                LedgerCode::CorruptLedgerRecord.code(),
                LedgerLocation::DecodeSqliteRecord.location(),
                &error,
            )
        })?;
        let event = stored.clone().into_metadata().map_err(|error| {
            failure(
                error.code(),
                LedgerLocation::ValidatePersistedEvent.location(),
            )
        })?;
        let Some(SqlValue::Integer(stored_sequence)) = row.first() else {
            return Err(failure(
                LedgerCode::InvalidEventInteger.code(),
                LedgerLocation::RecoverSqliteSequence.location(),
            ));
        };
        if decode(*stored_sequence) != event.sequence() {
            return Err(failure(
                LedgerCode::LedgerRecordMismatch.code(),
                LedgerLocation::RecoverSqliteSequence.location(),
            ));
        }
        if event.sequence() < *next {
            return Err(sequence_discontinuity());
        }
        if event.sequence() != *next {
            reclaimed.require((*next, event.sequence() - 1), sequence_discontinuity)?;
            *head_hash = Some(chained_with(&row)?);
            *next = event.sequence();
        }
        reclaimed.refuse(event.sequence())?;
        if !ids.insert(*event.event_id()) {
            return Err(failure(
                LedgerCode::DuplicateEventId.code(),
                LedgerLocation::RecoverEventIds.location(),
            ));
        }
        let projected =
            project_stored_bytes(database, &stored, bytes.clone(), head_hash.as_deref())?;
        if row != projected.event {
            return Err(failure(
                LedgerCode::LedgerRecordMismatch.code(),
                LedgerLocation::VerifySqliteRecord.location(),
            ));
        }
        check_read_budget(budget, read_bytes, events.len() + 1)?;
        expected_links.push(projected.links);
        expected_artifacts.extend(projected.artifacts);
        *head_hash = Some(projected.hash);
        events.push(stored);
        metadata.push(event);
        *next = increment_sequence(*next)?;
    }
    Ok(VerifiedRows {
        records: events,
        metadata,
        links: expected_links,
        artifacts: expected_artifacts,
    })
}

struct ProjectedRecord {
    event: SqlRow,
    links: SqlRow,
    artifacts: Vec<SqlRow>,
    hash: String,
}

fn project_record(
    database: &RuntimeDatabase,
    event: &PersistedEvent,
    previous: Option<&str>,
) -> GlobalLedgerResult<ProjectedRecord> {
    project_stored_record(database, &StoredEventRecord::from_event(event), previous)
}

/// Write side: the canonical bytes are the complete stored record's serialization.
fn project_stored_record(
    database: &RuntimeDatabase,
    stored: &StoredEventRecord,
    previous: Option<&str>,
) -> GlobalLedgerResult<ProjectedRecord> {
    let bytes = serde_json::to_vec(stored).map_err(|error| {
        GlobalLedgerError::json(
            LedgerCode::EventSerializationFailed.code(),
            LedgerLocation::SerializeEvent.location(),
            &error,
        )
    })?;
    project_stored_bytes(database, stored, bytes, previous)
}

/// The keyed tag of a record's row: over its bytes, their hash and the hash of the record before it.
fn record_tag(
    database: &RuntimeDatabase,
    bytes: &[u8],
    hash: &str,
    previous: Option<&str>,
) -> String {
    database.integrity_tag(
        "ledger-event-v1",
        &[bytes, hash.as_bytes(), previous.unwrap_or("").as_bytes()],
    )
}

/// Verification side: hash and tag over the bytes as stored, index columns from the
/// decoded record. The record is not re-serialized, so an additive `serde(default)` field
/// leaves an existing row verifiable.
fn project_stored_bytes(
    database: &RuntimeDatabase,
    stored: &StoredEventRecord,
    bytes: Vec<u8>,
    previous: Option<&str>,
) -> GlobalLedgerResult<ProjectedRecord> {
    let value = serde_json::to_value(stored.index_fields()).map_err(|error| {
        GlobalLedgerError::json(
            LedgerCode::EventSerializationFailed.code(),
            LedgerLocation::ProjectSqliteRecord.location(),
            &error,
        )
    })?;
    let hash = format!("sha256:{:x}", Sha256::digest(&bytes));
    let tag = record_tag(database, &bytes, &hash, previous);
    let sequence = SqlValue::Integer(encode(stored.sequence()));
    let row = vec![
        sequence.clone(),
        text(&value, "event_id")?,
        SqlValue::Integer(encode(stored.timestamp_unix_ms())),
        text(&value, "event_type")?,
        text(&value, "severity")?,
        text(&value, "sensitivity")?,
        text(&value["origin"], "source")?,
        text(&value["origin"], "module")?,
        text(&value["origin"], "actor")?,
        text(&value, "payload_schema")?,
        SqlValue::Blob(bytes),
        SqlValue::Text(hash.clone()),
        optional_text(previous),
        SqlValue::Text(tag),
    ];
    let mut links = vec![sequence.clone()];
    for name in [
        "instance_id",
        "request_id",
        "correlation_id",
        "causation_id",
        "task_id",
        "run_id",
        "lease_id",
        "frame_id",
        "action_id",
        "recognition_id",
    ] {
        links.push(nullable_text(&value["links"], name)?);
    }
    let mut artifacts = Vec::new();
    let Some(references) = value["artifacts"].as_array() else {
        return Err(failure(
            LedgerCode::InvalidArtifactRecord.code(),
            LedgerLocation::ProjectSqliteRecord.location(),
        ));
    };
    for (ordinal, artifact) in references.iter().enumerate() {
        artifacts.push(vec![
            sequence.clone(),
            SqlValue::Integer(encode(ordinal as u64)),
            text(artifact, "artifact_id")?,
            text(artifact, "kind")?,
            nullable_text(artifact, "run_id")?,
            nullable_text(artifact, "frame_id")?,
            nullable_text(artifact, "correlation_id")?,
            text(artifact, "object_key")?,
            text(artifact, "media_type")?,
            integer(artifact, "byte_count")?,
            text(artifact, "sha256")?,
            integer(artifact, "created_at_unix_ms")?,
            text(artifact, "producer")?,
            text(artifact, "retention_class")?,
            text(artifact, "redaction_state")?,
        ]);
    }
    Ok(ProjectedRecord {
        event: row,
        links,
        artifacts,
        hash,
    })
}

fn meta_row(database: &RuntimeDatabase, next: u64, head: u64, hash: Option<&str>) -> SqlRow {
    meta_row_with_marker(database, next, head, hash, &SqliteMarker::candidate())
}
fn meta_row_with_marker(
    database: &RuntimeDatabase,
    next: u64,
    head: u64,
    hash: Option<&str>,
    marker: &SqliteMarker,
) -> SqlRow {
    let next_bytes = next.to_be_bytes();
    let head_bytes = head.to_be_bytes();
    let mut fields: Vec<&[u8]> = vec![
        SCHEMA.as_bytes(),
        &next_bytes,
        &head_bytes,
        hash.unwrap_or("").as_bytes(),
        b"sqlite",
        marker.state.as_bytes(),
        INTEGER_ENCODING.as_bytes(),
    ];
    if marker.state != "candidate" {
        fields.push(
            marker
                .migration
                .as_ref()
                .map_or("", |record| record.migration_id.as_str())
                .as_bytes(),
        );
        fields.push(marker.material.as_deref().unwrap_or("").as_bytes());
    }
    let tag = database.integrity_tag("ledger-meta-v1", &fields);
    vec![
        SqlValue::Integer(1),
        SqlValue::Text(SCHEMA.into()),
        SqlValue::Integer(encode(next)),
        SqlValue::Integer(encode(head)),
        optional_text(hash),
        SqlValue::Text("sqlite".into()),
        optional_text(
            marker
                .migration
                .as_ref()
                .map(|record| record.migration_id.as_str()),
        ),
        SqlValue::Text(marker.state.into()),
        SqlValue::Text(INTEGER_ENCODING.into()),
        SqlValue::Text(tag),
        optional_text(marker.material.as_deref()),
    ]
}

fn insert_row(
    connection: &Connection,
    table: &'static str,
    columns: &'static str,
    row: &[SqlValue],
) -> GlobalLedgerResult<()> {
    let placeholders = (1..=row.len())
        .map(|index| format!("?{index}"))
        .collect::<Vec<_>>()
        .join(",");
    let changed = connection
        .execute(
            &format!("INSERT INTO {table} ({columns}) VALUES ({placeholders})"),
            params_from_iter(row.iter()),
        )
        .map_err(|error| sql_error(error, LedgerLocation::InsertSqliteRecord.location()))?;
    if changed != 1 {
        return Err(failure(
            LedgerCode::LedgerInsertIncomplete.code(),
            LedgerLocation::InsertSqliteRecord.location(),
        ));
    }
    Ok(())
}

// Full-domain order-preserving bijection; canonical and public values remain u64.
fn encode(value: u64) -> i64 {
    (value ^ (1_u64 << 63)) as i64
}
fn decode(value: i64) -> u64 {
    (value as u64) ^ (1_u64 << 63)
}
fn optional_text(value: Option<&str>) -> SqlValue {
    value.map_or(SqlValue::Null, |value| SqlValue::Text(value.into()))
}
fn text(value: &Value, key: &str) -> GlobalLedgerResult<SqlValue> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(|value| SqlValue::Text(value.into()))
        .ok_or_else(|| {
            failure(
                LedgerCode::InvalidEventColumn.code(),
                LedgerLocation::ProjectSqliteRecord.location(),
            )
        })
}
fn nullable_text(value: &Value, key: &str) -> GlobalLedgerResult<SqlValue> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(SqlValue::Null),
        Some(Value::String(value)) => Ok(SqlValue::Text(value.clone())),
        _ => Err(failure(
            LedgerCode::InvalidEventLink.code(),
            LedgerLocation::ProjectSqliteRecord.location(),
        )),
    }
}
fn integer(value: &Value, key: &str) -> GlobalLedgerResult<SqlValue> {
    value
        .get(key)
        .and_then(Value::as_u64)
        .map(|value| SqlValue::Integer(encode(value)))
        .ok_or_else(|| {
            failure(
                LedgerCode::InvalidEventInteger.code(),
                LedgerLocation::ProjectSqliteRecord.location(),
            )
        })
}
fn failure(code: Code, operation: Location) -> GlobalLedgerError {
    GlobalLedgerError::fatal(code, operation)
}
fn sql_error(error: rusqlite::Error, operation: Location) -> GlobalLedgerError {
    let (detail, write_failure) = match error {
        rusqlite::Error::SqliteFailure(code, _) => (
            Some(format!("SQLite extended code {}", code.extended_code)),
            write_failure_kind(code.code),
        ),
        _ => (None, None),
    };
    GlobalLedgerError {
        code: LedgerCode::LedgerSqliteFailed.as_str(),
        operation: operation.as_str(),
        detail,
        terminal: true,
        rolled_back_work: None,
        io_kind: None,
        write_failure,
        values: None,
    }
}

/// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9.1): the SQLite results that are write
/// failures (I/O, busy, a full disk), read back and tried again, with the I/O kind they report.
/// Every other result (a constraint, a corrupt image, a misuse) is not tried again.
fn write_failure_kind(code: rusqlite::ErrorCode) -> Option<IoKind> {
    match code {
        rusqlite::ErrorCode::DiskFull => Some(IoKind::StorageFull),
        rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
            Some(IoKind::ResourceBusy)
        }
        rusqlite::ErrorCode::ReadOnly => Some(IoKind::ReadOnlyFilesystem),
        rusqlite::ErrorCode::PermissionDenied => Some(IoKind::PermissionDenied),
        rusqlite::ErrorCode::OutOfMemory => Some(IoKind::OutOfMemory),
        rusqlite::ErrorCode::OperationInterrupted => Some(IoKind::Interrupted),
        rusqlite::ErrorCode::SystemIoFailure
        | rusqlite::ErrorCode::CannotOpen
        | rusqlite::ErrorCode::FileLockingProtocolFailed => Some(IoKind::Other),
        _ => None,
    }
}

#[cfg(test)]
#[path = "sqlite/tests.rs"]
mod tests;

// #422 LN-8d: a link set's history page reads its page, whatever follows it.
#[cfg(test)]
#[path = "sqlite/gate_ln8d.rs"]
mod gate_ln8d;

// #422 LN-7c F6 (final-query §1.3): the plan check of a ledger statement, for ledger tests.
#[cfg(test)]
#[path = "sqlite/plan_check.rs"]
pub(super) mod plan_check;

// #422 LN-7c F6: the frame time index at the writer open, and the plan check's rule.
#[cfg(test)]
#[path = "sqlite/gate_ln7c_f6.rs"]
mod gate_ln7c_f6;

// #419 DIAG-RUN: a per-run read is driven by its run's link index.
#[cfg(test)]
#[path = "sqlite/gate_diag_run.rs"]
mod gate_diag_run;

// #422 QP-1: a page's statements stay inside their segment whatever the planner chooses, and no
// time bound drives one.
#[cfg(test)]
#[path = "sqlite/gate_qp1.rs"]
mod gate_qp1;

// ROUT-L RL-1c fix 3 (#411 M1): the suspended report's latest-time and newest-first statements
// read through their indexes with no sort.
#[cfg(test)]
#[path = "sqlite/gate_rl1c_fix3.rs"]
mod gate_rl1c_fix3;

// Workflow #485 START-1 fix round 1: the runs of a range across spans of two sequences, its two
// ends, and the plan of `RUN_STARTS`.
#[cfg(test)]
#[path = "sqlite/gate_485_start1.rs"]
mod gate_485_start1;

// Workflow #468 S1: the run index, written with each batch, its extent at the open, an older
// build's checks of a root that has it, and the plans of its statements.
#[cfg(test)]
#[path = "sqlite/gate_468_s1.rs"]
mod gate_468_s1;

// Workflow #468 S2a: the run index's background fill (the gap, the backfill, a stalled batch,
// a record that fails, the close, the pace) and the plans of its statements.
#[cfg(test)]
#[path = "sqlite/gate_468_s2a.rs"]
mod gate_468_s2a;

// Workflow #468 S2b: the scrub's and `verify --full`'s checks of the run index, the fill's reset
// after a finding, and the plan of the statement the checks add.
#[cfg(test)]
#[path = "sqlite/gate_468_s2b.rs"]
mod gate_468_s2b;

// Workflow #468 S4a: a `QueryRuns` page chosen by the run index (the coverage, every row by hand,
// the filters, the budget, the records read, the reader pool) and the plans of its statements.
#[cfg(test)]
#[path = "sqlite/gate_468_s4a.rs"]
mod gate_468_s4a;

// Workflow #468 S4c: a `QueryRuns` page with a prefix found by the key index (the same rows paged
// to the end, the reads with ten times the runs it does not match, the bound, the walks, an index
// that does not start at 1) and the plans of the statements it adds.
#[cfg(test)]
#[path = "sqlite/gate_468_s4c.rs"]
mod gate_468_s4c;

// Workflow #285 M1: the usage tally, written with the batches (counts that cannot be written, a
// writer killed between two writes, a root without the tables, records an older build wrote, a
// commit whose end is not known, a write of one attempt) and the plans of its statements.
#[cfg(test)]
#[path = "sqlite/gate_285_m1.rs"]
mod gate_285_m1;

// Workflow #285 R2: each reader that wants every record, on a ledger some of whose records are
// reclaimed (it goes on), lost (the code it always had) or recorded as reclaimed and stored all the
// same; the formats; a ledger of format 2 from open to close.
#[cfg(test)]
#[path = "sqlite/gate_285_r2.rs"]
mod gate_285_r2;

// Workflow #285 R3: from which position on the facts can be told in a ledger without some of its
// records, and on which side of a position a record lies that may be gone.
#[cfg(test)]
#[path = "sqlite/gate_285_r3.rs"]
mod gate_285_r3;

// Workflow #285, ledger holds: where a time stands among the records (found by halving, times that
// step back included) and where a run's records lie, and the plans of their statements.
#[cfg(test)]
#[path = "sqlite/gate_285_r6.rs"]
mod gate_285_r6;

// Workflow #285 R9a: what was reclaimed of a run's records, read by the run and beside a `QueryRuns`
// row: the three states, a run without one, a row that does not read, a ledger of format 2, and the
// statement's plan.
#[cfg(test)]
#[path = "sqlite/gate_285_r9a.rs"]
mod gate_285_r9a;
