// SPDX-License-Identifier: AGPL-3.0-only

use crate::{RuntimeStateError, RuntimeStateResult, StateCode, StateLocation};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Code, Location};
use actingcommand_contract::{
    ReleaseTransitionData, ReleaseTransitionKind, RuntimeReleaseSet, StateMigrationData,
    StateRecoveryAction, StateTransitionStatus, StateValidationResult,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{
    Connection, OptionalExtension, Transaction, TransactionBehavior, params, types::Type,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard};

pub const RUNTIME_STATE_SCHEMA_VERSION: &str = "actingcommand.runtime-state.v1";
pub use actingcommand_runtime_database::{
    DATABASE_FILE as RUNTIME_STATE_DATABASE_FILE,
    INTEGRITY_KEY_FILE as RUNTIME_STATE_INTEGRITY_KEY_FILE,
};
pub const RUNTIME_RELEASE_BLOB_DIRECTORY: &str = "release-blobs";

const MAX_STATE_DOCUMENT_BYTES: usize = 1024 * 1024;
const MAX_PROJECTION_ENTRY_BYTES: usize = 64 * 1024;
static RELEASE_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

mod approval;
pub use approval::*;
mod release;
pub use release::*;
mod planning;
pub use planning::*;
mod fact;
pub use fact::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateDocument {
    state_key: String,
    schema_version: String,
    revision: u64,
    payload: Vec<u8>,
    payload_sha256: String,
    previous_payload_sha256: Option<String>,
}

impl StateDocument {
    pub fn state_key(&self) -> &str {
        &self.state_key
    }

    pub fn schema_version(&self) -> &str {
        &self.schema_version
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub fn payload_sha256(&self) -> &str {
        &self.payload_sha256
    }

    pub fn previous_payload_sha256(&self) -> Option<&str> {
        self.previous_payload_sha256.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionEntry {
    namespace: String,
    entry_key: String,
    ledger_sequence: u64,
    payload: Vec<u8>,
    payload_sha256: String,
}

impl ProjectionEntry {
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn entry_key(&self) -> &str {
        &self.entry_key
    }

    pub const fn ledger_sequence(&self) -> u64 {
        self.ledger_sequence
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    pub fn payload_sha256(&self) -> &str {
        &self.payload_sha256
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedRelease {
    manifest: RuntimeReleaseSet,
    created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseArtifactSources {
    runtime: PathBuf,
    ui: PathBuf,
    resources: BTreeMap<String, PathBuf>,
}

impl ReleaseArtifactSources {
    pub fn new(
        runtime: impl Into<PathBuf>,
        ui: impl Into<PathBuf>,
        resources: BTreeMap<String, PathBuf>,
    ) -> Self {
        Self {
            runtime: runtime.into(),
            ui: ui.into(),
            resources,
        }
    }

    pub fn runtime(&self) -> &Path {
        &self.runtime
    }

    pub fn ui(&self) -> &Path {
        &self.ui
    }

    pub fn resources(&self) -> &BTreeMap<String, PathBuf> {
        &self.resources
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseArtifactKey {
    Runtime,
    Ui,
    Resource(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedReleaseArtifact {
    release_id: String,
    content_sha256: String,
    path: PathBuf,
}

impl ResolvedReleaseArtifact {
    pub fn release_id(&self) -> &str {
        &self.release_id
    }

    pub fn content_sha256(&self) -> &str {
        &self.content_sha256
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl StagedRelease {
    pub const fn manifest(&self) -> &RuntimeReleaseSet {
        &self.manifest
    }

    pub const fn created(&self) -> bool {
        self.created
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveRelease {
    revision: u64,
    manifest: RuntimeReleaseSet,
    previous_release_id: Option<String>,
}

impl ActiveRelease {
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub const fn manifest(&self) -> &RuntimeReleaseSet {
        &self.manifest
    }

    pub fn previous_release_id(&self) -> Option<&str> {
        self.previous_release_id.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseTransitionPreview {
    data: ReleaseTransitionData,
}

impl ReleaseTransitionPreview {
    pub const fn data(&self) -> &ReleaseTransitionData {
        &self.data
    }
}

/// SQLite is the sole mutable-state authority. The keyed envelope detects out-of-band edits;
/// it is an integrity boundary, not encryption or DRM.
pub struct RuntimeStateStore {
    database: Arc<RuntimeDatabase>,
    release_blobs: PathBuf,
}

pub const CATALOG_ACTIVE_STATE_KEY: &str = "policy.catalog.active";
const MAX_CATALOG_STATE_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogStateObservation {
    Applied,
    Unchanged,
    Unknown,
}

pub struct PreparedCatalogState {
    store: Arc<RuntimeStateStore>,
    schema_version: String,
    payload: Vec<u8>,
    expected_payload_sha256: Option<String>,
    migration: Option<StateMigrationData>,
    baseline: Option<StateDocument>,
    migration_baseline: Option<StateMigrationData>,
}

impl PreparedCatalogState {
    pub fn migration(&self) -> Option<&StateMigrationData> {
        self.migration.as_ref()
    }

    pub fn observe(
        &self,
        scope: &actingcommand_runtime_database::RuntimeTransaction<'_, '_>,
    ) -> RuntimeStateResult<CatalogStateObservation> {
        if !scope.belongs_to(&self.store.database) {
            return Err(fatal(
                StateCode::StateTransactionOwnerMismatch.code(),
                StateLocation::ObserveCatalogState.location(),
            ));
        }
        let connection = scope.sql();
        let current = query_document(connection, CATALOG_ACTIVE_STATE_KEY)?
            .map(|row| {
                self.store
                    .validate_document_row(row, StateLocation::ObserveCatalogState.location())
            })
            .transpose()?;
        let highest: Option<i64> = connection
            .query_row(
                "SELECT MAX(revision) FROM state_document_history WHERE state_key=?1",
                [CATALOG_ACTIVE_STATE_KEY],
                |row| row.get(0),
            )
            .map_err(|_| {
                fatal(
                    StateCode::StateDocumentQueryFailed.code(),
                    StateLocation::ObserveCatalogState.location(),
                )
            })?;
        if highest.and_then(|value| u64::try_from(value).ok())
            != current.as_ref().map(|value| value.revision())
        {
            return Ok(CatalogStateObservation::Unknown);
        }
        if let Some(document) = &current {
            let history =
                query_document_revision(connection, CATALOG_ACTIVE_STATE_KEY, document.revision())?
                    .ok_or_else(|| {
                        fatal(
                            StateCode::StateDocumentHistoryMissing.code(),
                            StateLocation::ObserveCatalogState.location(),
                        )
                    })?;
            if self
                .store
                .validate_document_row(history, StateLocation::ObserveCatalogState.location())?
                != *document
            {
                return Ok(CatalogStateObservation::Unknown);
            }
        }
        let migration = if let Some(data) = &self.migration {
            query_migration(connection, data.migration_id())?
                .map(|row| {
                    self.store
                        .validate_migration_row(&row, StateLocation::ObserveCatalogState.location())
                        .map(|value| value.data)
                })
                .transpose()?
        } else {
            None
        };
        let unchanged = current == self.baseline && migration == self.migration_baseline;
        let expected_revision = self.baseline.as_ref().map_or(Some(1), |value| {
            if value.schema_version() == self.schema_version && value.payload() == self.payload {
                Some(value.revision())
            } else {
                value.revision().checked_add(1)
            }
        });
        let expected_previous = self.baseline.as_ref().and_then(|value| {
            if Some(value.revision()) == expected_revision {
                value.previous_payload_sha256()
            } else {
                Some(value.payload_sha256())
            }
        });
        let applied = current.as_ref().is_some_and(|value| {
            value.schema_version() == self.schema_version
                && value.payload() == self.payload
                && Some(value.revision()) == expected_revision
                && value.previous_payload_sha256() == expected_previous
        }) && migration == self.migration;
        Ok(if applied {
            CatalogStateObservation::Applied
        } else if unchanged {
            CatalogStateObservation::Unchanged
        } else {
            CatalogStateObservation::Unknown
        })
    }

    pub fn apply(
        &self,
        scope: &actingcommand_runtime_database::RuntimeTransaction<'_, '_>,
    ) -> RuntimeStateResult<()> {
        if !scope.belongs_to(&self.store.database) {
            return Err(fatal(
                StateCode::StateTransactionOwnerMismatch.code(),
                StateLocation::ApplyCatalogState.location(),
            ));
        }
        let transaction = scope.sql();
        if let Some(current) = query_document(transaction, CATALOG_ACTIVE_STATE_KEY)? {
            self.store
                .validate_document_row(current, StateLocation::ApplyCatalogState.location())?;
        }
        match &self.migration {
            Some(migration) => {
                let actual = self.store.migrate_document_in_transaction(
                    transaction,
                    CATALOG_ACTIVE_STATE_KEY,
                    migration.from_schema_version(),
                    &self.schema_version,
                    &self.payload,
                )?;
                if actual != *migration {
                    return Err(fatal(
                        StateCode::StateMigrationIdentityConflict.code(),
                        StateLocation::ApplyCatalogState.location(),
                    ));
                }
            }
            None => {
                self.store.write_document_in_transaction(
                    transaction,
                    CATALOG_ACTIVE_STATE_KEY,
                    &self.schema_version,
                    &self.payload,
                    self.expected_payload_sha256.as_deref(),
                )?;
            }
        }
        Ok(())
    }
}

fn reject_catalog_key(state_key: &str) -> RuntimeStateResult<()> {
    release::reject_release_key(state_key)?;
    if state_key == CATALOG_ACTIVE_STATE_KEY {
        return Err(request(
            StateCode::CatalogStateOwnerRequired.code(),
            ContractLocation::WriteStateDocument.location(),
        ));
    }
    Ok(())
}

impl RuntimeStateStore {
    pub fn catalog_migration_document(
        &self,
        data: &StateMigrationData,
    ) -> RuntimeStateResult<StateDocument> {
        if data.state_key() != CATALOG_ACTIVE_STATE_KEY {
            return Err(request(
                StateCode::CatalogMigrationIdentityInvalid.code(),
                StateLocation::ReadCatalogMigration.location(),
            ));
        }
        let connection = self.connection(StateLocation::ReadCatalogMigration.location())?;
        let stored = query_migration(&connection, data.migration_id())?.ok_or_else(|| {
            fatal(
                StateCode::StateMigrationRecordMissing.code(),
                StateLocation::ReadCatalogMigration.location(),
            )
        })?;
        if self
            .validate_migration_row(&stored, StateLocation::ReadCatalogMigration.location())?
            .data
            != *data
        {
            return Err(fatal(
                StateCode::StateMigrationIdentityConflict.code(),
                StateLocation::ReadCatalogMigration.location(),
            ));
        }
        let row = connection.query_row(
            "SELECT state_key, schema_version, revision, payload, payload_sha256, previous_payload_sha256, integrity_tag FROM state_document_history WHERE state_key=?1 AND schema_version=?2 AND payload_sha256=?3 ORDER BY revision LIMIT 1",
            params![CATALOG_ACTIVE_STATE_KEY, data.to_schema_version(), data.payload_sha256()], map_document_row,
        ).optional().map_err(|_| fatal(StateCode::StateDocumentQueryFailed.code(), StateLocation::ReadCatalogMigration.location()))?
            .ok_or_else(|| fatal(StateCode::StateMigrationStateMissing.code(), StateLocation::ReadCatalogMigration.location()))?;
        self.validate_document_row(row, StateLocation::ReadCatalogMigration.location())
    }

    pub fn prepare_catalog_write(
        self: &Arc<Self>,
        schema_version: &str,
        payload: &[u8],
        expected_payload_sha256: Option<&str>,
    ) -> RuntimeStateResult<PreparedCatalogState> {
        validate_document_input(CATALOG_ACTIVE_STATE_KEY, schema_version, payload)?;
        if payload.len() > MAX_CATALOG_STATE_BYTES {
            return Err(request(
                StateCode::CatalogStateTooLarge.code(),
                StateLocation::PrepareCatalogState.location(),
            ));
        }
        Ok(PreparedCatalogState {
            store: Arc::clone(self),
            schema_version: schema_version.to_owned(),
            payload: payload.to_vec(),
            expected_payload_sha256: expected_payload_sha256.map(str::to_owned),
            migration: None,
            baseline: self.read_json_document(CATALOG_ACTIVE_STATE_KEY)?,
            migration_baseline: None,
        })
    }

    pub fn prepare_catalog_migration(
        self: &Arc<Self>,
        from_schema_version: &str,
        to_schema_version: &str,
        payload: &[u8],
    ) -> RuntimeStateResult<PreparedCatalogState> {
        let mut prepared = self.prepare_catalog_write(to_schema_version, payload, None)?;
        validate_version(
            from_schema_version,
            StateLocation::PrepareCatalogMigration.location(),
        )?;
        if from_schema_version == to_schema_version {
            return Err(request(
                StateCode::StateMigrationSchemaUnchanged.code(),
                StateLocation::MigrateStateDocument.location(),
            ));
        }
        let hash = sha256(payload);
        prepared.migration = Some(
            StateMigrationData::new(
                migration_id(
                    CATALOG_ACTIVE_STATE_KEY,
                    from_schema_version,
                    to_schema_version,
                    &hash,
                ),
                CATALOG_ACTIVE_STATE_KEY,
                from_schema_version,
                to_schema_version,
                hash,
                StateValidationResult::Passed,
                StateRecoveryAction::ImportedLegacy,
            )
            .map_err(|_| {
                request(
                    StateCode::StateMigrationInvalid.code(),
                    StateLocation::MigrateStateDocument.location(),
                )
            })?,
        );
        let connection = self.connection(StateLocation::PrepareCatalogMigration.location())?;
        prepared.migration_baseline = query_migration(
            &connection,
            prepared
                .migration
                .as_ref()
                .expect("prepared migration")
                .migration_id(),
        )?
        .map(|row| {
            self.validate_migration_row(&row, StateLocation::PrepareCatalogMigration.location())
                .map(|value| value.data)
        })
        .transpose()?;
        Ok(prepared)
    }

    pub fn open(root: &Path, integrity_key: &[u8]) -> RuntimeStateResult<Self> {
        Self::from_database(Arc::new(Self::open_database(root, integrity_key)?))
    }

    /// Constructs the one physical database using the state-owned schema and files.
    /// Host shares this owner at its existing state assembly point.
    pub fn open_database(root: &Path, integrity_key: &[u8]) -> RuntimeStateResult<RuntimeDatabase> {
        RuntimeDatabase::open(
            root,
            integrity_key,
            include_str!("../../../contracts/sqlite/schema.sql"),
            RUNTIME_STATE_SCHEMA_VERSION,
            |root| prepare_release_blob_store(root).map(|_| ()),
        )
    }

    /// Validates the typed state view of an already opened shared database.
    pub fn from_database(database: Arc<RuntimeDatabase>) -> RuntimeStateResult<Self> {
        let store = Self {
            release_blobs: database.root().join(RUNTIME_RELEASE_BLOB_DIRECTORY),
            database,
        };
        store.validate_all()?;
        Ok(store)
    }

    /// Since 0.12.205: the typed state view of an already opened shared database for a reader of
    /// single rows beside the Runtime (`actingd suspended`). Nothing is validated here:
    /// [`Self::from_database`] reads every row of every State table, and the planning signals'
    /// projection grows with the ledger's history. Each document and projection entry is validated
    /// when it is read, as on any view.
    pub fn reading_rows(database: Arc<RuntimeDatabase>) -> Self {
        Self {
            release_blobs: database.root().join(RUNTIME_RELEASE_BLOB_DIRECTORY),
            database,
        }
    }

    pub fn database_path(&self) -> &Path {
        self.database.database_path()
    }

    /// Binds every State-owned row for offline backup/cutover; Ledger rows are separate.
    pub fn maintenance_digest(
        &self,
        limits: actingcommand_runtime_database::MaintenanceLimits,
        deadline: std::time::Instant,
    ) -> RuntimeStateResult<String> {
        self.validate_all()?;
        let mut connection =
            self.connection(StateLocation::SnapshotStateForMaintenance.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|error| {
                RuntimeStateError::maintenance_sql(
                    StateLocation::SnapshotStateForMaintenance.location(),
                    &error,
                )
            })?;
        let mut digest = Sha256::new();
        let mut bytes = 0_u64;
        for table in [
            "state_meta",
            "state_document_history",
            "state_documents",
            "state_migrations",
            "projection_entries",
            "release_generations",
            "release_pointer_history",
            "release_pointer",
            "release_transitions",
        ] {
            digest.update(table.as_bytes());
            let columns = transaction
                .prepare(&format!("SELECT * FROM {table}"))
                .map_err(|error| {
                    RuntimeStateError::maintenance_sql(
                        StateLocation::InspectStateColumns.location(),
                        &error,
                    )
                })?
                .column_count();
            let ordering = (1..=columns)
                .map(|column| column.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let mut statement = transaction
                .prepare(&format!("SELECT * FROM {table} ORDER BY {ordering}"))
                .map_err(|error| {
                    RuntimeStateError::maintenance_sql(
                        StateLocation::ReadStateSnapshot.location(),
                        &error,
                    )
                })?;
            let mut rows = statement.query([]).map_err(|error| {
                RuntimeStateError::maintenance_sql(
                    StateLocation::ReadStateSnapshot.location(),
                    &error,
                )
            })?;
            while let Some(row) = rows.next().map_err(|error| {
                RuntimeStateError::maintenance_sql(
                    StateLocation::ReadStateSnapshot.location(),
                    &error,
                )
            })? {
                digest.update(b"row");
                for index in 0..columns {
                    use rusqlite::types::ValueRef;
                    let value = row.get_ref(index).map_err(|error| {
                        RuntimeStateError::maintenance_sql(
                            StateLocation::ReadStateSnapshot.location(),
                            &error,
                        )
                    })?;
                    let length = match value {
                        ValueRef::Null => {
                            digest.update([0]);
                            0
                        }
                        ValueRef::Integer(value) => {
                            digest.update([1]);
                            digest.update(value.to_be_bytes());
                            8
                        }
                        ValueRef::Real(value) => {
                            digest.update([2]);
                            digest.update(value.to_bits().to_be_bytes());
                            8
                        }
                        ValueRef::Text(value) => {
                            digest.update([3]);
                            digest.update((value.len() as u64).to_be_bytes());
                            digest.update(value);
                            value.len() as u64
                        }
                        ValueRef::Blob(value) => {
                            digest.update([4]);
                            digest.update((value.len() as u64).to_be_bytes());
                            digest.update(value);
                            value.len() as u64
                        }
                    };
                    bytes = bytes.checked_add(length).ok_or_else(|| {
                        fatal(
                            StateCode::StateSnapshotTooLarge.code(),
                            StateLocation::ReadStateSnapshot.location(),
                        )
                    })?;
                    limits.check(bytes, 0, deadline)?;
                }
            }
        }
        transaction.commit().map_err(|error| {
            RuntimeStateError::maintenance_sql(
                StateLocation::SnapshotStateForMaintenance.location(),
                &error,
            )
        })?;
        Ok(format!("sha256:{:x}", digest.finalize()))
    }

    pub fn read_json_document(&self, state_key: &str) -> RuntimeStateResult<Option<StateDocument>> {
        validate_state_key(state_key)?;
        let connection = self.connection(StateLocation::ReadStateDocument.location())?;
        let row = query_document(&connection, state_key)?;
        row.map(|row| self.validate_document_row(row, StateLocation::ReadStateDocument.location()))
            .transpose()
    }

    /// Reads one integrity-protected latest-by-identity projection entry.
    pub fn read_projection_entry(
        &self,
        namespace: &str,
        entry_key: &str,
    ) -> RuntimeStateResult<Option<ProjectionEntry>> {
        validate_projection_identity(namespace, entry_key)?;
        let connection = self.connection(StateLocation::ReadProjectionEntry.location())?;
        query_projection_entry(&connection, namespace, entry_key)?
            .map(|row| {
                self.validate_projection_row(row, StateLocation::ReadProjectionEntry.location())
            })
            .transpose()
    }

    /// Workflow #285 R1: the ledger records the projection's entries name, each once, in order: what
    /// goes of the ledger may be none of them. No entry is validated here.
    pub fn projection_ledger_sequences(&self) -> RuntimeStateResult<BTreeSet<u64>> {
        const OPERATION: Location = StateLocation::ReadProjectionEntry.location();
        let connection = self.connection(OPERATION)?;
        let mut statement = connection
            .prepare("SELECT ledger_sequence FROM projection_entries")
            .map_err(|_| fatal(StateCode::ProjectionEntryQueryFailed.code(), OPERATION))?;
        let rows = statement
            .query_map([], |row| row_u64(row, 0))
            .map_err(|_| fatal(StateCode::ProjectionEntryQueryFailed.code(), OPERATION))?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|_| fatal(StateCode::ProjectionEntryReadFailed.code(), OPERATION))
    }

    /// Compacts a ledger-derived projection to the newest value for one stable identity.
    pub fn write_projection_entry(
        &self,
        namespace: &str,
        entry_key: &str,
        ledger_sequence: u64,
        payload: &[u8],
    ) -> RuntimeStateResult<ProjectionEntry> {
        release::reject_release_namespace(namespace)?;
        if namespace == FACT_TOMBSTONE_NAMESPACE {
            return Err(request(
                StateCode::FactProjectionOwnerRequired.code(),
                StateLocation::WriteProjectionEntry.location(),
            ));
        }
        if namespace == APPROVAL_PROJECTION_NAMESPACE {
            return Err(request(
                StateCode::ApprovalProjectionOwnerRequired.code(),
                StateLocation::WriteProjectionEntry.location(),
            ));
        }
        if namespace == PLANNING_SIGNAL_PROJECTION_NAMESPACE
            || namespace == DETECTION_QUOTA_PROJECTION_NAMESPACE
        {
            return Err(request(
                StateCode::PlanningProjectionOwnerRequired.code(),
                StateLocation::WriteProjectionEntry.location(),
            ));
        }
        validate_projection_input(namespace, entry_key, ledger_sequence, payload)?;
        let payload_sha256 = sha256(payload);
        let mut connection = self.connection(StateLocation::WriteProjectionEntry.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    StateLocation::WriteProjectionEntry.location(),
                )
            })?;
        let entry = self.write_projection_in_transaction(
            &transaction,
            namespace,
            entry_key,
            ledger_sequence,
            payload,
            &payload_sha256,
        )?;
        transaction.commit().map_err(|_| {
            fatal(
                StateCode::StateTransactionCommitFailed.code(),
                StateLocation::WriteProjectionEntry.location(),
            )
        })?;
        Ok(entry)
    }

    fn write_projection_in_transaction(
        &self,
        transaction: &Transaction<'_>,
        namespace: &str,
        entry_key: &str,
        ledger_sequence: u64,
        payload: &[u8],
        payload_sha256: &str,
    ) -> RuntimeStateResult<ProjectionEntry> {
        let sqlite_sequence = sqlite_integer(
            ledger_sequence,
            StateCode::ProjectionSequenceOverflow.code(),
            StateLocation::WriteProjectionEntry.location(),
        )?;
        if let Some(existing) = query_projection_entry(transaction, namespace, entry_key)? {
            let existing = self.validate_projection_row(
                existing,
                StateLocation::WriteProjectionEntry.location(),
            )?;
            if existing.ledger_sequence > ledger_sequence {
                return Ok(existing);
            }
            if existing.ledger_sequence == ledger_sequence {
                if existing.payload_sha256 != payload_sha256 || existing.payload != payload {
                    return Err(fatal(
                        StateCode::ProjectionEntrySequenceConflict.code(),
                        StateLocation::WriteProjectionEntry.location(),
                    ));
                }
                return Ok(existing);
            }
        }
        let sequence = ledger_sequence.to_be_bytes();
        let integrity_tag = self.integrity_tag(
            "projection-entry-v1",
            &[
                namespace.as_bytes(),
                entry_key.as_bytes(),
                &sequence,
                payload,
                payload_sha256.as_bytes(),
            ],
        );
        transaction
            .execute(
                "INSERT INTO projection_entries
                 (namespace, entry_key, ledger_sequence, payload, payload_sha256, integrity_tag)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(namespace, entry_key) DO UPDATE SET
                    ledger_sequence = excluded.ledger_sequence,
                    payload = excluded.payload,
                    payload_sha256 = excluded.payload_sha256,
                    integrity_tag = excluded.integrity_tag",
                params![
                    namespace,
                    entry_key,
                    sqlite_sequence,
                    payload,
                    payload_sha256,
                    integrity_tag
                ],
            )
            .map_err(|_| {
                fatal(
                    StateCode::ProjectionEntryWriteFailed.code(),
                    StateLocation::WriteProjectionEntry.location(),
                )
            })?;
        Ok(ProjectionEntry {
            namespace: namespace.to_owned(),
            entry_key: entry_key.to_owned(),
            ledger_sequence,
            payload: payload.to_vec(),
            payload_sha256: payload_sha256.to_owned(),
        })
    }

    pub fn write_json_document(
        &self,
        state_key: &str,
        schema_version: &str,
        payload: &[u8],
        expected_payload_sha256: Option<&str>,
    ) -> RuntimeStateResult<StateDocument> {
        reject_catalog_key(state_key)?;
        validate_document_input(state_key, schema_version, payload)?;
        let mut connection = self.connection(ContractLocation::WriteStateDocument.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    ContractLocation::WriteStateDocument.location(),
                )
            })?;
        let result = self.write_document_in_transaction(
            &transaction,
            state_key,
            schema_version,
            payload,
            expected_payload_sha256,
        )?;
        transaction.commit().map_err(|_| {
            fatal(
                StateCode::StateTransactionCommitFailed.code(),
                ContractLocation::WriteStateDocument.location(),
            )
        })?;
        Ok(result)
    }

    fn write_document_in_transaction(
        &self,
        transaction: &Transaction<'_>,
        state_key: &str,
        schema_version: &str,
        payload: &[u8],
        expected_payload_sha256: Option<&str>,
    ) -> RuntimeStateResult<StateDocument> {
        validate_document_input(state_key, schema_version, payload)?;
        let payload_sha256 = sha256(payload);
        let current = query_document(transaction, state_key)?;
        if current.as_ref().map(|row| row.payload_sha256.as_str()) != expected_payload_sha256 {
            return Err(request(
                SharedCode::StateDocumentChanged.code(),
                ContractLocation::WriteStateDocument.location(),
            ));
        }
        if let Some(current) = current.as_ref().filter(|row| {
            row.schema_version == schema_version && row.payload_sha256 == payload_sha256
        }) {
            let current = DocumentRow {
                state_key: current.state_key.clone(),
                schema_version: current.schema_version.clone(),
                revision: current.revision,
                payload: current.payload.clone(),
                payload_sha256: current.payload_sha256.clone(),
                previous_payload_sha256: current.previous_payload_sha256.clone(),
                integrity_tag: current.integrity_tag.clone(),
            };
            return self
                .validate_document_row(current, ContractLocation::WriteStateDocument.location());
        }
        let revision = current
            .as_ref()
            .map_or(Ok(1_u64), |row| row.revision.checked_add(1).ok_or(()))
            .map_err(|()| {
                fatal(
                    StateCode::StateRevisionOverflow.code(),
                    ContractLocation::WriteStateDocument.location(),
                )
            })?;
        let previous = current.map(|row| row.payload_sha256);
        let integrity_tag = self.document_integrity_tag(
            state_key,
            schema_version,
            revision,
            payload,
            &payload_sha256,
            previous.as_deref(),
        );
        insert_document_revision(
            transaction,
            state_key,
            schema_version,
            revision,
            payload,
            &payload_sha256,
            previous.as_deref(),
            &integrity_tag,
        )?;
        Ok(StateDocument {
            state_key: state_key.to_owned(),
            schema_version: schema_version.to_owned(),
            revision,
            payload: payload.to_vec(),
            payload_sha256,
            previous_payload_sha256: previous,
        })
    }

    pub fn migrate_legacy_json_document(
        &self,
        state_key: &str,
        from_schema_version: &str,
        to_schema_version: &str,
        payload: &[u8],
    ) -> RuntimeStateResult<StateMigrationData> {
        reject_catalog_key(state_key)?;
        validate_document_input(state_key, to_schema_version, payload)?;
        validate_version(
            from_schema_version,
            StateLocation::MigrateStateDocument.location(),
        )?;
        if from_schema_version == to_schema_version {
            return Err(request(
                StateCode::StateMigrationSchemaUnchanged.code(),
                StateLocation::MigrateStateDocument.location(),
            ));
        }
        let mut connection = self.connection(StateLocation::MigrateStateDocument.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    StateLocation::MigrateStateDocument.location(),
                )
            })?;
        let result = self.migrate_document_in_transaction(
            &transaction,
            state_key,
            from_schema_version,
            to_schema_version,
            payload,
        )?;
        transaction.commit().map_err(|_| {
            fatal(
                StateCode::StateTransactionCommitFailed.code(),
                StateLocation::MigrateStateDocument.location(),
            )
        })?;
        Ok(result)
    }

    fn migrate_document_in_transaction(
        &self,
        transaction: &Transaction<'_>,
        state_key: &str,
        from_schema_version: &str,
        to_schema_version: &str,
        payload: &[u8],
    ) -> RuntimeStateResult<StateMigrationData> {
        validate_document_input(state_key, to_schema_version, payload)?;
        validate_version(
            from_schema_version,
            StateLocation::MigrateStateDocument.location(),
        )?;
        if from_schema_version == to_schema_version {
            return Err(request(
                StateCode::StateMigrationSchemaUnchanged.code(),
                StateLocation::MigrateStateDocument.location(),
            ));
        }
        let payload_sha256 = sha256(payload);
        let migration_id = migration_id(
            state_key,
            from_schema_version,
            to_schema_version,
            &payload_sha256,
        );
        let data = StateMigrationData::new(
            migration_id.clone(),
            state_key,
            from_schema_version,
            to_schema_version,
            payload_sha256.clone(),
            StateValidationResult::Passed,
            StateRecoveryAction::ImportedLegacy,
        )
        .map_err(|_| {
            request(
                StateCode::StateMigrationInvalid.code(),
                StateLocation::MigrateStateDocument.location(),
            )
        })?;
        let data_json = serde_json::to_vec(&data).map_err(|_| {
            fatal(
                StateCode::StateMigrationEncodeFailed.code(),
                StateLocation::MigrateStateDocument.location(),
            )
        })?;
        let current = query_document(transaction, state_key)?;
        let existing_migration = query_migration(transaction, data.migration_id())?;
        match current {
            Some(current) if current.payload_sha256 != payload_sha256 => {
                return Err(fatal(
                    StateCode::StateMigrationContentConflict.code(),
                    StateLocation::MigrateStateDocument.location(),
                ));
            }
            None => {
                if existing_migration.is_some() {
                    return Err(fatal(
                        StateCode::StateMigrationStateMissing.code(),
                        StateLocation::MigrateStateDocument.location(),
                    ));
                }
                let integrity_tag = self.document_integrity_tag(
                    state_key,
                    to_schema_version,
                    1,
                    payload,
                    &payload_sha256,
                    None,
                );
                insert_document_revision(
                    transaction,
                    state_key,
                    to_schema_version,
                    1,
                    payload,
                    &payload_sha256,
                    None,
                    &integrity_tag,
                )?;
            }
            Some(current) if current.schema_version == from_schema_version => {
                if existing_migration.is_some() {
                    return Err(fatal(
                        StateCode::StateMigrationStateConflict.code(),
                        StateLocation::MigrateStateDocument.location(),
                    ));
                }
                let revision = current.revision.checked_add(1).ok_or_else(|| {
                    fatal(
                        StateCode::StateRevisionOverflow.code(),
                        StateLocation::MigrateStateDocument.location(),
                    )
                })?;
                let integrity_tag = self.document_integrity_tag(
                    state_key,
                    to_schema_version,
                    revision,
                    payload,
                    &payload_sha256,
                    Some(&current.payload_sha256),
                );
                insert_document_revision(
                    transaction,
                    state_key,
                    to_schema_version,
                    revision,
                    payload,
                    &payload_sha256,
                    Some(&current.payload_sha256),
                    &integrity_tag,
                )?;
            }
            Some(current) if current.schema_version == to_schema_version => {
                let existing = existing_migration.as_ref().ok_or_else(|| {
                    fatal(
                        StateCode::StateMigrationRecordMissing.code(),
                        StateLocation::MigrateStateDocument.location(),
                    )
                })?;
                let existing = self.validate_migration_row(
                    existing,
                    StateLocation::MigrateStateDocument.location(),
                )?;
                if existing.data != data {
                    return Err(fatal(
                        StateCode::StateMigrationIdentityConflict.code(),
                        StateLocation::MigrateStateDocument.location(),
                    ));
                }
            }
            Some(_) => {
                return Err(fatal(
                    StateCode::StateMigrationSchemaConflict.code(),
                    StateLocation::MigrateStateDocument.location(),
                ));
            }
        }
        let integrity_tag = self.integrity_tag(
            "state-migration-v1",
            &[migration_id.as_bytes(), data_json.as_slice()],
        );
        if existing_migration.is_none() {
            transaction
                .execute(
                    "INSERT INTO state_migrations
                     (migration_id, data_json, integrity_tag) VALUES (?1, ?2, ?3)",
                    params![migration_id, data_json, integrity_tag],
                )
                .map_err(|_| {
                    fatal(
                        StateCode::StateMigrationWriteFailed.code(),
                        StateLocation::MigrateStateDocument.location(),
                    )
                })?;
        }
        Ok(data)
    }

    pub fn rollback_json_document(
        &self,
        state_key: &str,
        target_revision: u64,
        expected_payload_sha256: &str,
    ) -> RuntimeStateResult<StateDocument> {
        reject_catalog_key(state_key)?;
        validate_state_key(state_key)?;
        if target_revision == 0 {
            return Err(request(
                StateCode::StateRollbackRevisionInvalid.code(),
                StateLocation::RollbackStateDocument.location(),
            ));
        }
        let mut connection = self.connection(StateLocation::RollbackStateDocument.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    StateLocation::RollbackStateDocument.location(),
                )
            })?;
        let current = query_document(&transaction, state_key)?.ok_or_else(|| {
            request(
                StateCode::StateDocumentMissing.code(),
                StateLocation::RollbackStateDocument.location(),
            )
        })?;
        let current =
            self.validate_document_row(current, StateLocation::RollbackStateDocument.location())?;
        if current.payload_sha256() != expected_payload_sha256 {
            return Err(request(
                SharedCode::StateDocumentChanged.code(),
                StateLocation::RollbackStateDocument.location(),
            ));
        }
        if target_revision >= current.revision() {
            return Err(request(
                StateCode::StateRollbackRevisionNotOlder.code(),
                StateLocation::RollbackStateDocument.location(),
            ));
        }
        let target = query_document_revision(&transaction, state_key, target_revision)?
            .ok_or_else(|| {
                request(
                    StateCode::StateRollbackRevisionMissing.code(),
                    StateLocation::RollbackStateDocument.location(),
                )
            })?;
        let target =
            self.validate_document_row(target, StateLocation::RollbackStateDocument.location())?;
        let revision = current.revision().checked_add(1).ok_or_else(|| {
            fatal(
                StateCode::StateRevisionOverflow.code(),
                StateLocation::RollbackStateDocument.location(),
            )
        })?;
        let integrity_tag = self.document_integrity_tag(
            state_key,
            target.schema_version(),
            revision,
            target.payload(),
            target.payload_sha256(),
            Some(current.payload_sha256()),
        );
        insert_document_revision(
            &transaction,
            state_key,
            target.schema_version(),
            revision,
            target.payload(),
            target.payload_sha256(),
            Some(current.payload_sha256()),
            &integrity_tag,
        )?;
        transaction.commit().map_err(|_| {
            fatal(
                StateCode::StateTransactionCommitFailed.code(),
                StateLocation::RollbackStateDocument.location(),
            )
        })?;
        Ok(StateDocument {
            state_key: state_key.to_owned(),
            schema_version: target.schema_version().to_owned(),
            revision,
            payload: target.payload().to_vec(),
            payload_sha256: target.payload_sha256().to_owned(),
            previous_payload_sha256: Some(current.payload_sha256().to_owned()),
        })
    }

    pub fn migrations(&self) -> RuntimeStateResult<Vec<StateMigrationData>> {
        let connection = self.connection(StateLocation::ReadStateMigrations.location())?;
        let mut statement = connection
            .prepare(
                "SELECT migration_id, data_json, integrity_tag
                 FROM state_migrations ORDER BY migration_id",
            )
            .map_err(|_| {
                fatal(
                    StateCode::StateMigrationQueryFailed.code(),
                    StateLocation::ReadStateMigrations.location(),
                )
            })?;
        let rows = statement
            .query_map([], |row| {
                Ok(MigrationRow {
                    migration_id: row.get(0)?,
                    data_json: row.get(1)?,
                    integrity_tag: row.get(2)?,
                })
            })
            .map_err(|_| {
                fatal(
                    StateCode::StateMigrationQueryFailed.code(),
                    StateLocation::ReadStateMigrations.location(),
                )
            })?;
        rows.map(|row| {
            let row = row.map_err(|_| {
                fatal(
                    StateCode::StateMigrationReadFailed.code(),
                    StateLocation::ReadStateMigrations.location(),
                )
            })?;
            self.validate_migration_row(&row, StateLocation::ReadStateMigrations.location())
                .map(|row| row.data)
        })
        .collect()
    }

    pub fn stage_release(
        &self,
        manifest: RuntimeReleaseSet,
        sources: &ReleaseArtifactSources,
    ) -> RuntimeStateResult<StagedRelease> {
        self.require_legacy_release_writer()?;
        manifest.validate().map_err(|_| {
            request(
                StateCode::ReleaseManifestInvalid.code(),
                StateLocation::StageRelease.location(),
            )
        })?;
        self.publish_release_artifacts(&manifest, sources)?;
        let manifest_json = serde_json::to_vec(&manifest).map_err(|_| {
            fatal(
                StateCode::ReleaseManifestEncodeFailed.code(),
                StateLocation::StageRelease.location(),
            )
        })?;
        let manifest_sha256 = manifest.manifest_sha256();
        if manifest_sha256 != sha256_release_manifest(&manifest_json, manifest.release_id()) {
            return Err(fatal(
                StateCode::ReleaseManifestHashMismatch.code(),
                StateLocation::StageRelease.location(),
            ));
        }
        let integrity_tag = self.integrity_tag(
            "release-generation-v1",
            &[
                manifest.release_id().as_bytes(),
                manifest_sha256.as_bytes(),
                manifest_json.as_slice(),
            ],
        );
        let mut connection = self.connection(StateLocation::StageRelease.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    StateLocation::StageRelease.location(),
                )
            })?;
        self.require_legacy_release_connection(&self.database.borrow_transaction(&transaction))?;
        let created = transaction
            .execute(
                "INSERT OR IGNORE INTO release_generations
                 (release_id, manifest_json, manifest_sha256, integrity_tag)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    manifest.release_id(),
                    manifest_json,
                    manifest_sha256,
                    integrity_tag
                ],
            )
            .map_err(|_| {
                fatal(
                    StateCode::ReleaseGenerationWriteFailed.code(),
                    StateLocation::StageRelease.location(),
                )
            })?
            == 1;
        if !created {
            let existing =
                query_release(&transaction, manifest.release_id())?.ok_or_else(|| {
                    fatal(
                        StateCode::ReleaseGenerationMissing.code(),
                        StateLocation::StageRelease.location(),
                    )
                })?;
            let existing =
                self.validate_release_row(existing, StateLocation::StageRelease.location())?;
            if existing != manifest {
                return Err(fatal(
                    StateCode::ReleaseGenerationIdentityConflict.code(),
                    StateLocation::StageRelease.location(),
                ));
            }
        }
        transaction.commit().map_err(|_| {
            fatal(
                StateCode::StateTransactionCommitFailed.code(),
                StateLocation::StageRelease.location(),
            )
        })?;
        Ok(StagedRelease { manifest, created })
    }

    pub fn resolve_active_release_artifact(
        &self,
        key: &ReleaseArtifactKey,
    ) -> RuntimeStateResult<ResolvedReleaseArtifact> {
        let active = self.active_release()?.ok_or_else(|| {
            request(
                StateCode::ReleaseActiveMissing.code(),
                StateLocation::ResolveReleaseArtifact.location(),
            )
        })?;
        let content_sha256 = match key {
            ReleaseArtifactKey::Runtime => active.manifest.runtime_content_sha256(),
            ReleaseArtifactKey::Ui => active.manifest.ui_content_sha256(),
            ReleaseArtifactKey::Resource(resource_id) => active
                .manifest
                .resources()
                .iter()
                .find(|resource| resource.resource_id() == resource_id)
                .map(|resource| resource.content_sha256())
                .ok_or_else(|| {
                    request(
                        StateCode::ReleaseResourceUnknown.code(),
                        StateLocation::ResolveReleaseArtifact.location(),
                    )
                })?,
        };
        let path = self.release_blob_path(
            content_sha256,
            StateLocation::ResolveReleaseArtifact.location(),
        )?;
        verify_release_blob(
            &path,
            content_sha256,
            StateLocation::ResolveReleaseArtifact.location(),
        )?;
        Ok(ResolvedReleaseArtifact {
            release_id: active.manifest.release_id().to_owned(),
            content_sha256: content_sha256.to_owned(),
            path,
        })
    }

    pub fn release_generations(&self) -> RuntimeStateResult<Vec<RuntimeReleaseSet>> {
        let connection = self.connection(StateLocation::ReadReleaseGenerations.location())?;
        let mut statement = connection
            .prepare(
                "SELECT release_id, manifest_json, manifest_sha256, integrity_tag
                 FROM release_generations ORDER BY release_id",
            )
            .map_err(|_| {
                fatal(
                    StateCode::ReleaseGenerationQueryFailed.code(),
                    StateLocation::ReadReleaseGenerations.location(),
                )
            })?;
        let rows = statement.query_map([], map_release_row).map_err(|_| {
            fatal(
                StateCode::ReleaseGenerationQueryFailed.code(),
                StateLocation::ReadReleaseGenerations.location(),
            )
        })?;
        rows.map(|row| {
            self.validate_release_row(
                row.map_err(|_| {
                    fatal(
                        StateCode::ReleaseGenerationReadFailed.code(),
                        StateLocation::ReadReleaseGenerations.location(),
                    )
                })?,
                StateLocation::ReadReleaseGenerations.location(),
            )
        })
        .collect()
    }

    pub fn active_release(&self) -> RuntimeStateResult<Option<ActiveRelease>> {
        let mut connection = self.connection(StateLocation::ReadActiveRelease.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    StateLocation::ReadActiveRelease.location(),
                )
            })?;
        self.verify_release_read_sources(&self.database.borrow_transaction(&transaction))?;
        let active = self.read_active_release_metadata(
            &transaction,
            StateLocation::ReadActiveRelease.location(),
        )?;
        drop(transaction);
        drop(connection);
        if let Some(active) = &active {
            self.verify_release_artifacts(
                active.manifest(),
                StateLocation::ReadActiveRelease.location(),
            )?;
        }
        Ok(active)
    }

    pub fn preview_release_transition(
        &self,
        kind: ReleaseTransitionKind,
        release_id: &str,
    ) -> RuntimeStateResult<ReleaseTransitionPreview> {
        let connection = self.connection(StateLocation::PreviewReleaseTransition.location())?;
        let target = query_release(&connection, release_id)?.ok_or_else(|| {
            request(
                StateCode::ReleaseGenerationUnknown.code(),
                StateLocation::PreviewReleaseTransition.location(),
            )
        })?;
        let target =
            self.validate_release_row(target, StateLocation::PreviewReleaseTransition.location())?;
        let current = self.read_active_release(
            &connection,
            StateLocation::PreviewReleaseTransition.location(),
        )?;
        let previous_release_id = current
            .as_ref()
            .map(|active| active.manifest.release_id().to_owned());
        if previous_release_id.as_deref() == Some(release_id) {
            return Err(request(
                StateCode::ReleaseAlreadyActive.code(),
                StateLocation::PreviewReleaseTransition.location(),
            ));
        }
        if kind == ReleaseTransitionKind::Rollback {
            let Some(current) = &current else {
                return Err(request(
                    StateCode::ReleaseRollbackWithoutActive.code(),
                    StateLocation::PreviewReleaseTransition.location(),
                ));
            };
            if !was_release_active(&connection, release_id)?
                && current.previous_release_id() != Some(release_id)
            {
                return Err(request(
                    StateCode::ReleaseRollbackTargetNotActiveHistory.code(),
                    StateLocation::PreviewReleaseTransition.location(),
                ));
            }
        }
        let pointer_revision = current
            .as_ref()
            .map_or(Ok(1_u64), |active| active.revision.checked_add(1).ok_or(()))
            .map_err(|()| {
                fatal(
                    StateCode::ReleasePointerRevisionOverflow.code(),
                    StateLocation::PreviewReleaseTransition.location(),
                )
            })?;
        let transition_id = release_transition_id(
            kind,
            previous_release_id.as_deref(),
            release_id,
            pointer_revision,
            &target.manifest_sha256(),
        );
        let data = ReleaseTransitionData::new(
            transition_id,
            kind,
            previous_release_id,
            release_id,
            pointer_revision,
            target.manifest_sha256(),
            StateTransitionStatus::new(StateValidationResult::Passed, StateRecoveryAction::None),
        )
        .map_err(|_| {
            request(
                StateCode::ReleaseTransitionInvalid.code(),
                StateLocation::PreviewReleaseTransition.location(),
            )
        })?;
        Ok(ReleaseTransitionPreview { data })
    }

    pub fn commit_release_transition(
        &self,
        preview: &ReleaseTransitionPreview,
    ) -> RuntimeStateResult<ActiveRelease> {
        self.require_legacy_release_writer()?;
        preview.data.validate().map_err(|_| {
            request(
                StateCode::ReleaseTransitionInvalid.code(),
                StateLocation::CommitReleaseTransition.location(),
            )
        })?;
        let mut connection = self.connection(StateLocation::CommitReleaseTransition.location())?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    StateLocation::CommitReleaseTransition.location(),
                )
            })?;
        self.require_legacy_release_connection(&self.database.borrow_transaction(&transaction))?;
        let current = self.read_active_release(
            &transaction,
            StateLocation::CommitReleaseTransition.location(),
        )?;
        let active = self.apply_release_transition_metadata(&transaction, preview)?;
        if current.as_ref().map(ActiveRelease::manifest) != Some(active.manifest()) {
            self.verify_release_artifacts(
                active.manifest(),
                StateLocation::CommitReleaseTransition.location(),
            )?;
        }
        transaction.commit().map_err(|_| {
            fatal(
                StateCode::StateTransactionCommitFailed.code(),
                StateLocation::CommitReleaseTransition.location(),
            )
        })?;
        Ok(active)
    }

    fn apply_release_transition_metadata(
        &self,
        transaction: &Transaction<'_>,
        preview: &ReleaseTransitionPreview,
    ) -> RuntimeStateResult<ActiveRelease> {
        if let Some(existing) = query_release_transition(transaction, preview.data.transition_id())?
        {
            let existing = self.validate_release_transition_row(
                &existing,
                StateLocation::CommitReleaseTransition.location(),
            )?;
            if existing != preview.data {
                return Err(fatal(
                    StateCode::ReleaseTransitionIdentityConflict.code(),
                    StateLocation::CommitReleaseTransition.location(),
                ));
            }
            let active = self
                .read_active_release_metadata(
                    transaction,
                    StateLocation::CommitReleaseTransition.location(),
                )?
                .ok_or_else(|| {
                    fatal(
                        StateCode::ReleasePointerMissingAfterTransition.code(),
                        StateLocation::CommitReleaseTransition.location(),
                    )
                })?;
            return Ok(active);
        }
        let current = self.read_active_release_metadata(
            transaction,
            StateLocation::CommitReleaseTransition.location(),
        )?;
        let expected_revision = current
            .as_ref()
            .map_or(Some(1), |active| active.revision.checked_add(1));
        if current.as_ref().map(|active| active.manifest.release_id())
            != preview.data.previous_release_id()
            || expected_revision != Some(preview.data.pointer_revision())
        {
            return Err(request(
                StateCode::ReleasePointerChanged.code(),
                StateLocation::CommitReleaseTransition.location(),
            ));
        }
        let target = query_release(transaction, preview.data.release_id())?.ok_or_else(|| {
            request(
                StateCode::ReleaseGenerationUnknown.code(),
                StateLocation::CommitReleaseTransition.location(),
            )
        })?;
        let target = self
            .validate_release_metadata(target, StateLocation::CommitReleaseTransition.location())?;
        if target.manifest_sha256() != preview.data.manifest_sha256() {
            return Err(fatal(
                StateCode::ReleaseTransitionManifestChanged.code(),
                StateLocation::CommitReleaseTransition.location(),
            ));
        }
        if preview.data.kind() == ReleaseTransitionKind::Rollback
            && !was_release_active(transaction, preview.data.release_id())?
            && current
                .as_ref()
                .and_then(ActiveRelease::previous_release_id)
                != Some(preview.data.release_id())
        {
            return Err(request(
                StateCode::ReleaseRollbackTargetNotActiveHistory.code(),
                StateLocation::CommitReleaseTransition.location(),
            ));
        }
        let pointer_revision = sqlite_integer(
            preview.data.pointer_revision(),
            StateCode::ReleasePointerRevisionOverflow.code(),
            StateLocation::CommitReleaseTransition.location(),
        )?;
        let pointer_tag = self.pointer_integrity_tag(
            preview.data.pointer_revision(),
            preview.data.release_id(),
            preview.data.previous_release_id(),
        );
        transaction
            .execute(
                "INSERT INTO release_pointer_history
                 (revision, release_id, previous_release_id, integrity_tag)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    pointer_revision,
                    preview.data.release_id(),
                    preview.data.previous_release_id(),
                    pointer_tag
                ],
            )
            .map_err(|_| {
                fatal(
                    StateCode::ReleasePointerHistoryWriteFailed.code(),
                    StateLocation::CommitReleaseTransition.location(),
                )
            })?;
        transaction
            .execute(
                "INSERT INTO release_pointer
                 (singleton, revision, release_id, previous_release_id, integrity_tag)
                 VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT(singleton) DO UPDATE SET
                    revision = excluded.revision,
                    release_id = excluded.release_id,
                    previous_release_id = excluded.previous_release_id,
                    integrity_tag = excluded.integrity_tag",
                params![
                    pointer_revision,
                    preview.data.release_id(),
                    preview.data.previous_release_id(),
                    pointer_tag
                ],
            )
            .map_err(|_| {
                fatal(
                    StateCode::ReleasePointerWriteFailed.code(),
                    StateLocation::CommitReleaseTransition.location(),
                )
            })?;
        let data_json = serde_json::to_vec(&preview.data).map_err(|_| {
            fatal(
                StateCode::ReleaseTransitionEncodeFailed.code(),
                StateLocation::CommitReleaseTransition.location(),
            )
        })?;
        let transition_tag = self.integrity_tag(
            "release-transition-v1",
            &[
                preview.data.transition_id().as_bytes(),
                data_json.as_slice(),
            ],
        );
        transaction
            .execute(
                "INSERT INTO release_transitions
                 (transition_id, data_json, integrity_tag) VALUES (?1, ?2, ?3)",
                params![preview.data.transition_id(), data_json, transition_tag],
            )
            .map_err(|_| {
                fatal(
                    StateCode::ReleaseTransitionWriteFailed.code(),
                    StateLocation::CommitReleaseTransition.location(),
                )
            })?;
        Ok(ActiveRelease {
            revision: preview.data.pointer_revision(),
            manifest: target,
            previous_release_id: preview.data.previous_release_id().map(str::to_owned),
        })
    }

    pub fn release_transitions(&self) -> RuntimeStateResult<Vec<ReleaseTransitionData>> {
        let connection = self.connection(StateLocation::ReadReleaseTransitions.location())?;
        let mut statement = connection
            .prepare(
                "SELECT transition_id, data_json, integrity_tag
                 FROM release_transitions ORDER BY transition_id",
            )
            .map_err(|_| {
                fatal(
                    StateCode::ReleaseTransitionQueryFailed.code(),
                    StateLocation::ReadReleaseTransitions.location(),
                )
            })?;
        let rows = statement
            .query_map([], |row| {
                Ok(TransitionRow {
                    transition_id: row.get(0)?,
                    data_json: row.get(1)?,
                    integrity_tag: row.get(2)?,
                })
            })
            .map_err(|_| {
                fatal(
                    StateCode::ReleaseTransitionQueryFailed.code(),
                    StateLocation::ReadReleaseTransitions.location(),
                )
            })?;
        rows.map(|row| {
            let row = row.map_err(|_| {
                fatal(
                    StateCode::ReleaseTransitionReadFailed.code(),
                    StateLocation::ReadReleaseTransitions.location(),
                )
            })?;
            self.validate_release_transition_row(
                &row,
                StateLocation::ReadReleaseTransitions.location(),
            )
        })
        .collect()
    }

    fn validate_all(&self) -> RuntimeStateResult<()> {
        let mut connection = self.connection(StateLocation::ValidateRuntimeState.location())?;
        // One read snapshot: a document and the release pointer are each checked against a history
        // read by another statement, and check-config reads a running Runtime's database without
        // its owner lock. Read apart, a commit between the two shows the new row without its
        // history, which is no damage of the stored records.
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| {
                fatal(
                    StateCode::StateTransactionBeginFailed.code(),
                    StateLocation::ValidateRuntimeState.location(),
                )
            })?;
        validate_document_tables(self, &transaction)?;
        validate_projection_entries(self, &transaction)?;
        validate_pointer_tables(self, &transaction)?;
        drop(transaction);
        drop(connection);
        self.migrations()?;
        self.release_generations()?;
        self.release_transitions()?;
        Ok(())
    }

    fn read_active_release(
        &self,
        connection: &Connection,
        operation: Location,
    ) -> RuntimeStateResult<Option<ActiveRelease>> {
        let active = self.read_active_release_metadata(connection, operation)?;
        if let Some(active) = &active {
            self.verify_release_artifacts(active.manifest(), operation)?;
        }
        Ok(active)
    }

    fn read_active_release_metadata(
        &self,
        connection: &Connection,
        operation: Location,
    ) -> RuntimeStateResult<Option<ActiveRelease>> {
        let pointer = query_pointer(connection)?;
        let Some(pointer) = pointer else {
            return Ok(None);
        };
        self.validate_pointer_row(&pointer, operation)?;
        let manifest = query_release(connection, &pointer.release_id)?
            .ok_or_else(|| fatal(StateCode::ReleasePointerTargetMissing.code(), operation))?;
        let manifest = self.validate_release_metadata(manifest, operation)?;
        Ok(Some(ActiveRelease {
            revision: pointer.revision,
            manifest,
            previous_release_id: pointer.previous_release_id,
        }))
    }

    fn validate_document_row(
        &self,
        row: DocumentRow,
        operation: Location,
    ) -> RuntimeStateResult<StateDocument> {
        validate_document_input(&row.state_key, &row.schema_version, &row.payload)
            .map_err(|_| fatal(StateCode::StateDocumentInvalid.code(), operation))?;
        if row.revision == 0
            || row.payload_sha256 != sha256(&row.payload)
            || row.integrity_tag
                != self.document_integrity_tag(
                    &row.state_key,
                    &row.schema_version,
                    row.revision,
                    &row.payload,
                    &row.payload_sha256,
                    row.previous_payload_sha256.as_deref(),
                )
        {
            return Err(fatal(
                StateCode::StateDocumentIntegrityMismatch.code(),
                operation,
            ));
        }
        Ok(StateDocument {
            state_key: row.state_key,
            schema_version: row.schema_version,
            revision: row.revision,
            payload: row.payload,
            payload_sha256: row.payload_sha256,
            previous_payload_sha256: row.previous_payload_sha256,
        })
    }

    fn validate_projection_row(
        &self,
        row: ProjectionRow,
        operation: Location,
    ) -> RuntimeStateResult<ProjectionEntry> {
        validate_projection_input(
            &row.namespace,
            &row.entry_key,
            row.ledger_sequence,
            &row.payload,
        )
        .map_err(|_| fatal(StateCode::ProjectionEntryInvalid.code(), operation))?;
        let sequence = row.ledger_sequence.to_be_bytes();
        if row.payload_sha256 != sha256(&row.payload)
            || row.integrity_tag
                != self.integrity_tag(
                    "projection-entry-v1",
                    &[
                        row.namespace.as_bytes(),
                        row.entry_key.as_bytes(),
                        &sequence,
                        row.payload.as_slice(),
                        row.payload_sha256.as_bytes(),
                    ],
                )
        {
            return Err(fatal(
                StateCode::ProjectionEntryIntegrityMismatch.code(),
                operation,
            ));
        }
        Ok(ProjectionEntry {
            namespace: row.namespace,
            entry_key: row.entry_key,
            ledger_sequence: row.ledger_sequence,
            payload: row.payload,
            payload_sha256: row.payload_sha256,
        })
    }

    fn validate_migration_row(
        &self,
        row: &MigrationRow,
        operation: Location,
    ) -> RuntimeStateResult<ValidatedMigration> {
        let data = serde_json::from_slice::<StateMigrationData>(&row.data_json)
            .map_err(|_| fatal(StateCode::StateMigrationInvalid.code(), operation))?;
        data.validate()
            .map_err(|_| fatal(StateCode::StateMigrationInvalid.code(), operation))?;
        if data.migration_id() != row.migration_id
            || row.integrity_tag
                != self.integrity_tag(
                    "state-migration-v1",
                    &[row.migration_id.as_bytes(), row.data_json.as_slice()],
                )
        {
            return Err(fatal(
                StateCode::StateMigrationIntegrityMismatch.code(),
                operation,
            ));
        }
        Ok(ValidatedMigration { data })
    }

    fn validate_release_row(
        &self,
        row: ReleaseRow,
        operation: Location,
    ) -> RuntimeStateResult<RuntimeReleaseSet> {
        let manifest = self.validate_release_metadata(row, operation)?;
        self.verify_release_artifacts(&manifest, operation)?;
        Ok(manifest)
    }

    fn validate_release_metadata(
        &self,
        row: ReleaseRow,
        operation: Location,
    ) -> RuntimeStateResult<RuntimeReleaseSet> {
        let manifest = serde_json::from_slice::<RuntimeReleaseSet>(&row.manifest_json)
            .map_err(|_| fatal(StateCode::ReleaseManifestInvalid.code(), operation))?;
        manifest
            .validate()
            .map_err(|_| fatal(StateCode::ReleaseManifestInvalid.code(), operation))?;
        if manifest.release_id() != row.release_id
            || manifest.manifest_sha256() != row.manifest_sha256
            || row.manifest_sha256 != sha256_release_manifest(&row.manifest_json, &row.release_id)
            || row.integrity_tag
                != self.integrity_tag(
                    "release-generation-v1",
                    &[
                        row.release_id.as_bytes(),
                        row.manifest_sha256.as_bytes(),
                        row.manifest_json.as_slice(),
                    ],
                )
        {
            return Err(fatal(
                StateCode::ReleaseGenerationIntegrityMismatch.code(),
                operation,
            ));
        }
        Ok(manifest)
    }

    fn publish_release_artifacts(
        &self,
        manifest: &RuntimeReleaseSet,
        sources: &ReleaseArtifactSources,
    ) -> RuntimeStateResult<()> {
        let expected_resources = manifest
            .resources()
            .iter()
            .map(|resource| resource.resource_id().to_owned())
            .collect::<BTreeSet<_>>();
        if sources.resources.keys().cloned().collect::<BTreeSet<_>>() != expected_resources {
            return Err(request(
                StateCode::ReleaseArtifactSourcesMismatch.code(),
                StateLocation::StageRelease.location(),
            ));
        }
        self.publish_release_artifact(sources.runtime(), manifest.runtime_content_sha256())?;
        self.publish_release_artifact(sources.ui(), manifest.ui_content_sha256())?;
        for resource in manifest.resources() {
            let source = sources
                .resources
                .get(resource.resource_id())
                .ok_or_else(|| {
                    request(
                        StateCode::ReleaseArtifactSourcesMismatch.code(),
                        StateLocation::StageRelease.location(),
                    )
                })?;
            self.publish_release_artifact(source, resource.content_sha256())?;
        }
        Ok(())
    }

    fn publish_release_artifact(
        &self,
        source: &Path,
        expected_sha256: &str,
    ) -> RuntimeStateResult<()> {
        let destination =
            self.release_blob_path(expected_sha256, StateLocation::StageRelease.location())?;
        if destination.exists() {
            return verify_release_blob(
                &destination,
                expected_sha256,
                StateLocation::StageRelease.location(),
            );
        }
        require_release_regular_file(
            source,
            StateCode::ReleaseArtifactSourceInvalid.code(),
            StateLocation::StageRelease.location(),
        )?;
        let digest = expected_sha256.strip_prefix("sha256:").ok_or_else(|| {
            request(
                StateCode::ReleaseArtifactHashInvalid.code(),
                StateLocation::StageRelease.location(),
            )
        })?;
        let temporary = self.release_blobs.join(format!(
            ".{digest}.{}.{}.tmp",
            std::process::id(),
            RELEASE_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let result = copy_and_hash_release_artifact(source, &temporary, expected_sha256);
        if let Err(error) = result {
            remove_release_temporary(&temporary)?;
            return Err(error);
        }
        match fs::rename(&temporary, &destination) {
            Ok(()) => sync_state_directory(&self.release_blobs)?,
            Err(_) if destination.exists() => {
                remove_release_temporary(&temporary)?;
                verify_release_blob(
                    &destination,
                    expected_sha256,
                    StateLocation::StageRelease.location(),
                )?;
            }
            Err(_) => {
                remove_release_temporary(&temporary)?;
                return Err(fatal(
                    StateCode::ReleaseArtifactPublishFailed.code(),
                    StateLocation::StageRelease.location(),
                ));
            }
        }
        verify_release_blob(
            &destination,
            expected_sha256,
            StateLocation::StageRelease.location(),
        )
    }

    fn verify_release_artifacts(
        &self,
        manifest: &RuntimeReleaseSet,
        operation: Location,
    ) -> RuntimeStateResult<()> {
        for content_sha256 in std::iter::once(manifest.runtime_content_sha256())
            .chain(std::iter::once(manifest.ui_content_sha256()))
            .chain(
                manifest
                    .resources()
                    .iter()
                    .map(|resource| resource.content_sha256()),
            )
        {
            let path = self.release_blob_path(content_sha256, operation)?;
            verify_release_blob(&path, content_sha256, operation)?;
        }
        Ok(())
    }

    fn release_blob_path(
        &self,
        content_sha256: &str,
        operation: Location,
    ) -> RuntimeStateResult<PathBuf> {
        let digest = content_sha256
            .strip_prefix("sha256:")
            .filter(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            })
            .ok_or_else(|| request(StateCode::ReleaseArtifactHashInvalid.code(), operation))?;
        Ok(self.release_blobs.join(digest))
    }

    fn validate_pointer_row(
        &self,
        row: &PointerRow,
        operation: Location,
    ) -> RuntimeStateResult<()> {
        if row.revision == 0
            || row.previous_release_id.as_deref() == Some(row.release_id.as_str())
            || row.integrity_tag
                != self.pointer_integrity_tag(
                    row.revision,
                    &row.release_id,
                    row.previous_release_id.as_deref(),
                )
        {
            return Err(fatal(
                StateCode::ReleasePointerIntegrityMismatch.code(),
                operation,
            ));
        }
        Ok(())
    }

    fn validate_release_transition_row(
        &self,
        row: &TransitionRow,
        operation: Location,
    ) -> RuntimeStateResult<ReleaseTransitionData> {
        let data = serde_json::from_slice::<ReleaseTransitionData>(&row.data_json)
            .map_err(|_| fatal(StateCode::ReleaseTransitionInvalid.code(), operation))?;
        data.validate()
            .map_err(|_| fatal(StateCode::ReleaseTransitionInvalid.code(), operation))?;
        if data.transition_id() != row.transition_id
            || row.integrity_tag
                != self.integrity_tag(
                    "release-transition-v1",
                    &[row.transition_id.as_bytes(), row.data_json.as_slice()],
                )
        {
            return Err(fatal(
                StateCode::ReleaseTransitionIntegrityMismatch.code(),
                operation,
            ));
        }
        Ok(data)
    }

    fn document_integrity_tag(
        &self,
        state_key: &str,
        schema_version: &str,
        revision: u64,
        payload: &[u8],
        payload_sha256: &str,
        previous_payload_sha256: Option<&str>,
    ) -> String {
        let revision = revision.to_be_bytes();
        self.integrity_tag(
            "state-document-v1",
            &[
                state_key.as_bytes(),
                schema_version.as_bytes(),
                &revision,
                payload,
                payload_sha256.as_bytes(),
                previous_payload_sha256.unwrap_or_default().as_bytes(),
            ],
        )
    }

    fn pointer_integrity_tag(
        &self,
        revision: u64,
        release_id: &str,
        previous_release_id: Option<&str>,
    ) -> String {
        let revision = revision.to_be_bytes();
        self.integrity_tag(
            "release-pointer-v1",
            &[
                &revision,
                release_id.as_bytes(),
                previous_release_id.unwrap_or_default().as_bytes(),
            ],
        )
    }

    fn integrity_tag(&self, domain: &str, fields: &[&[u8]]) -> String {
        self.database.integrity_tag(domain, fields)
    }

    fn connection(&self, operation: Location) -> RuntimeStateResult<MutexGuard<'_, Connection>> {
        self.database.connection(operation).map_err(Into::into)
    }
}

struct DocumentRow {
    state_key: String,
    schema_version: String,
    revision: u64,
    payload: Vec<u8>,
    payload_sha256: String,
    previous_payload_sha256: Option<String>,
    integrity_tag: String,
}

struct ProjectionRow {
    namespace: String,
    entry_key: String,
    ledger_sequence: u64,
    payload: Vec<u8>,
    payload_sha256: String,
    integrity_tag: String,
}

struct MigrationRow {
    migration_id: String,
    data_json: Vec<u8>,
    integrity_tag: String,
}

struct ValidatedMigration {
    data: StateMigrationData,
}

struct ReleaseRow {
    release_id: String,
    manifest_json: Vec<u8>,
    manifest_sha256: String,
    integrity_tag: String,
}

struct PointerRow {
    revision: u64,
    release_id: String,
    previous_release_id: Option<String>,
    integrity_tag: String,
}

struct TransitionRow {
    transition_id: String,
    data_json: Vec<u8>,
    integrity_tag: String,
}

fn query_document(
    connection: &Connection,
    state_key: &str,
) -> RuntimeStateResult<Option<DocumentRow>> {
    connection
        .query_row(
            "SELECT state_key, schema_version, revision, payload, payload_sha256,
                    previous_payload_sha256, integrity_tag
             FROM state_documents WHERE state_key = ?1",
            [state_key],
            map_document_row,
        )
        .optional()
        .map_err(|_| {
            fatal(
                StateCode::StateDocumentQueryFailed.code(),
                StateLocation::QueryStateDocument.location(),
            )
        })
}

fn query_projection_entry(
    connection: &Connection,
    namespace: &str,
    entry_key: &str,
) -> RuntimeStateResult<Option<ProjectionRow>> {
    connection
        .query_row(
            "SELECT namespace, entry_key, ledger_sequence, payload, payload_sha256, integrity_tag
             FROM projection_entries WHERE namespace = ?1 AND entry_key = ?2",
            params![namespace, entry_key],
            |row| {
                Ok(ProjectionRow {
                    namespace: row.get(0)?,
                    entry_key: row.get(1)?,
                    ledger_sequence: row_u64(row, 2)?,
                    payload: row.get(3)?,
                    payload_sha256: row.get(4)?,
                    integrity_tag: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(|_| {
            fatal(
                StateCode::ProjectionEntryQueryFailed.code(),
                StateLocation::QueryProjectionEntry.location(),
            )
        })
}

fn query_document_revision(
    connection: &Connection,
    state_key: &str,
    revision: u64,
) -> RuntimeStateResult<Option<DocumentRow>> {
    let revision = sqlite_integer(
        revision,
        StateCode::StateRevisionOverflow.code(),
        StateLocation::QueryStateDocumentRevision.location(),
    )?;
    connection
        .query_row(
            "SELECT state_key, schema_version, revision, payload, payload_sha256,
                    previous_payload_sha256, integrity_tag
             FROM state_document_history WHERE state_key = ?1 AND revision = ?2",
            params![state_key, revision],
            map_document_row,
        )
        .optional()
        .map_err(|_| {
            fatal(
                StateCode::StateHistoryQueryFailed.code(),
                StateLocation::QueryStateDocumentRevision.location(),
            )
        })
}

fn map_document_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentRow> {
    Ok(DocumentRow {
        state_key: row.get(0)?,
        schema_version: row.get(1)?,
        revision: row_u64(row, 2)?,
        payload: row.get(3)?,
        payload_sha256: row.get(4)?,
        previous_payload_sha256: row.get(5)?,
        integrity_tag: row.get(6)?,
    })
}

#[allow(clippy::too_many_arguments)]
fn insert_document_revision(
    transaction: &Transaction<'_>,
    state_key: &str,
    schema_version: &str,
    revision: u64,
    payload: &[u8],
    payload_sha256: &str,
    previous_payload_sha256: Option<&str>,
    integrity_tag: &str,
) -> RuntimeStateResult<()> {
    let revision = sqlite_integer(
        revision,
        StateCode::StateRevisionOverflow.code(),
        ContractLocation::WriteStateDocument.location(),
    )?;
    transaction
        .execute(
            "INSERT INTO state_document_history
             (state_key, schema_version, revision, payload, payload_sha256,
              previous_payload_sha256, integrity_tag)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                state_key,
                schema_version,
                revision,
                payload,
                payload_sha256,
                previous_payload_sha256,
                integrity_tag
            ],
        )
        .map_err(|_| {
            fatal(
                StateCode::StateHistoryWriteFailed.code(),
                ContractLocation::WriteStateDocument.location(),
            )
        })?;
    transaction
        .execute(
            "INSERT INTO state_documents
             (state_key, schema_version, revision, payload, payload_sha256,
              previous_payload_sha256, integrity_tag)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(state_key) DO UPDATE SET
                schema_version = excluded.schema_version,
                revision = excluded.revision,
                payload = excluded.payload,
                payload_sha256 = excluded.payload_sha256,
                previous_payload_sha256 = excluded.previous_payload_sha256,
                integrity_tag = excluded.integrity_tag",
            params![
                state_key,
                schema_version,
                revision,
                payload,
                payload_sha256,
                previous_payload_sha256,
                integrity_tag
            ],
        )
        .map_err(|_| {
            fatal(
                StateCode::StateDocumentWriteFailed.code(),
                ContractLocation::WriteStateDocument.location(),
            )
        })?;
    Ok(())
}

fn query_migration(
    connection: &Connection,
    migration_id: &str,
) -> RuntimeStateResult<Option<MigrationRow>> {
    connection
        .query_row(
            "SELECT migration_id, data_json, integrity_tag
             FROM state_migrations WHERE migration_id = ?1",
            [migration_id],
            |row| {
                Ok(MigrationRow {
                    migration_id: row.get(0)?,
                    data_json: row.get(1)?,
                    integrity_tag: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|_| {
            fatal(
                StateCode::StateMigrationQueryFailed.code(),
                StateLocation::QueryStateMigration.location(),
            )
        })
}

fn query_release(
    connection: &Connection,
    release_id: &str,
) -> RuntimeStateResult<Option<ReleaseRow>> {
    connection
        .query_row(
            "SELECT release_id, manifest_json, manifest_sha256, integrity_tag
             FROM release_generations WHERE release_id = ?1",
            [release_id],
            map_release_row,
        )
        .optional()
        .map_err(|_| {
            fatal(
                StateCode::ReleaseGenerationQueryFailed.code(),
                StateLocation::QueryReleaseGeneration.location(),
            )
        })
}

fn map_release_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReleaseRow> {
    Ok(ReleaseRow {
        release_id: row.get(0)?,
        manifest_json: row.get(1)?,
        manifest_sha256: row.get(2)?,
        integrity_tag: row.get(3)?,
    })
}

fn query_pointer(connection: &Connection) -> RuntimeStateResult<Option<PointerRow>> {
    connection
        .query_row(
            "SELECT revision, release_id, previous_release_id, integrity_tag
             FROM release_pointer WHERE singleton = 1",
            [],
            |row| {
                Ok(PointerRow {
                    revision: row_u64(row, 0)?,
                    release_id: row.get(1)?,
                    previous_release_id: row.get(2)?,
                    integrity_tag: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(|_| {
            fatal(
                StateCode::ReleasePointerQueryFailed.code(),
                StateLocation::QueryReleasePointer.location(),
            )
        })
}

fn query_release_transition(
    connection: &Connection,
    transition_id: &str,
) -> RuntimeStateResult<Option<TransitionRow>> {
    connection
        .query_row(
            "SELECT transition_id, data_json, integrity_tag
             FROM release_transitions WHERE transition_id = ?1",
            [transition_id],
            |row| {
                Ok(TransitionRow {
                    transition_id: row.get(0)?,
                    data_json: row.get(1)?,
                    integrity_tag: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(|_| {
            fatal(
                StateCode::ReleaseTransitionQueryFailed.code(),
                StateLocation::QueryReleaseTransition.location(),
            )
        })
}

fn was_release_active(connection: &Connection, release_id: &str) -> RuntimeStateResult<bool> {
    connection
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM release_pointer_history WHERE release_id = ?1
             )",
            [release_id],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|_| {
            fatal(
                StateCode::ReleaseHistoryQueryFailed.code(),
                StateLocation::QueryReleaseHistory.location(),
            )
        })
}

fn validate_document_tables(
    store: &RuntimeStateStore,
    connection: &Connection,
) -> RuntimeStateResult<()> {
    let mut statement = connection
        .prepare(
            "SELECT state_key, schema_version, revision, payload, payload_sha256,
                    previous_payload_sha256, integrity_tag
             FROM state_document_history ORDER BY state_key, revision",
        )
        .map_err(|_| {
            fatal(
                StateCode::StateHistoryQueryFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
    let rows = statement.query_map([], map_document_row).map_err(|_| {
        fatal(
            StateCode::StateHistoryQueryFailed.code(),
            StateLocation::ValidateRuntimeState.location(),
        )
    })?;
    let mut history = BTreeSet::new();
    for row in rows {
        let row = row.map_err(|_| {
            fatal(
                StateCode::StateHistoryReadFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
        history.insert((
            row.state_key.clone(),
            row.revision,
            row.payload_sha256.clone(),
        ));
        store.validate_document_row(row, StateLocation::ValidateRuntimeState.location())?;
    }
    let mut statement = connection
        .prepare(
            "SELECT state_key, schema_version, revision, payload, payload_sha256,
                    previous_payload_sha256, integrity_tag
             FROM state_documents ORDER BY state_key",
        )
        .map_err(|_| {
            fatal(
                StateCode::StateDocumentQueryFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
    let rows = statement.query_map([], map_document_row).map_err(|_| {
        fatal(
            StateCode::StateDocumentQueryFailed.code(),
            StateLocation::ValidateRuntimeState.location(),
        )
    })?;
    for row in rows {
        let row = row.map_err(|_| {
            fatal(
                StateCode::StateDocumentReadFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
        if !history.contains(&(
            row.state_key.clone(),
            row.revision,
            row.payload_sha256.clone(),
        )) {
            return Err(fatal(
                StateCode::StateDocumentHistoryMissing.code(),
                StateLocation::ValidateRuntimeState.location(),
            ));
        }
        store.validate_document_row(row, StateLocation::ValidateRuntimeState.location())?;
    }
    Ok(())
}

fn validate_projection_entries(
    store: &RuntimeStateStore,
    connection: &Connection,
) -> RuntimeStateResult<()> {
    let mut statement = connection
        .prepare(
            "SELECT namespace, entry_key, ledger_sequence, payload, payload_sha256, integrity_tag
             FROM projection_entries ORDER BY namespace, entry_key",
        )
        .map_err(|_| {
            fatal(
                StateCode::ProjectionEntryQueryFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
    let rows = statement
        .query_map([], |row| {
            Ok(ProjectionRow {
                namespace: row.get(0)?,
                entry_key: row.get(1)?,
                ledger_sequence: row_u64(row, 2)?,
                payload: row.get(3)?,
                payload_sha256: row.get(4)?,
                integrity_tag: row.get(5)?,
            })
        })
        .map_err(|_| {
            fatal(
                StateCode::ProjectionEntryQueryFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
    for row in rows {
        let row = row.map_err(|_| {
            fatal(
                StateCode::ProjectionEntryReadFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
        store.validate_projection_row(row, StateLocation::ValidateRuntimeState.location())?;
    }
    Ok(())
}

fn validate_pointer_tables(
    store: &RuntimeStateStore,
    connection: &Connection,
) -> RuntimeStateResult<()> {
    let mut statement = connection
        .prepare(
            "SELECT revision, release_id, previous_release_id, integrity_tag
             FROM release_pointer_history ORDER BY revision",
        )
        .map_err(|_| {
            fatal(
                StateCode::ReleaseHistoryQueryFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
    let rows = statement
        .query_map([], |row| {
            Ok(PointerRow {
                revision: row_u64(row, 0)?,
                release_id: row.get(1)?,
                previous_release_id: row.get(2)?,
                integrity_tag: row.get(3)?,
            })
        })
        .map_err(|_| {
            fatal(
                StateCode::ReleaseHistoryQueryFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
    let mut revisions = BTreeSet::new();
    for row in rows {
        let row = row.map_err(|_| {
            fatal(
                StateCode::ReleaseHistoryReadFailed.code(),
                StateLocation::ValidateRuntimeState.location(),
            )
        })?;
        store.validate_pointer_row(&row, StateLocation::ValidateRuntimeState.location())?;
        revisions.insert(row.revision);
    }
    if let Some(pointer) = query_pointer(connection)? {
        store.validate_pointer_row(&pointer, StateLocation::ValidateRuntimeState.location())?;
        if !revisions.contains(&pointer.revision) {
            return Err(fatal(
                StateCode::ReleasePointerHistoryMissing.code(),
                StateLocation::ValidateRuntimeState.location(),
            ));
        }
    }
    Ok(())
}

fn validate_document_input(
    state_key: &str,
    schema_version: &str,
    payload: &[u8],
) -> RuntimeStateResult<()> {
    validate_state_key(state_key)?;
    validate_version(
        schema_version,
        StateLocation::ValidateStateDocument.location(),
    )?;
    if payload.is_empty() || payload.len() > MAX_STATE_DOCUMENT_BYTES {
        return Err(request(
            StateCode::StateDocumentSizeInvalid.code(),
            StateLocation::ValidateStateDocument.location(),
        ));
    }
    serde_json::from_slice::<serde_json::Value>(payload).map_err(|_| {
        request(
            StateCode::StateDocumentJsonInvalid.code(),
            StateLocation::ValidateStateDocument.location(),
        )
    })?;
    Ok(())
}

fn validate_state_key(value: &str) -> RuntimeStateResult<()> {
    if value.is_empty()
        || value.len() > 128
        || !value.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'.' | b'_' | b':' | b'-')
        })
    {
        return Err(request(
            StateCode::StateKeyInvalid.code(),
            StateLocation::ValidateStateKey.location(),
        ));
    }
    Ok(())
}

fn validate_projection_identity(namespace: &str, entry_key: &str) -> RuntimeStateResult<()> {
    if namespace.is_empty()
        || namespace.len() > 128
        || entry_key.is_empty()
        || entry_key.len() > 256
        || !namespace.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'.' | b'_' | b':' | b'-')
        })
        || !entry_key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b':' | b'-'))
    {
        return Err(request(
            StateCode::ProjectionEntryIdentityInvalid.code(),
            StateLocation::ValidateProjectionEntry.location(),
        ));
    }
    Ok(())
}

fn validate_projection_input(
    namespace: &str,
    entry_key: &str,
    ledger_sequence: u64,
    payload: &[u8],
) -> RuntimeStateResult<()> {
    validate_projection_identity(namespace, entry_key)?;
    if ledger_sequence == 0 || payload.is_empty() || payload.len() > MAX_PROJECTION_ENTRY_BYTES {
        return Err(request(
            StateCode::ProjectionEntryInvalid.code(),
            StateLocation::ValidateProjectionEntry.location(),
        ));
    }
    serde_json::from_slice::<serde_json::Value>(payload).map_err(|_| {
        request(
            StateCode::ProjectionEntryPayloadInvalid.code(),
            StateLocation::ValidateProjectionEntry.location(),
        )
    })?;
    Ok(())
}

fn validate_version(value: &str, operation: Location) -> RuntimeStateResult<()> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'+'))
    {
        return Err(request(StateCode::StateVersionInvalid.code(), operation));
    }
    Ok(())
}

fn prepare_release_blob_store(root: &Path) -> RuntimeStateResult<PathBuf> {
    let path = root.join(RUNTIME_RELEASE_BLOB_DIRECTORY);
    if path.exists() {
        require_regular_directory(&path)?;
    } else {
        fs::create_dir(&path).map_err(|_| {
            fatal(
                StateCode::ReleaseArtifactRootCreateFailed.code(),
                ContractLocation::OpenRuntimeState.location(),
            )
        })?;
        require_regular_directory(&path)?;
        sync_state_directory(root)?;
    }
    Ok(path)
}

fn copy_and_hash_release_artifact(
    source: &Path,
    destination: &Path,
    expected_sha256: &str,
) -> RuntimeStateResult<()> {
    let mut source = File::open(source).map_err(|_| {
        fatal(
            StateCode::ReleaseArtifactReadFailed.code(),
            StateLocation::StageRelease.location(),
        )
    })?;
    let mut destination = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(destination)
        .map_err(|_| {
            fatal(
                StateCode::ReleaseArtifactStageFailed.code(),
                StateLocation::StageRelease.location(),
            )
        })?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = source.read(&mut buffer).map_err(|_| {
            fatal(
                StateCode::ReleaseArtifactReadFailed.code(),
                StateLocation::StageRelease.location(),
            )
        })?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
        destination.write_all(&buffer[..read]).map_err(|_| {
            fatal(
                StateCode::ReleaseArtifactStageFailed.code(),
                StateLocation::StageRelease.location(),
            )
        })?;
    }
    destination.sync_all().map_err(|_| {
        fatal(
            StateCode::ReleaseArtifactStageFailed.code(),
            StateLocation::StageRelease.location(),
        )
    })?;
    let actual = format!("sha256:{:x}", digest.finalize());
    if actual != expected_sha256 {
        return Err(fatal(
            StateCode::ReleaseArtifactHashMismatch.code(),
            StateLocation::StageRelease.location(),
        ));
    }
    Ok(())
}

fn verify_release_blob(
    path: &Path,
    expected_sha256: &str,
    operation: Location,
) -> RuntimeStateResult<()> {
    require_release_regular_file(
        path,
        StateCode::ReleaseArtifactUnavailable.code(),
        operation,
    )?;
    let mut file = File::open(path)
        .map_err(|_| fatal(StateCode::ReleaseArtifactReadFailed.code(), operation))?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| fatal(StateCode::ReleaseArtifactReadFailed.code(), operation))?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    if format!("sha256:{:x}", digest.finalize()) != expected_sha256 {
        return Err(fatal(
            StateCode::ReleaseArtifactHashMismatch.code(),
            operation,
        ));
    }
    Ok(())
}

fn require_release_regular_file(
    path: &Path,
    code: Code,
    operation: Location,
) -> RuntimeStateResult<()> {
    let metadata = fs::symlink_metadata(path).map_err(|_| fatal(code, operation))?;
    if !metadata.is_file() || is_link_or_reparse(&metadata) {
        return Err(fatal(code, operation));
    }
    Ok(())
}

fn remove_release_temporary(path: &Path) -> RuntimeStateResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(fatal(
            StateCode::ReleaseArtifactCleanupFailed.code(),
            StateLocation::StageRelease.location(),
        )),
    }
}

fn require_regular_directory(path: &Path) -> RuntimeStateResult<()> {
    let metadata = fs::symlink_metadata(path).map_err(|_| {
        fatal(
            SharedCode::StateRootInspectFailed.code(),
            ContractLocation::OpenRuntimeState.location(),
        )
    })?;
    if !metadata.is_dir() || is_link_or_reparse(&metadata) {
        return Err(fatal(
            SharedCode::StateRootUnsafe.code(),
            ContractLocation::OpenRuntimeState.location(),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn sync_state_directory(path: &Path) -> RuntimeStateResult<()> {
    OpenOptions::new()
        .read(true)
        .open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| {
            fatal(
                SharedCode::StateDirectorySyncFailed.code(),
                ContractLocation::OpenRuntimeState.location(),
            )
        })
}

#[cfg(not(unix))]
fn sync_state_directory(_path: &Path) -> RuntimeStateResult<()> {
    // Rust's standard library cannot open Windows directories for fsync without unsafe flags.
    Ok(())
}

#[cfg(windows)]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

fn migration_id(
    state_key: &str,
    from_schema_version: &str,
    to_schema_version: &str,
    payload_sha256: &str,
) -> String {
    format!(
        "migration:{}",
        digest_fields(&[
            b"state-migration-v1",
            state_key.as_bytes(),
            from_schema_version.as_bytes(),
            to_schema_version.as_bytes(),
            payload_sha256.as_bytes(),
        ])
    )
}

fn release_transition_id(
    kind: ReleaseTransitionKind,
    previous_release_id: Option<&str>,
    release_id: &str,
    revision: u64,
    manifest_sha256: &str,
) -> String {
    let revision = revision.to_be_bytes();
    let kind = match kind {
        ReleaseTransitionKind::Activate => b"activate".as_slice(),
        ReleaseTransitionKind::Rollback => b"rollback".as_slice(),
    };
    format!(
        "release-transition:{}",
        digest_fields(&[
            b"release-transition-v1",
            kind,
            previous_release_id.unwrap_or_default().as_bytes(),
            release_id.as_bytes(),
            &revision,
            manifest_sha256.as_bytes(),
        ])
    )
}

fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn sha256_release_manifest(_bytes: &[u8], release_id: &str) -> String {
    release_id
        .strip_prefix("release:")
        .map_or_else(String::new, |digest| format!("sha256:{digest}"))
}

fn digest_fields(fields: &[&[u8]]) -> String {
    let mut digest = Sha256::new();
    for field in fields {
        update_field(&mut digest, field);
    }
    format!("{:x}", digest.finalize())
}

fn row_u64(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value = row.get::<_, i64>(index)?;
    u64::try_from(value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Integer, Box::new(error))
    })
}

fn sqlite_integer(value: u64, code: Code, operation: Location) -> RuntimeStateResult<i64> {
    i64::try_from(value).map_err(|_| fatal(code, operation))
}

fn update_field(digest: &mut Sha256, field: &[u8]) {
    digest.update((field.len() as u64).to_be_bytes());
    digest.update(field);
}

fn request(code: Code, operation: Location) -> RuntimeStateError {
    RuntimeStateError::request(code, operation)
}

fn fatal(code: Code, operation: Location) -> RuntimeStateError {
    RuntimeStateError::fatal(code, operation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::ReleaseResourceVersion;
    use std::sync::{Arc, Barrier};
    use std::thread;
    use tempfile::TempDir;

    fn release(
        root: &Path,
        version: &str,
        marker: char,
    ) -> (RuntimeReleaseSet, ReleaseArtifactSources) {
        let source_root = root.join(format!("release-source-{version}-{marker}"));
        fs::create_dir(&source_root).expect("release source root");
        let runtime = source_root.join("runtime.bin");
        let ui = source_root.join("ui.bin");
        let resource = source_root.join("resource.bin");
        let runtime_bytes = format!("runtime:{version}:{marker}");
        let ui_bytes = format!("ui:{version}:{marker}");
        let resource_bytes = format!("resource:{version}:{marker}");
        fs::write(&runtime, runtime_bytes.as_bytes()).expect("runtime artifact");
        fs::write(&ui, ui_bytes.as_bytes()).expect("UI artifact");
        fs::write(&resource, resource_bytes.as_bytes()).expect("resource artifact");
        let manifest = RuntimeReleaseSet::new(
            version,
            sha256(runtime_bytes.as_bytes()),
            version,
            sha256(ui_bytes.as_bytes()),
            vec![
                ReleaseResourceVersion::new(
                    "project-a",
                    version,
                    sha256(resource_bytes.as_bytes()),
                )
                .expect("resource"),
            ],
        )
        .expect("release");
        let sources = ReleaseArtifactSources::new(
            runtime,
            ui,
            BTreeMap::from([("project-a".to_owned(), resource)]),
        );
        (manifest, sources)
    }

    #[test]
    fn document_envelopes_detect_out_of_band_payload_changes() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let first = store
            .write_json_document("policy.active", "pointer.v1", br#"{"value":1}"#, None)
            .expect("first document");
        let second = store
            .write_json_document(
                "policy.active",
                "pointer.v1",
                br#"{"value":2}"#,
                Some(first.payload_sha256()),
            )
            .expect("second document");
        assert_eq!(second.revision(), 2);
        drop(store);

        let connection = Connection::open(root.path().join(RUNTIME_STATE_DATABASE_FILE))
            .expect("tamper connection");
        connection
            .execute(
                "UPDATE state_documents SET payload = ?1 WHERE state_key = 'policy.active'",
                [br#"{"value":9}"#.as_slice()],
            )
            .expect("tamper state");
        drop(connection);
        let error = RuntimeStateStore::open(root.path(), b"0123456789abcdef")
            .err()
            .expect("tamper must fail");
        assert_eq!(error.code(), "state_document_integrity_mismatch");
        assert!(error.is_fatal());
    }

    #[test]
    fn projection_entries_are_latest_by_identity_and_tamper_evident() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        for (namespace, code) in [
            (
                APPROVAL_PROJECTION_NAMESPACE,
                "approval_projection_owner_required",
            ),
            (FACT_TOMBSTONE_NAMESPACE, "fact_projection_owner_required"),
        ] {
            assert_eq!(
                store
                    .write_projection_entry(namespace, "approval-a", 7, br#"{"state":"approved"}"#)
                    .expect_err("projection requires its verified fact owner")
                    .code(),
                code,
            );
        }
        let first = store
            .write_projection_entry(
                "fixture.latest.v1",
                "approval-a",
                7,
                br#"{"state":"approved"}"#,
            )
            .expect("first projection");
        assert_eq!(first.ledger_sequence(), 7);
        assert_eq!(
            store
                .read_projection_entry("fixture.latest.v1", "approval-a")
                .expect("read projection")
                .expect("projection")
                .payload(),
            br#"{"state":"approved"}"#
        );

        let older = store
            .write_projection_entry(
                "fixture.latest.v1",
                "approval-a",
                6,
                br#"{"state":"rejected"}"#,
            )
            .expect("older replay");
        assert_eq!(older, first);
        assert_eq!(
            store
                .write_projection_entry(
                    "fixture.latest.v1",
                    "approval-a",
                    7,
                    br#"{"state":"rejected"}"#,
                )
                .expect_err("same sequence conflict")
                .code(),
            "projection_entry_sequence_conflict"
        );
        drop(store);

        let connection = Connection::open(root.path().join(RUNTIME_STATE_DATABASE_FILE))
            .expect("tamper connection");
        connection
            .execute(
                "UPDATE projection_entries SET payload = ?1
                 WHERE namespace = 'fixture.latest.v1' AND entry_key = 'approval-a'",
                [br#"{"state":"revoked"}"#.as_slice()],
            )
            .expect("tamper projection");
        drop(connection);
        let error = RuntimeStateStore::open(root.path(), b"0123456789abcdef")
            .err()
            .expect("tamper must fail");
        assert_eq!(error.code(), "projection_entry_integrity_mismatch");
        assert!(error.is_fatal());
    }

    #[test]
    fn legacy_migration_is_idempotent_and_conflicts_fail_loudly() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let legacy = store
            .write_json_document("policy.active", "pointer-json.v1", br#"{"value":1}"#, None)
            .expect("legacy document");
        let first = store
            .migrate_legacy_json_document(
                "policy.active",
                "pointer-json.v1",
                "pointer.v1",
                br#"{"value":1}"#,
            )
            .expect("migration");
        let replay = store
            .migrate_legacy_json_document(
                "policy.active",
                "pointer-json.v1",
                "pointer.v1",
                br#"{"value":1}"#,
            )
            .expect("migration replay");
        assert_eq!(first, replay);
        assert_eq!(store.migrations().expect("migrations"), vec![first]);
        let migrated = store
            .read_json_document("policy.active")
            .expect("read migrated document")
            .expect("migrated document");
        assert_eq!(migrated.schema_version(), "pointer.v1");
        assert_eq!(migrated.revision(), 2);
        assert_eq!(migrated.payload_sha256(), legacy.payload_sha256());
        assert_eq!(
            store
                .migrate_legacy_json_document(
                    "policy.active",
                    "pointer-json.v1",
                    "pointer.v1",
                    br#"{"value":2}"#,
                )
                .expect_err("migration conflict")
                .code(),
            "state_migration_content_conflict"
        );
        assert_eq!(
            store
                .migrate_legacy_json_document(
                    "policy.active",
                    "pointer.v1",
                    "pointer.v1",
                    br#"{"value":1}"#,
                )
                .expect_err("unchanged schema")
                .code(),
            "state_migration_schema_unchanged"
        );
    }

    #[test]
    fn document_identity_includes_schema_version() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let first = store
            .write_json_document("policy.active", "pointer.v1", br#"{"value":1}"#, None)
            .expect("first document");
        let second = store
            .write_json_document(
                "policy.active",
                "pointer.v2",
                br#"{"value":1}"#,
                Some(first.payload_sha256()),
            )
            .expect("schema-only revision");
        assert_eq!(second.revision(), 2);
        assert_eq!(second.schema_version(), "pointer.v2");
        assert_eq!(second.payload_sha256(), first.payload_sha256());
    }

    #[test]
    fn migration_rejects_unexpected_current_schema() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        store
            .write_json_document(
                "policy.active",
                "pointer.unexpected",
                br#"{"value":1}"#,
                None,
            )
            .expect("unexpected document");
        let error = store
            .migrate_legacy_json_document(
                "policy.active",
                "pointer-json.v1",
                "pointer.v1",
                br#"{"value":1}"#,
            )
            .expect_err("unexpected schema must fail");
        assert_eq!(error.code(), "state_migration_schema_conflict");
        assert!(error.is_fatal());
    }

    #[test]
    fn migration_rejects_target_schema_without_matching_record() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        store
            .write_json_document("policy.active", "pointer.v1", br#"{"value":1}"#, None)
            .expect("target document");
        let error = store
            .migrate_legacy_json_document(
                "policy.active",
                "pointer-json.v1",
                "pointer.v1",
                br#"{"value":1}"#,
            )
            .expect_err("missing migration record must fail");
        assert_eq!(error.code(), "state_migration_record_missing");
        assert!(error.is_fatal());
    }

    #[test]
    fn release_generations_switch_atomically_and_rollback_only_to_history() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let (first, first_sources) = release(root.path(), "1.0.0", 'a');
        let (second, second_sources) = release(root.path(), "2.0.0", 'b');
        let (never_active, never_active_sources) = release(root.path(), "3.0.0", 'c');
        for (manifest, sources) in [
            (first.clone(), first_sources),
            (second.clone(), second_sources),
            (never_active.clone(), never_active_sources),
        ] {
            assert!(
                store
                    .stage_release(manifest, &sources)
                    .expect("stage")
                    .created()
            );
        }
        let activate_first = store
            .preview_release_transition(ReleaseTransitionKind::Activate, first.release_id())
            .expect("preview first");
        store
            .commit_release_transition(&activate_first)
            .expect("activate first");
        let activate_second = store
            .preview_release_transition(ReleaseTransitionKind::Activate, second.release_id())
            .expect("preview second");
        store
            .commit_release_transition(&activate_second)
            .expect("activate second");
        assert_eq!(
            store
                .preview_release_transition(
                    ReleaseTransitionKind::Rollback,
                    never_active.release_id(),
                )
                .expect_err("never-active rollback")
                .code(),
            "release_rollback_target_not_active_history"
        );
        let rollback = store
            .preview_release_transition(ReleaseTransitionKind::Rollback, first.release_id())
            .expect("rollback preview");
        let active = store
            .commit_release_transition(&rollback)
            .expect("rollback");
        assert_eq!(active.manifest(), &first);
        assert_eq!(active.previous_release_id(), Some(second.release_id()));
        assert_eq!(store.release_transitions().expect("transitions").len(), 3);
    }

    #[test]
    fn release_staging_requires_complete_matching_artifacts() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let (manifest, sources) = release(root.path(), "1.0.0", 'a');
        fs::remove_file(sources.ui()).expect("remove UI source");
        let error = store
            .stage_release(manifest.clone(), &sources)
            .expect_err("missing source must fail");
        assert_eq!(error.code(), "release_artifact_source_invalid");
        assert!(error.is_fatal());
        assert!(store.release_generations().expect("generations").is_empty());

        fs::write(sources.ui(), b"tampered UI").expect("tampered UI source");
        let error = store
            .stage_release(manifest, &sources)
            .expect_err("hash mismatch must fail");
        assert_eq!(error.code(), "release_artifact_hash_mismatch");
        assert!(error.is_fatal());
        assert!(store.release_generations().expect("generations").is_empty());
    }

    #[test]
    fn release_identity_changes_when_same_version_has_different_bytes() {
        let root = TempDir::new().expect("tempdir");
        let (first, _) = release(root.path(), "1.0.0", 'a');
        let (second, _) = release(root.path(), "1.0.0", 'b');
        assert_eq!(first.runtime_version(), second.runtime_version());
        assert_eq!(first.ui_version(), second.ui_version());
        assert_ne!(first.release_id(), second.release_id());
    }

    #[test]
    fn active_release_resolves_only_verified_content_addressed_artifacts() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let (manifest, sources) = release(root.path(), "1.0.0", 'a');
        store
            .stage_release(manifest.clone(), &sources)
            .expect("stage release");
        let preview = store
            .preview_release_transition(ReleaseTransitionKind::Activate, manifest.release_id())
            .expect("preview activation");
        store
            .commit_release_transition(&preview)
            .expect("activate release");

        let runtime = store
            .resolve_active_release_artifact(&ReleaseArtifactKey::Runtime)
            .expect("resolve runtime artifact");
        assert_eq!(runtime.release_id(), manifest.release_id());
        assert_eq!(runtime.content_sha256(), manifest.runtime_content_sha256());
        assert_eq!(
            fs::read(runtime.path()).expect("runtime bytes"),
            b"runtime:1.0.0:a"
        );

        fs::write(runtime.path(), b"tampered runtime").expect("tamper runtime blob");
        let error = store
            .active_release()
            .expect_err("tampered active artifact must fail");
        assert_eq!(error.code(), "release_artifact_hash_mismatch");
        assert!(error.is_fatal());
    }

    #[test]
    fn release_activation_rejects_missing_staged_artifact() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let (manifest, sources) = release(root.path(), "1.0.0", 'a');
        store
            .stage_release(manifest.clone(), &sources)
            .expect("stage release");
        let runtime = store
            .release_blob_path(
                manifest.runtime_content_sha256(),
                StateLocation::ResolveReleaseArtifact.location(),
            )
            .expect("runtime blob path");
        fs::remove_file(runtime).expect("remove runtime blob");
        let error = store
            .preview_release_transition(ReleaseTransitionKind::Activate, manifest.release_id())
            .expect_err("missing artifact must fail");
        assert_eq!(error.code(), "release_artifact_unavailable");
        assert!(error.is_fatal());
    }

    #[test]
    fn stale_transition_preview_cannot_replace_a_new_pointer() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let (first, first_sources) = release(root.path(), "1.0.0", 'a');
        let (second, second_sources) = release(root.path(), "2.0.0", 'b');
        store
            .stage_release(first.clone(), &first_sources)
            .expect("stage first");
        store
            .stage_release(second.clone(), &second_sources)
            .expect("stage second");
        let stale = store
            .preview_release_transition(ReleaseTransitionKind::Activate, first.release_id())
            .expect("stale preview");
        let winner = store
            .preview_release_transition(ReleaseTransitionKind::Activate, second.release_id())
            .expect("winner preview");
        store
            .commit_release_transition(&winner)
            .expect("winner commit");
        assert_eq!(
            store
                .commit_release_transition(&stale)
                .expect_err("stale preview")
                .code(),
            "release_pointer_changed"
        );
    }

    #[test]
    fn persisted_integrity_key_survives_bootstrap_seed_rotation_and_missing_key_is_fatal() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        store
            .write_json_document("policy.active", "pointer.v1", br#"{"value":1}"#, None)
            .expect("state document");
        drop(store);

        let reopened = RuntimeStateStore::open(root.path(), b"fedcba9876543210")
            .expect("reopen with rotated seed");
        assert!(
            reopened
                .read_json_document("policy.active")
                .expect("read document")
                .is_some()
        );
        drop(reopened);
        fs::remove_file(root.path().join(RUNTIME_STATE_INTEGRITY_KEY_FILE))
            .expect("remove integrity key");
        let error = RuntimeStateStore::open(root.path(), b"fedcba9876543210")
            .err()
            .expect("missing key must fail");
        assert_eq!(error.code(), "state_integrity_key_missing");
        assert!(error.is_fatal());
    }

    #[test]
    fn release_pointer_transaction_rolls_back_at_each_sqlite_write_boundary() {
        for (table, expected_code) in [
            (
                "release_pointer_history",
                "release_pointer_history_write_failed",
            ),
            ("release_pointer", "release_pointer_write_failed"),
            ("release_transitions", "release_transition_write_failed"),
        ] {
            let root = TempDir::new().expect("tempdir");
            let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
            let (first, first_sources) = release(root.path(), "1.0.0", 'a');
            let (second, second_sources) = release(root.path(), "2.0.0", 'b');
            store
                .stage_release(first.clone(), &first_sources)
                .expect("stage first");
            store
                .stage_release(second.clone(), &second_sources)
                .expect("stage second");
            let first_preview = store
                .preview_release_transition(ReleaseTransitionKind::Activate, first.release_id())
                .expect("first preview");
            store
                .commit_release_transition(&first_preview)
                .expect("first activation");
            let second_preview = store
                .preview_release_transition(ReleaseTransitionKind::Activate, second.release_id())
                .expect("second preview");
            {
                let connection = store
                    .connection(StateLocation::CommitReleaseTransition.location())
                    .expect("connection");
                connection
                    .execute_batch(&format!(
                        "CREATE TEMP TRIGGER fail_release_write BEFORE INSERT ON {table} \
                         BEGIN SELECT RAISE(ABORT, 'injected'); END;"
                    ))
                    .expect("fault trigger");
            }
            let error = store
                .commit_release_transition(&second_preview)
                .expect_err("injected transition failure");
            assert_eq!(error.code(), expected_code);
            assert!(error.is_fatal());
            assert_eq!(
                store
                    .active_release()
                    .expect("active release")
                    .expect("active generation")
                    .manifest(),
                &first
            );
            assert_eq!(store.release_transitions().expect("transitions").len(), 1);
        }
    }

    #[test]
    fn committed_release_transition_replay_is_idempotent() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        let (manifest, sources) = release(root.path(), "1.0.0", 'a');
        store
            .stage_release(manifest.clone(), &sources)
            .expect("stage release");
        let preview = store
            .preview_release_transition(ReleaseTransitionKind::Activate, manifest.release_id())
            .expect("preview");
        let first = store
            .commit_release_transition(&preview)
            .expect("first commit");
        let replay = store
            .commit_release_transition(&preview)
            .expect("replay commit");
        assert_eq!(first, replay);
        assert_eq!(store.release_transitions().expect("transitions").len(), 1);
    }

    #[test]
    fn concurrent_release_switches_commit_exactly_one_pointer_revision() {
        let root = TempDir::new().expect("tempdir");
        let store =
            Arc::new(RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store"));
        let (first, first_sources) = release(root.path(), "1.0.0", 'a');
        let (second, second_sources) = release(root.path(), "2.0.0", 'b');
        store
            .stage_release(first.clone(), &first_sources)
            .expect("stage first");
        store
            .stage_release(second.clone(), &second_sources)
            .expect("stage second");
        let first_preview = store
            .preview_release_transition(ReleaseTransitionKind::Activate, first.release_id())
            .expect("first preview");
        let second_preview = store
            .preview_release_transition(ReleaseTransitionKind::Activate, second.release_id())
            .expect("second preview");
        let barrier = Arc::new(Barrier::new(3));
        let handles = [first_preview, second_preview]
            .into_iter()
            .map(|preview| {
                let store = Arc::clone(&store);
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    barrier.wait();
                    store.commit_release_transition(&preview)
                })
            })
            .collect::<Vec<_>>();
        barrier.wait();
        let results = handles
            .into_iter()
            .map(|handle| handle.join().expect("release writer"))
            .collect::<Vec<_>>();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter_map(|result| result.as_ref().err())
                .map(RuntimeStateError::code)
                .collect::<Vec<_>>(),
            vec!["release_pointer_changed"]
        );
        assert_eq!(store.release_transitions().expect("transitions").len(), 1);
        assert_eq!(
            store
                .active_release()
                .expect("active release")
                .expect("active generation")
                .revision(),
            1
        );
    }

    #[test]
    fn state_document_rollback_creates_a_new_monotonic_revision() {
        let root = TempDir::new().expect("tempdir");
        let store = RuntimeStateStore::open(root.path(), b"0123456789abcdef").expect("store");
        // Workflow #109 CATALOG-ATOMIC-STATE-v1: specification criterion.
        assert_eq!(
            store
                .write_json_document(
                    CATALOG_ACTIVE_STATE_KEY,
                    "pointer.v1",
                    br#"{"value":1}"#,
                    None
                )
                .expect_err("catalog writes require the catalog owner")
                .code(),
            "catalog_state_owner_required"
        );
        assert_eq!(
            store
                .migrate_legacy_json_document(
                    CATALOG_ACTIVE_STATE_KEY,
                    "old.v1",
                    "pointer.v1",
                    br#"{"value":1}"#
                )
                .expect_err("catalog migration requires the catalog owner")
                .code(),
            "catalog_state_owner_required"
        );
        assert_eq!(
            store
                .rollback_json_document(CATALOG_ACTIVE_STATE_KEY, 1, "unused")
                .expect_err("catalog rollback requires the catalog owner")
                .code(),
            "catalog_state_owner_required"
        );
        let first = store
            .write_json_document("policy.active", "pointer.v1", br#"{"value":1}"#, None)
            .expect("first");
        let second = store
            .write_json_document(
                "policy.active",
                "pointer.v1",
                br#"{"value":2}"#,
                Some(first.payload_sha256()),
            )
            .expect("second");
        let third = store
            .write_json_document(
                "policy.active",
                "pointer.v2",
                br#"{"value":3}"#,
                Some(second.payload_sha256()),
            )
            .expect("third");
        let rollback = store
            .rollback_json_document("policy.active", 1, third.payload_sha256())
            .expect("rollback");
        assert_eq!(rollback.revision(), 4);
        assert_eq!(rollback.schema_version(), "pointer.v1");
        assert_eq!(rollback.payload(), first.payload());
        assert_eq!(
            rollback.previous_payload_sha256(),
            Some(third.payload_sha256())
        );
        drop(store);
        let reopened =
            RuntimeStateStore::open(root.path(), b"rotated-bootstrap-seed").expect("reopen store");
        assert_eq!(
            reopened
                .read_json_document("policy.active")
                .expect("read state")
                .expect("active state"),
            rollback
        );
    }

    // Workflow #381 R4b gate: the release baseline's whole-chain check reads its own snapshot on
    // a separate connection, so a Ledger writer append completes while that check's read
    // transaction is still open (the hook runs inside it; no wall clock).
    #[test]
    fn release_baseline_check_never_blocks_a_ledger_append() {
        use actingcommand_contract::{
            AuditInput, CommandPayloadDraft, DiagnosticCode, EffectDisposition, EventAction,
            EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity, EventSource,
            IdentifierIssuer, OriginModule,
        };
        let root = TempDir::new().expect("tempdir");
        let database = Arc::new(
            RuntimeStateStore::open_database(root.path(), b"release-snapshot-spec")
                .expect("runtime database"),
        );
        let limits = actingcommand_runtime_database::MaintenanceLimits::default();
        let maintenance = actingcommand_ledger::LedgerMaintenance::acquire(
            root.path(),
            true,
            limits,
            limits.deadline().expect("maintenance deadline"),
        )
        .expect("empty Ledger maintenance");
        maintenance
            .initialize_empty(&database)
            .expect("empty Ledger");
        let ledger = Arc::new(
            maintenance
                .open_writer(Arc::clone(&database), "release-snapshot-spec".to_owned())
                .expect("Ledger writer"),
        );
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let fingerprinter =
            actingcommand_ledger::Sha256SecretFingerprinter::new(b"release-snapshot-spec")
                .expect("fingerprinter");
        let draft = |timestamp_unix_ms: u64| {
            EventDraft::new(
                ids.mint_event_id().expect("event id"),
                timestamp_unix_ms,
                EventSeverity::Error,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                ),
                EventLinksDraft::default(),
                CommandPayloadDraft::rejected(
                    EventAction::RuntimeStart,
                    DiagnosticCode::CommandRejected,
                    EffectDisposition::NotPerformed,
                    AuditInput::new(),
                )
                .into(),
            )
            .sanitize(&fingerprinter)
            .expect("sanitized draft")
        };
        ledger.append(draft(1)).expect("first Ledger event");
        let during_check = draft(2);
        let appended = Arc::new(std::sync::Mutex::new(None));
        let hook_ledger = Arc::clone(&ledger);
        let hook_appended = Arc::clone(&appended);
        release::BASELINE_SNAPSHOT_HOOK.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                *hook_appended.lock().expect("append result") = Some(
                    hook_ledger
                        .append(during_check)
                        .map(|event| event.sequence()),
                );
            }));
        });
        let store =
            Arc::new(RuntimeStateStore::from_database(Arc::clone(&database)).expect("state store"));
        store
            .prepare_release_boundary(None)
            .expect("release boundary check");
        let appended = appended
            .lock()
            .expect("append result")
            .take()
            .expect("the hook ran inside the check's read transaction");
        assert_eq!(
            appended.expect("the append completed while the check was open"),
            2
        );
    }

    // Workflow #381 L1 (ledger gate 39): the release baseline's whole-chain check reads one fixed
    // snapshot. An append that commits in the middle of the scan, after the head is read and
    // before the first row page, is not seen: the check still succeeds with head 1.
    #[test]
    fn release_baseline_check_reads_one_snapshot_while_an_append_lands_mid_scan() {
        use actingcommand_contract::{
            AuditInput, CommandPayloadDraft, DiagnosticCode, EffectDisposition, EventAction,
            EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity, EventSource,
            IdentifierIssuer, OriginModule,
        };
        let root = TempDir::new().expect("tempdir");
        let database = Arc::new(
            RuntimeStateStore::open_database(root.path(), b"release-mid-scan-spec")
                .expect("runtime database"),
        );
        let limits = actingcommand_runtime_database::MaintenanceLimits::default();
        let maintenance = actingcommand_ledger::LedgerMaintenance::acquire(
            root.path(),
            true,
            limits,
            limits.deadline().expect("maintenance deadline"),
        )
        .expect("empty Ledger maintenance");
        maintenance
            .initialize_empty(&database)
            .expect("empty Ledger");
        let ledger = Arc::new(
            maintenance
                .open_writer(Arc::clone(&database), "release-mid-scan-spec".to_owned())
                .expect("Ledger writer"),
        );
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let fingerprinter =
            actingcommand_ledger::Sha256SecretFingerprinter::new(b"release-mid-scan-spec")
                .expect("fingerprinter");
        let draft = |timestamp_unix_ms: u64| {
            EventDraft::new(
                ids.mint_event_id().expect("event id"),
                timestamp_unix_ms,
                EventSeverity::Error,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                ),
                EventLinksDraft::default(),
                CommandPayloadDraft::rejected(
                    EventAction::RuntimeStart,
                    DiagnosticCode::CommandRejected,
                    EffectDisposition::NotPerformed,
                    AuditInput::new(),
                )
                .into(),
            )
            .sanitize(&fingerprinter)
            .expect("sanitized draft")
        };
        ledger.append(draft(1)).expect("first Ledger event");
        let mid_scan = draft(2);
        let appended = Arc::new(std::sync::Mutex::new(None));
        let hook_ledger = Arc::clone(&ledger);
        let hook_appended = Arc::clone(&appended);
        let store =
            Arc::new(RuntimeStateStore::from_database(Arc::clone(&database)).expect("state store"));
        actingcommand_ledger::after_release_baseline_head_for_test(Box::new(move || {
            *hook_appended.lock().expect("append result") =
                Some(hook_ledger.append(mid_scan).map(|event| event.sequence()));
        }));
        store
            .prepare_release_boundary(None)
            .expect("the check sees head 1 only and succeeds");
        let appended = appended
            .lock()
            .expect("append result")
            .take()
            .expect("the hook ran in the middle of the scan");
        assert_eq!(appended.expect("the append committed during the scan"), 2);
    }
}
