// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use actingcommand_contract::{
    EventId, EventLinks, EventOrigin, EventPayload, EventType, ReleasePayload, StatePayload,
};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const RELEASE_BASELINE_STATE_KEY: &str = "release.legacy.baseline";
const SOURCE_SCHEMA: &str = "actingcommand.release-ledger-source.v1";
const BASELINE_PAGE_EVENTS: usize = 256;
const OPERATION: Location = LedgerLocation::VerifyReleaseLedgerSource.location();

/// A baseline head hook and the thread that armed it.
#[cfg(any(test, feature = "test-hooks"))]
type ArmedBaselineHeadHook = (std::thread::ThreadId, Box<dyn FnOnce() + Send>);

/// Workflow #381 L1, test hook: the armed hooks, at most one per arming thread.
#[cfg(any(test, feature = "test-hooks"))]
static AFTER_BASELINE_HEAD_HOOKS: std::sync::Mutex<Vec<ArmedBaselineHeadHook>> =
    std::sync::Mutex::new(Vec::new());

/// Workflow #381 L1, test hook: `hook` runs once, on this thread, inside the next
/// [`read_release_baseline_source`] that finds a head, right after the head is read (so the
/// caller's read snapshot is fixed) and before the first row page. An append made there lands in
/// the middle of the scan. Arming again on the same thread replaces the earlier hook.
#[cfg(any(test, feature = "test-hooks"))]
pub fn after_release_baseline_head_for_test(hook: Box<dyn FnOnce() + Send>) {
    let thread = std::thread::current().id();
    let mut hooks = AFTER_BASELINE_HEAD_HOOKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    hooks.retain(|(armed, _)| *armed != thread);
    hooks.push((thread, hook));
}

/// The hook armed on this thread, removed so it runs once.
#[cfg(any(test, feature = "test-hooks"))]
fn armed_baseline_head_hook() -> Option<Box<dyn FnOnce() + Send>> {
    let thread = std::thread::current().id();
    let mut hooks = AFTER_BASELINE_HEAD_HOOKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let index = hooks.iter().position(|(armed, _)| *armed == thread)?;
    Some(hooks.swap_remove(index).1)
}

/// A persistable locator, not a fact or material capability. Every use requires verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseLedgerSourceReference {
    schema_version: String,
    event_id: EventId,
    sequence: u64,
    record_sha256: String,
}

impl ReleaseLedgerSourceReference {
    pub fn schema_version(&self) -> &str {
        &self.schema_version
    }

    pub fn event_id(&self) -> &EventId {
        &self.event_id
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn record_sha256(&self) -> &str {
        &self.record_sha256
    }
}

/// A checked Release result or Release baseline migration. It grants no artifact access.
pub struct VerifiedReleaseLedgerSource {
    reference: ReleaseLedgerSourceReference,
    event: LedgerEventMetadata,
}

impl VerifiedReleaseLedgerSource {
    pub fn reference(&self) -> &ReleaseLedgerSourceReference {
        &self.reference
    }

    pub fn event_id(&self) -> &EventId {
        self.event.event_id()
    }

    pub fn sequence(&self) -> u64 {
        self.event.sequence()
    }

    pub fn event_type(&self) -> EventType {
        self.event.event_type()
    }

    pub fn origin(&self) -> &EventOrigin {
        self.event.origin()
    }

    pub fn links(&self) -> &EventLinks {
        self.event.links()
    }

    pub fn payload(&self) -> &EventPayload {
        self.event.payload()
    }
}

impl fmt::Debug for VerifiedReleaseLedgerSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifiedReleaseLedgerSource")
            .field("reference", &self.reference)
            .field("event_type", &self.event.event_type())
            .finish()
    }
}

/// Captures the authenticated stored row's record hash after checking the fact against
/// that row in this same transaction.
pub fn capture_release_source_reference(
    database: &RuntimeDatabase,
    transaction: &RuntimeTransaction<'_, '_>,
    event: &PersistedEvent,
) -> GlobalLedgerResult<ReleaseLedgerSourceReference> {
    require_owner(database, transaction)?;
    require_release_payload(event.payload())?;
    let record_sha256 = verify_transaction_row(database, transaction, event)?;
    Ok(ReleaseLedgerSourceReference {
        schema_version: SOURCE_SCHEMA.to_owned(),
        event_id: *event.event_id(),
        sequence: event.sequence(),
        record_sha256,
    })
}

/// Verifies a stored locator against the original row, its predecessor and native indexes.
/// The caller retains its transaction; this function opens no connection or material.
pub fn verify_release_source_reference(
    database: &RuntimeDatabase,
    transaction: &RuntimeTransaction<'_, '_>,
    reference: &ReleaseLedgerSourceReference,
) -> GlobalLedgerResult<VerifiedReleaseLedgerSource> {
    require_owner(database, transaction)?;
    if reference.schema_version != SOURCE_SCHEMA || reference.sequence == 0 {
        return Err(failure(
            LedgerCode::ReleaseLedgerSourceReferenceInvalid.code(),
            OPERATION,
        ));
    }
    let head = read_source_head(database, transaction.sql())?.ok_or_else(|| {
        failure(
            LedgerCode::ReleaseLedgerSourceStorageMissing.code(),
            OPERATION,
        )
    })?;
    if reference.sequence > head.sequence {
        return Err(failure(LedgerCode::LedgerRecordMissing.code(), OPERATION));
    }
    let predecessor = source_predecessor(database, transaction.sql(), reference.sequence)?;
    let row = read_source_row(transaction.sql(), reference.sequence)?;
    let (event, projected) = verify_source_row(database, &row, predecessor.hash(&row)?)?;
    verify_source_indexes(transaction.sql(), &projected)?;
    if event.sequence() != reference.sequence
        || event.event_id() != &reference.event_id
        || projected.hash != reference.record_sha256
        || event.sequence() == head.sequence && Some(&projected.hash) != head.hash.as_ref()
    {
        return Err(failure(
            LedgerCode::ReleaseLedgerSourceReferenceMismatch.code(),
            OPERATION,
        ));
    }
    require_release_payload(event.payload())?;
    database.note_read_row(event.sequence());
    Ok(VerifiedReleaseLedgerSource {
        reference: reference.clone(),
        event,
    })
}

/// Checks the fixed Release baseline key as of the authenticated head. Workflow #422 LN-DIAG
/// (LEAN-L model §3.2 step 5 X4, §6; Alice 10-24, #422 ruling 57): the keyed meta row names the
/// head, and the newest stored row must be at it and carry its hash; the candidates are the
/// `state.migrated` records, selected through the event-type index in pages, each authenticated
/// on its own (record and hash, keyed tag, predecessor link, indexed columns, links and
/// artifacts). Duplicate boundaries fail with both original locators, never a first-row win.
/// The read does not grow with the history: a record it does not select is not read here, and its
/// damage is found by the open's verification, by `ledger-maintenance verify --full` and, once the open
/// verifies only its tail, by the scrub.
pub fn read_release_baseline_source(
    database: &RuntimeDatabase,
    transaction: &RuntimeTransaction<'_, '_>,
) -> GlobalLedgerResult<Option<VerifiedReleaseLedgerSource>> {
    require_owner(database, transaction)?;
    let connection = transaction.sql();
    let Some(head) = read_source_head(database, connection)? else {
        return Ok(None);
    };
    #[cfg(any(test, feature = "test-hooks"))]
    {
        if let Some(hook) = armed_baseline_head_hook() {
            hook();
        }
    }
    verify_source_extent(database, connection, &head)?;
    let migrated = SqlValue::Text(views::key(EventType::StateMigrated)?);
    let mut after = 0;
    let mut found: Option<VerifiedReleaseLedgerSource> = None;
    loop {
        let rows = read_rows_bound(
            connection,
            &format!(
                "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE event_type=?1 AND sequence>?2 AND sequence<=?3 ORDER BY sequence LIMIT {BASELINE_PAGE_EVENTS}"
            ),
            &[
                migrated.clone(),
                SqlValue::Integer(encode(after)),
                SqlValue::Integer(encode(head.sequence)),
            ],
            None,
            &mut 0,
            true,
        )?;
        let full = rows.len() >= BASELINE_PAGE_EVENTS;
        for row in rows {
            let (event, projected) = authenticate_source_row(database, connection, &row)?;
            if event.sequence() <= after || event.sequence() > head.sequence {
                return Err(failure(LedgerCode::SequenceDiscontinuity.code(), OPERATION));
            }
            after = event.sequence();
            if is_release_baseline(event.payload()) {
                let current = VerifiedReleaseLedgerSource {
                    reference: ReleaseLedgerSourceReference {
                        schema_version: SOURCE_SCHEMA.to_owned(),
                        event_id: *event.event_id(),
                        sequence: event.sequence(),
                        record_sha256: projected.hash,
                    },
                    event,
                };
                if let Some(first) = found {
                    let mut error =
                        failure(LedgerCode::ReleaseBaselineSourceConflict.code(), OPERATION);
                    error.detail = Some(format!(
                        "first={:?}; conflicting={:?}",
                        first.reference, current.reference,
                    ));
                    return Err(error);
                }
                found = Some(current);
            }
        }
        if !full {
            break;
        }
    }
    Ok(found)
}

/// LN-DIAG (#422): the stored rows end at the authenticated head. The largest sequence is the
/// head's (a read of the primary key's end), and the newest row, authenticated on its own, is the
/// record the head hash names; a ledger without records has neither.
fn verify_source_extent(
    database: &RuntimeDatabase,
    connection: &Connection,
    head: &SourceHead,
) -> GlobalLedgerResult<()> {
    let newest = connection
        .query_row("SELECT MAX(sequence) FROM ledger_events", [], |row| {
            row.get::<_, Option<i64>>(0)
        })
        .map_err(|error| sql_error(error, OPERATION))?
        .map(decode);
    match newest {
        None if head.sequence == 0 => Ok(()),
        Some(newest) if newest == head.sequence => {
            let row = read_source_row(connection, newest)?;
            let (_, projected) = authenticate_source_row(database, connection, &row)?;
            if Some(&projected.hash) == head.hash.as_ref() {
                Ok(())
            } else {
                Err(failure(LedgerCode::LedgerMetaMismatch.code(), OPERATION))
            }
        }
        _ => Err(failure(LedgerCode::LedgerMetaMismatch.code(), OPERATION)),
    }
}

/// LN-DIAG (#422): one stored row, authenticated on its own, as a locator's row is
/// ([`verify_release_source_reference`]): chained from its predecessor (`source_predecessor`), and
/// with its links and artifacts.
fn authenticate_source_row(
    database: &RuntimeDatabase,
    connection: &Connection,
    row: &SqlRow,
) -> GlobalLedgerResult<(LedgerEventMetadata, ProjectedRecord)> {
    let Some(SqlValue::Integer(stored)) = row.first() else {
        return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION));
    };
    let predecessor = match decode(*stored) {
        0 => return Err(failure(LedgerCode::SequenceDiscontinuity.code(), OPERATION)),
        sequence => source_predecessor(database, connection, sequence)?,
    };
    let (event, projected) = verify_source_row(database, row, predecessor.hash(row)?)?;
    verify_source_indexes(connection, &projected)?;
    database.note_read_row(event.sequence());
    Ok((event, projected))
}

/// What comes before a stored record.
enum SourcePredecessor {
    /// Nothing: it is the first.
    None,
    /// The record before it, authenticated, by its hash.
    Stored(String),
    /// Workflow #285 R2: a reclaimed record.
    Reclaimed,
}

impl SourcePredecessor {
    /// The record hash the row after it, `row`, is chained with: after a reclaimed record the one
    /// `row` holds itself, which its tag covers.
    fn hash<'a>(&'a self, row: &'a SqlRow) -> GlobalLedgerResult<Option<&'a str>> {
        match self {
            Self::None => Ok(None),
            Self::Stored(hash) => Ok(Some(hash)),
            Self::Reclaimed => previous_hash(row),
        }
    }
}

/// The predecessor of the record at `sequence`, checked against its own stored predecessor hash,
/// with its links and artifacts. One without its row is `ledger_record_missing` unless it is
/// recorded as reclaimed.
fn source_predecessor(
    database: &RuntimeDatabase,
    connection: &Connection,
    sequence: u64,
) -> GlobalLedgerResult<SourcePredecessor> {
    let predecessor = sequence - 1;
    if predecessor == 0 {
        return Ok(SourcePredecessor::None);
    }
    let Some(row) = find_source_row(connection, predecessor)? else {
        Reclaimed::of(database, connection)
            .require((predecessor, predecessor), source_record_missing)?;
        return Ok(SourcePredecessor::Reclaimed);
    };
    let (_, projected) = verify_source_row(database, &row, previous_hash(&row)?)?;
    verify_source_indexes(connection, &projected)?;
    Ok(SourcePredecessor::Stored(projected.hash))
}

struct SourceHead {
    sequence: u64,
    hash: Option<String>,
}

fn require_owner(
    database: &RuntimeDatabase,
    transaction: &RuntimeTransaction<'_, '_>,
) -> GlobalLedgerResult<()> {
    if !transaction.belongs_to(database) {
        return Err(failure(
            LedgerCode::LedgerTransactionOwnerMismatch.code(),
            OPERATION,
        ));
    }
    Ok(())
}

fn read_source_head(
    database: &RuntimeDatabase,
    connection: &Connection,
) -> GlobalLedgerResult<Option<SourceHead>> {
    let Some(format) = stored_format(connection, OPERATION)? else {
        let declared: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name GLOB 'ledger_*' OR tbl_name GLOB 'ledger_*'",
                [],
                |row| row.get(0),
            )
            .map_err(|error| sql_error(error, OPERATION))?;
        if declared != 0 {
            return Err(failure(
                LedgerCode::LedgerSchemaIncomplete.code(),
                OPERATION,
            ));
        }
        return Ok(None);
    };
    views::installed(connection)?;
    let meta = read_meta(connection)?;
    let marker = SqliteMarker::parse(&meta)?;
    if !marker.fits(format) {
        return Err(failure(
            LedgerCode::LedgerFormatMarkerMismatch.code(),
            OPERATION,
        ));
    }
    let (Some(SqlValue::Integer(next)), Some(SqlValue::Integer(head)), Some(hash)) =
        (meta.get(2), meta.get(3), meta.get(4))
    else {
        return Err(failure(LedgerCode::LedgerMetaMismatch.code(), OPERATION));
    };
    let head = decode(*head);
    let hash = match hash {
        SqlValue::Null if head == 0 => None,
        SqlValue::Text(hash) if head != 0 => Some(hash.as_str()),
        _ => return Err(failure(LedgerCode::LedgerMetaMismatch.code(), OPERATION)),
    };
    if decode(*next) != increment_sequence(head)?
        || meta != meta_row_with_marker(database, decode(*next), head, hash, &marker)
    {
        return Err(failure(LedgerCode::LedgerMetaMismatch.code(), OPERATION));
    }
    Ok(Some(SourceHead {
        sequence: head,
        hash: hash.map(str::to_owned),
    }))
}

fn source_record_missing() -> GlobalLedgerError {
    failure(LedgerCode::LedgerRecordMissing.code(), OPERATION)
}

fn read_source_row(connection: &Connection, sequence: u64) -> GlobalLedgerResult<SqlRow> {
    find_source_row(connection, sequence)?.ok_or_else(source_record_missing)
}

fn find_source_row(connection: &Connection, sequence: u64) -> GlobalLedgerResult<Option<SqlRow>> {
    let mut rows = read_rows(
        connection,
        &format!(
            "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence={}",
            encode(sequence),
        ),
        None,
        &mut 0,
        true,
    )?;
    // The sequence is the primary key: one row, or none.
    Ok(rows.pop())
}

fn previous_hash(row: &SqlRow) -> GlobalLedgerResult<Option<&str>> {
    match row.get(12) {
        Some(SqlValue::Null) => Ok(None),
        Some(SqlValue::Text(hash)) => Ok(Some(hash)),
        _ => Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION)),
    }
}

fn verify_source_row(
    database: &RuntimeDatabase,
    row: &SqlRow,
    previous: Option<&str>,
) -> GlobalLedgerResult<(LedgerEventMetadata, ProjectedRecord)> {
    let Some(SqlValue::Blob(bytes)) = row.get(10) else {
        return Err(failure(LedgerCode::CorruptLedgerRecord.code(), OPERATION));
    };
    let unique: UniqueJsonValue = serde_json::from_slice(bytes).map_err(|error| {
        GlobalLedgerError::json(LedgerCode::CorruptLedgerRecord.code(), OPERATION, &error)
    })?;
    let stored: StoredEventRecord = serde_json::from_value(unique.0).map_err(|error| {
        GlobalLedgerError::json(LedgerCode::CorruptLedgerRecord.code(), OPERATION, &error)
    })?;
    let event = stored
        .clone()
        .into_metadata()
        .map_err(|error| failure(error.code(), OPERATION))?;
    let projected = project_stored_bytes(database, &stored, bytes.clone(), previous)?;
    if *row != projected.event {
        return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION));
    }
    Ok((event, projected))
}

fn verify_source_indexes(
    connection: &Connection,
    projected: &ProjectedRecord,
) -> GlobalLedgerResult<()> {
    let Some(SqlValue::Integer(sequence)) = projected.event.first() else {
        return Err(failure(LedgerCode::LedgerRecordMismatch.code(), OPERATION));
    };
    let links = read_rows(
        connection,
        &format!("SELECT {LINK_COLUMNS} FROM ledger_links WHERE sequence={sequence}"),
        None,
        &mut 0,
        false,
    )?;
    let artifact_limit = projected.artifacts.len().saturating_add(1);
    let artifacts = read_rows(
        connection,
        &format!(
            "SELECT {ARTIFACT_COLUMNS} FROM ledger_artifacts WHERE sequence={sequence} ORDER BY ordinal LIMIT {artifact_limit}",
        ),
        None,
        &mut 0,
        false,
    )?;
    if links != vec![projected.links.clone()] || artifacts != projected.artifacts {
        return Err(failure(LedgerCode::LedgerIndexMismatch.code(), OPERATION));
    }
    Ok(())
}

fn is_release_baseline(payload: &EventPayload) -> bool {
    matches!(payload, EventPayload::State(StatePayload::Migrated(value))
        if value.migration().state_key() == RELEASE_BASELINE_STATE_KEY)
}

fn require_release_payload(payload: &EventPayload) -> GlobalLedgerResult<()> {
    if matches!(
        payload,
        EventPayload::Release(
            ReleasePayload::Staged(_)
                | ReleasePayload::Activated(_)
                | ReleasePayload::RolledBack(_)
        )
    ) || is_release_baseline(payload)
    {
        Ok(())
    } else {
        Err(failure(
            LedgerCode::ReleaseLedgerSourceTypeUnsupported.code(),
            OPERATION,
        ))
    }
}
