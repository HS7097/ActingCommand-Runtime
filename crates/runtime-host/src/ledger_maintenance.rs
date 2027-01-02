// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::HostCode;
use crate::codes::HostLocation;
use crate::events::RuntimeEvents;
use crate::owner::{OwnerGuard, OwnerStartup};
use crate::{RuntimeClock, RuntimeHostError};
use actingcommand_artifact_store::{ArtifactStore, ArtifactStoreError};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::{CauseRelation, Code, IoOp, Location, Outcome};
use actingcommand_contract::{
    AuditInput, EventActor, EventSeverity, EventSource, LedgerPayloadDraft, OriginModule,
    ProjectedArtifactReference,
};
use actingcommand_ledger::{
    GlobalLedgerError, LedgerMaintenance, LedgerSourceIdentity, LedgerStorageStatus,
};
use actingcommand_runtime_database::{
    DatabaseBackup, DatabaseCode, MaintenanceLimits, RuntimeDatabase, RuntimeDatabaseError,
    list_material, require_disjoint,
};
use actingcommand_runtime_state::{RuntimeStateError, RuntimeStateStore};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

mod archive;
#[cfg(test)]
pub(crate) use archive::assert_round_trip_contract;
pub(crate) mod reclaim;
pub(crate) mod structure;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LedgerMaintenanceOperation {
    DryRun,
    Import,
    Verify,
    Backup,
    Restore,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerMaintenanceRequest {
    pub operation: LedgerMaintenanceOperation,
    pub backup: Option<PathBuf>,
    pub target: Option<PathBuf>,
    pub artifact_root: Option<PathBuf>,
    #[serde(default)]
    pub limits: MaintenanceLimits,
    /// #422 LN-7c V (`--frame-query`): after the complete read of a formal root, also check the
    /// frame cleaner's statements against the full view; it implies `full`. Another operation, or
    /// a root that is not formal, refuses it (`maintenance_arguments_invalid`). Off, `verify` runs
    /// no retention index, no statement and no count.
    #[serde(default)]
    pub frame_query: bool,
    /// #422 LN-VERIFY (`--full`, since 0.12.36): `verify` of a formal root is the complete read
    /// of every record, with the whole-file check. Off (and without `frame_query`) it is the
    /// bounded check, what the start's open does to authenticate the ledger
    /// (`verified-sqlite-bounded`). Another operation refuses it
    /// (`maintenance_arguments_invalid`); a root that is not formal has one read either way.
    #[serde(default)]
    pub full: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LedgerMaintenanceReceipt {
    pub schema_version: &'static str,
    pub status: &'static str,
    pub ledger: LedgerStorageStatus,
    pub backup_id: Option<String>,
    pub warnings: Vec<actingcommand_runtime_database::MaintenanceWarning>,
    pub activated: bool,
    /// Workflow #375 R5a: what `restore` did with the referenced artifact material. It is
    /// never serialized, so the receipt schema is unchanged; actingd prints it on stderr.
    #[serde(skip)]
    pub restored_material: Option<LedgerMaintenanceRestoredMaterial>,
    /// #422 LN-7c V: what `verify --frame-query` of a formal root compared of the frame cleaner's
    /// statements and the full view; `None` without the flag. Never serialized; actingd prints it
    /// on stderr.
    #[serde(skip)]
    pub frame_query: Option<actingcommand_ledger::FrameQueryCheck>,
}

/// #285 D2a: capacity measurements only, without the storage identity in a verify receipt.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerUsageReceipt {
    pub status: &'static str,
    pub activated: bool,
    pub database: actingcommand_runtime_database::DatabaseUsage,
    pub ledger: actingcommand_ledger::LedgerUsage,
}

/// #285 D2c: no storage identity, record material or archive leaves the held pass.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerArchivePlanReceipt {
    pub status: &'static str,
    pub after: u64,
    pub through: u64,
    pub head_sequence: u64,
    pub chain_anchor: &'static str,
    pub record_count: u64,
    pub raw_bytes: u64,
    pub framed_bytes: u64,
    pub archive_bytes: u64,
    pub round_trip_verified: bool,
    pub whole_ledger_verified: bool,
    pub backup_created: bool,
    pub activated: bool,
}

/// Workflow #375 R5a: the distinct referenced artifacts of a `restore`: copied as verified
/// copies, skipped because their eviction is recorded, or skipped because their file is
/// absent from the artifact root.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LedgerMaintenanceRestoredMaterial {
    pub copied: u64,
    pub evicted: u64,
    pub absent: u64,
}

/// A failed ledger-maintenance pass (Workflow #378 A6a, model section 7.4): its outcome, the
/// failure's code with its operation and values, each cleanup failure as a `cleanup` link and
/// each maintenance warning as a `note` link, and its developer text.
#[derive(Debug, Clone)]
pub struct LedgerMaintenanceFailure {
    outcome: Outcome,
    /// The English rendering of the failure and of each cleanup failure, for the developer line
    /// only; never an interface member.
    cause: String,
    /// What `verify --structure` found wrong.
    structure: Option<Box<actingcommand_runtime_database::StructureDamage>>,
    /// Workflow #285 R5: of a refused `reclaim-undo` the first records that may not be lost.
    records: Vec<actingcommand_ledger::LedgerReclaimLoss>,
}

impl LedgerMaintenanceFailure {
    fn new(outcome: Outcome, cause: String) -> Self {
        Self {
            outcome,
            cause,
            structure: None,
            records: Vec::new(),
        }
    }

    /// The failure's outcome (Workflow #378 A6a): what actingd's ledger-maintenance report
    /// carries.
    pub const fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// What `verify --structure` found wrong with the file; `None` for every other failure.
    pub fn structure_damage(&self) -> Option<&actingcommand_runtime_database::StructureDamage> {
        self.structure.as_deref()
    }

    /// The first records since a swap that may not be lost, where `reclaim-undo` was refused for them
    /// (Workflow #285 R5); none for every other failure.
    pub fn records_not_to_be_lost(&self) -> &[actingcommand_ledger::LedgerReclaimLoss] {
        &self.records
    }

    /// The failure with a link of `relation` (Workflow #378 A6a): a link whose outcome is fatal
    /// under a top that is not tops the failure instead, with the earlier top as its
    /// `secondary` link, so a fatal link always sits under a fatal top.
    fn linked(mut self, relation: CauseRelation, link: Outcome) -> Self {
        self.outcome = self.outcome.joined(relation, link);
        self
    }

    // An installation refusal can name a path or an identity. Keep codes and cleanup links
    // on both the receipt and the developer line, never those values.
    fn codes_only(self) -> Self {
        let outcome = self.outcome.codes_only();
        let cause = outcome.to_string();
        Self::new(outcome, cause)
    }
}

impl std::fmt::Display for LedgerMaintenanceFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.cause)
    }
}
impl std::error::Error for LedgerMaintenanceFailure {}
type Result<T> = std::result::Result<T, LedgerMaintenanceFailure>;

impl From<RuntimeHostError> for LedgerMaintenanceFailure {
    fn from(error: RuntimeHostError) -> Self {
        Self::new(error.daemon_outcome(), error.complete_message())
    }
}
impl From<GlobalLedgerError> for LedgerMaintenanceFailure {
    fn from(error: GlobalLedgerError) -> Self {
        // The ledger relays its code and operation as spellings (the A2b/A2c follow-up); its
        // detail is developer text. #422 LN-7c V: the values it attached are the outcome's.
        let mut relayed = RuntimeHostError::relayed_request(
            error.code(),
            error.operation(),
            actingcommand_contract::RuntimeErrorCode::InvalidRequest,
        );
        if let Some(outcome) = error.outcome_values() {
            relayed = relayed.with_outcome_values(|_| outcome.clone());
        }
        Self::new(
            relayed.daemon_outcome(),
            format!(
                "{error}; {}",
                error.detail().unwrap_or("no_additional_detail")
            ),
        )
    }
}
impl From<RuntimeDatabaseError> for LedgerMaintenanceFailure {
    fn from(error: RuntimeDatabaseError) -> Self {
        // #285 S2: with the values it attached (the sizes of a refused read of the whole file).
        let outcome = error
            .outcome_values()
            .cloned()
            .unwrap_or_else(|| Outcome::new(error.code()).operation(error.operation()));
        let failure = Self::new(outcome, error.to_string());
        error.warnings().iter().fold(failure, |failure, warning| {
            failure.linked(CauseRelation::Note, warning.outcome.clone())
        })
    }
}
impl From<RuntimeStateError> for LedgerMaintenanceFailure {
    fn from(error: RuntimeStateError) -> Self {
        let cause = error.to_string();
        Self::new(RuntimeHostError::state(&error).daemon_outcome(), cause)
    }
}
impl From<ArtifactStoreError> for LedgerMaintenanceFailure {
    fn from(error: ArtifactStoreError) -> Self {
        let cause = error.to_string();
        Self::new(RuntimeHostError::artifact(error).daemon_outcome(), cause)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupBinding {
    ledger: LedgerStorageStatus,
    state_sha256: String,
    source: Option<LedgerSourceIdentity>,
    artifacts: Vec<ProjectedArtifactReference>,
    #[serde(default)]
    artifact_evictions: Vec<actingcommand_contract::ArtifactEvictionProof>,
    #[serde(default)]
    artifact_material_included: bool,
}

/// What `verify` of a formal root reads with, as `RuntimeHost::maintain_ledger` gives it.
pub(crate) struct VerifyReads {
    /// #422 LN-7c V: what it runs the frame cleaner's statements with; given for `verify` with
    /// `frame_query` only.
    pub(crate) frame_query: Option<actingcommand_ledger::FrameQueryCheckSettings>,
    /// #422 LN-VERIFY: the newest records it authenticates
    /// (`ledger_observer.open_verify_tail_records`); given for `verify` without `full` and without
    /// `frame_query` only.
    pub(crate) bounded_tail: Option<usize>,
    /// #285 S2: the longest database files, in bytes together, that `full` and `frame_query` read.
    pub(crate) full_limit_bytes: u64,
}

/// `installation_root`: see [`hold`].
pub(crate) fn run(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    mut request: LedgerMaintenanceRequest,
    verify: VerifyReads,
) -> Result<LedgerMaintenanceReceipt> {
    let VerifyReads {
        frame_query,
        bounded_tail,
        full_limit_bytes,
    } = verify;
    validate_request(&request)?;
    for path in [&mut request.backup, &mut request.target]
        .into_iter()
        .flatten()
    {
        *path = actingcommand_runtime_database::resolve_maintenance_destination(path)?;
    }
    hold(
        root,
        installation_root,
        salt,
        clock,
        request.limits,
        |events, maintenance, deadline| match verify_bounded(
            root,
            maintenance,
            &request,
            bounded_tail,
        ) {
            Ok(Some(receipt)) => Ok(receipt),
            Ok(None) => {
                admit_full_verify(root, maintenance, &request, full_limit_bytes)?;
                run_locked(root, events, maintenance, &request, deadline, frame_query)
            }
            Err(error) => Err(error),
        },
    )
}

pub(crate) fn usage(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
) -> Result<LedgerUsageReceipt> {
    hold(
        root,
        installation_root,
        salt,
        clock,
        MaintenanceLimits::default(),
        |_, maintenance, _| {
            let (database, ledger) = maintenance.usage(root)?;
            Ok(LedgerUsageReceipt {
                status: "usage-sqlite",
                activated: false,
                database,
                ledger,
            })
        },
    )
    .map_err(LedgerMaintenanceFailure::codes_only)
}

pub(crate) fn archive_plan(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    after: u64,
    through: u64,
) -> Result<LedgerArchivePlanReceipt> {
    let Some(record_count) = through
        .checked_sub(after)
        .filter(|count| (1..=actingcommand_ledger::ARCHIVE_MAX_RECORDS).contains(count))
    else {
        return Err(failure(
            HostCode::MaintenanceArgumentsInvalid,
            HostLocation::ValidateLedgerMaintenance,
        ));
    };
    let limits = MaintenanceLimits::default();
    hold(
        root,
        installation_root,
        salt,
        clock,
        limits,
        |_, maintenance, deadline| {
            let segment = maintenance.archive_segment(root, after, through)?;
            if segment.head_sequence < through || segment.records.len() as u64 != record_count {
                return Err(failure(
                    HostCode::MaintenanceArchiveFailed,
                    HostLocation::VerifyLedgerArchive,
                ));
            }
            // The range is nonempty, so after + 1 exists. Keep the original deadline and both
            // guards until every record and the end of the in-memory member have been checked.
            let sizes = archive::round_trip(after + 1, &segment.records, deadline)?;
            limits.check(sizes.raw_bytes, 0, deadline)?;
            Ok(LedgerArchivePlanReceipt {
                status: "archive-plan-sqlite",
                after,
                through,
                head_sequence: segment.head_sequence,
                chain_anchor: if after == 0 {
                    "genesis"
                } else {
                    "stored-predecessor"
                },
                record_count,
                raw_bytes: sizes.raw_bytes,
                framed_bytes: sizes.framed_bytes,
                archive_bytes: sizes.archive_bytes,
                round_trip_verified: true,
                whole_ledger_verified: false,
                backup_created: false,
                activated: false,
            })
        },
    )
    .map_err(LedgerMaintenanceFailure::codes_only)
}

/// The state root of a stopped Runtime, held for the whole of `work`: the owner, which a running
/// Runtime holds (`owner_conflict`), then the ledger's locks; both are given back whatever `work`
/// answers. `work` gets the pass's deadline, which `limits` counts from here.
/// `installation_root`: Workflow #453 S11, the installation root the pass runs from, if any.
/// Every pass takes the owner and so writes to the state root (the owner journal's open and close
/// records, `verify` without flags included): each checks the state root's installation record
/// before the owner is taken and never mints or claims.
fn hold<T>(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    limits: MaintenanceLimits,
    work: impl FnOnce(&RuntimeEvents, &LedgerMaintenance, Instant) -> Result<T>,
) -> Result<T> {
    crate::state_root_installation::check_state_root_installation(installation_root, root)
        .map_err(|error| {
            // The refusal's text (which case of a mismatch it was) on the developer line.
            let text = match error.native_detail() {
                Some(detail) => format!("{}: {detail}", error.complete_message()),
                None => error.complete_message(),
            };
            LedgerMaintenanceFailure::new(error.daemon_outcome(), text)
        })?;
    let deadline = limits.deadline()?;
    let events = RuntimeEvents::new(salt, Arc::clone(&clock))?;
    let OwnerStartup {
        guard: mut owner, ..
    } = OwnerGuard::acquire(root, events.issuer(), clock.sample()?.unix_ms)?;
    let result = (|| {
        let maintenance = LedgerMaintenance::acquire(root, false, limits, deadline)?;
        let result = work(&events, &maintenance, deadline);
        finish(result, maintenance.close().map_err(Into::into))
    })();
    let closed = clock
        .sample()
        .map_err(Into::into)
        .and_then(|sample| owner.close(sample.unix_ms).map_err(Into::into));
    finish(result, closed)
}

fn validate_request(request: &LedgerMaintenanceRequest) -> Result<()> {
    let needs_backup = request.operation != LedgerMaintenanceOperation::Verify;
    if needs_backup != request.backup.is_some()
        || (request.operation == LedgerMaintenanceOperation::Restore) != request.target.is_some()
        || request.artifact_root.is_some()
            && request.operation != LedgerMaintenanceOperation::Restore
        || (request.frame_query || request.full)
            && request.operation != LedgerMaintenanceOperation::Verify
    {
        return Err(failure(
            HostCode::MaintenanceArgumentsInvalid,
            HostLocation::ValidateLedgerMaintenance,
        ));
    }
    Ok(())
}

/// #422 LN-VERIFY: `verify` without `--full` and `--frame-query` (`tail` is given) of a formal
/// root: the bounded check, on a read-only connection without the whole-file `quick_check(1)`. It
/// classifies the root by its keyed meta row, as the start does, and reads nothing of the State
/// tables: neither their validation (`RuntimeStateStore::from_database`) nor their digest
/// (`maintenance_digest`, nine whole tables sorted by every column) authenticates the ledger,
/// and the next start validates them. `None`: not this case; a root that is not formal goes on to
/// `run_locked`'s checked open and full status read, as it always did.
fn verify_bounded(
    root: &Path,
    maintenance: &LedgerMaintenance,
    request: &LedgerMaintenanceRequest,
    tail: Option<usize>,
) -> Result<Option<LedgerMaintenanceReceipt>> {
    let Some(tail) = tail else {
        return Ok(None);
    };
    let database = RuntimeDatabase::open_existing_unchecked(root)?;
    if !maintenance.formal_ready(&database)? {
        return Ok(None);
    }
    let mut timing = actingcommand_ledger::LedgerOpenTiming::default();
    match maintenance.verify_formal_bounded(&database, tail, &mut timing) {
        Ok(ledger) => Ok(Some(receipt("verified-sqlite-bounded", ledger, None))),
        Err(error) => Err(measured_failure(
            LedgerMaintenanceFailure::from(error),
            &timing,
            request.limits,
        )),
    }
}

/// #285 S2: refuses `verify --full` (and `--frame-query`, which implies it) of a formal root before it
/// reads the file, when the database's files are longer than `limit_bytes` together
/// (`state_database_whole_read_too_large`): the whole-file check looks at no deadline, so on a large
/// ledger it read the file to its end and the pass then failed all the same, with its time over and
/// no record read. Of a file that large only the keyed meta row is read, on a connection without
/// that check, to classify the root: a meta row that does not authenticate is its own failure, and a
/// root that is not formal goes on to `run_locked`'s checked open, where `--full` says nothing.
fn admit_full_verify(
    root: &Path,
    maintenance: &LedgerMaintenance,
    request: &LedgerMaintenanceRequest,
    limit_bytes: u64,
) -> Result<()> {
    if request.operation != LedgerMaintenanceOperation::Verify
        || !(request.full || request.frame_query)
    {
        return Ok(());
    }
    let too_large = match RuntimeDatabase::admit_whole_read(root, limit_bytes) {
        Ok(()) => return Ok(()),
        Err(error) if error.code() == DatabaseCode::StateDatabaseWholeReadTooLarge.code() => error,
        Err(error) => return Err(error.into()),
    };
    if !maintenance.formal_ready(&RuntimeDatabase::open_existing_unchecked(root)?)? {
        return Ok(());
    }
    let mut refused = LedgerMaintenanceFailure::from(too_large);
    refused.cause.push_str(
        "; verify --structure checks the structure of the whole file without a time limit, and the \
         Runtime's background re-check reads the records",
    );
    Err(refused)
}

fn run_locked(
    root: &Path,
    events: &RuntimeEvents,
    maintenance: &LedgerMaintenance,
    request: &LedgerMaintenanceRequest,
    deadline: Instant,
    frame_query: Option<actingcommand_ledger::FrameQueryCheckSettings>,
) -> Result<LedgerMaintenanceReceipt> {
    // Existing-only: maintenance cannot bootstrap a missing State database or key.
    let database = Arc::new(match request.operation {
        LedgerMaintenanceOperation::Backup => RuntimeDatabase::open_existing_for_backup(
            root,
            required(&request.backup)?,
            request.limits,
            deadline,
            |database| {
                maintenance
                    .formal_ready(database)
                    .map_err(LedgerMaintenanceFailure::from)
            },
        )?,
        operation => RuntimeDatabase::open_existing(
            root,
            matches!(
                operation,
                LedgerMaintenanceOperation::Verify | LedgerMaintenanceOperation::Restore
            ),
        )?,
    });
    // #422 LN-7c V fix round 1b (Fail Loud): `--frame-query` checks a formal root only; on any
    // other root (Segment, candidate) it is refused as an argument, never ignored. The refusal
    // follows the root's classification by its keyed meta row and precedes the State digest
    // and the status read.
    if request.frame_query && !maintenance.formal_ready(&database)? {
        let mut refused = failure(
            HostCode::MaintenanceArgumentsInvalid,
            HostLocation::ValidateLedgerMaintenance,
        );
        refused.cause.push_str("; frame_query_requires_formal_root");
        return Err(refused);
    }
    let state = RuntimeStateStore::from_database(Arc::clone(&database))?;
    let state_sha256 = state.maintenance_digest(request.limits, deadline)?;
    // Workflow #375 H2: a formal root is classified by its keyed meta row, as startup does,
    // and `--full` verifies it by one complete read bounded by its authenticated head and the
    // deadline (#422 LN-VERIFY: without `--full` and `--frame-query`, `verify_bounded` answered
    // before this function).
    // Workflow #375 R5a: no maintenance pass reads, hashes or stats artifact material.
    if request.operation == LedgerMaintenanceOperation::Verify
        && maintenance.formal_ready(&database)?
    {
        return verify_formal_root(maintenance, &database, request.limits, frame_query);
    }
    // Marker lookup precedes source import and any backup decision.
    let ledger = maintenance.status(&database)?;
    if ledger == LedgerStorageStatus::Candidate {
        return Err(failure(
            HostCode::CandidateRequiresExplicitDisposition,
            HostLocation::MaintainRuntimeLedger,
        ));
    }
    match request.operation {
        LedgerMaintenanceOperation::Verify => {
            if ledger == LedgerStorageStatus::Missing {
                let source = maintenance.source()?;
                if !source.artifact_evictions().is_empty() {
                    return Err(failure(
                        HostCode::MaintenanceArtifactMaterialUnavailable,
                        HostLocation::VerifyCompleteArtifactMaterial,
                    ));
                }
            } else {
                let snapshot = maintenance.read_formal(&database)?;
                require_settled_retention(snapshot.events())?;
            }
            Ok(receipt(
                if ledger == LedgerStorageStatus::Missing {
                    "verified-segment"
                } else {
                    "verified-sqlite"
                },
                ledger,
                None,
            ))
        }
        LedgerMaintenanceOperation::Backup => {
            let binding = binding(&database, maintenance, ledger.clone(), state_sha256)?;
            let mut material = maintenance.source_files()?;
            material.extend(list_material(
                root,
                "release-blobs",
                &[],
                request.limits,
                deadline,
            )?);
            let destination = required(&request.backup)?;
            let backup = database.backup(
                destination,
                &material,
                &maintenance.locked_material()?,
                serde_json::to_value(&binding).map_err(|_| {
                    failure(
                        HostCode::BackupBindingInvalid,
                        HostLocation::EncodeBackupBinding,
                    )
                })?,
                request.limits,
                deadline,
            )?;
            verify_backup_binding(&database, destination, &backup, request.limits, deadline)?;
            Ok(receipt("backed-up", ledger, Some(&backup)))
        }
        LedgerMaintenanceOperation::DryRun | LedgerMaintenanceOperation::Import => {
            let backup_path = required(&request.backup)?;
            // A frozen backup is an explicit input, including the first import.
            let backup = database.verify_backup(backup_path, request.limits, deadline)?;
            let binding =
                verify_backup_binding(&database, backup_path, &backup, request.limits, deadline)?;
            let source = maintenance.source()?;
            if binding.ledger != LedgerStorageStatus::Missing
                || binding.source.as_ref() != Some(source.identity())
            {
                return Err(failure(
                    HostCode::MigrationBackupSourceMismatch,
                    ContractLocation::ImportSegmentLedger,
                ));
            }
            let record = source.migration_record(&backup.backup_id, &binding.state_sha256)?;
            match &ledger {
                LedgerStorageStatus::Ready {
                    migration: Some(existing),
                    ..
                } if existing.as_ref() == &record => {
                    return Ok(receipt("already-imported", ledger, Some(&backup)));
                }
                LedgerStorageStatus::Missing if state_sha256 == binding.state_sha256 => {}
                _ => {
                    return Err(failure(
                        HostCode::MigrationCurrentStateConflict,
                        ContractLocation::ImportSegmentLedger,
                    ));
                }
            }
            let completion = events.sanitize(events.draft(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::GlobalLedger,
                EventActor::System,
                events.system_links()?,
                LedgerPayloadDraft::migrated(record.clone(), AuditInput::new()),
            )?)?;
            let imported = maintenance.import(
                &database,
                &source,
                &record,
                completion,
                request.operation == LedgerMaintenanceOperation::DryRun,
            )?;
            Ok(receipt(
                if request.operation == LedgerMaintenanceOperation::DryRun {
                    "dry-run"
                } else {
                    "imported"
                },
                if request.operation == LedgerMaintenanceOperation::DryRun {
                    ledger
                } else {
                    imported
                },
                Some(&backup),
            ))
        }
        LedgerMaintenanceOperation::Restore => restore(
            root,
            events,
            &database,
            maintenance,
            (ledger, state_sha256),
            request,
            deadline,
        ),
    }
}

/// Workflow #375 H2: `verify --full` of a formal root in one pass. A failure's cause also names
/// the read's phase timings (`ledger_open …`, as the startup line prints them). Workflow #375
/// R5a: the pass reads no artifact material, so its material fields are 0. #422 LN-8: the
/// start's open authenticates only the newest records; this pass stays the complete read of
/// every row, with the migrated prefix, after the whole-file check of `open_existing`. #422
/// LN-7c V: then, with `frame_query`, the frame cleaner's statements against the full view of
/// the same records (`LedgerMaintenance::verify_frame_queries`); a difference fails the pass.
fn verify_formal_root(
    maintenance: &LedgerMaintenance,
    database: &Arc<RuntimeDatabase>,
    limits: MaintenanceLimits,
    frame_query: Option<actingcommand_ledger::FrameQueryCheckSettings>,
) -> Result<LedgerMaintenanceReceipt> {
    let mut timing = actingcommand_ledger::LedgerOpenTiming::default();
    let verified = maintenance
        .verify_formal(database, &mut timing)
        .map_err(LedgerMaintenanceFailure::from)
        .and_then(|(events, ledger)| {
            require_settled_retention(&events)?;
            let checked = match frame_query {
                Some(check) => Some(maintenance.verify_frame_queries(database, &events, check)?),
                None => None,
            };
            Ok((ledger, checked))
        });
    match verified {
        Ok((ledger, checked)) => {
            let mut passed = receipt("verified-sqlite", ledger, None);
            passed.frame_query = checked;
            Ok(passed)
        }
        Err(error) => Err(measured_failure(error, &timing, limits)),
    }
}

/// Workflow #378 A6a (model section 7.4, N1): the read's phases are a failed formal `verify`'s
/// `ledger_open_measured` note link; the developer text names them as before.
fn measured_failure(
    mut error: LedgerMaintenanceFailure,
    timing: &actingcommand_ledger::LedgerOpenTiming,
    limits: MaintenanceLimits,
) -> LedgerMaintenanceFailure {
    let timeout_ms = limits.timeout_seconds.saturating_mul(1000);
    error
        .cause
        .push_str(&format!("; ledger_open {timing} deadline_ms={timeout_ms}"));
    error.linked(
        CauseRelation::Note,
        crate::host::ledger_open_outcome(HostCode::LedgerOpenMeasured, timing, timeout_ms),
    )
}

/// Workflow #375 R5a: maintenance reads no artifact material, so `verify --full` refuses only an
/// artifact retention state that the ledger itself leaves unsettled: an eviction intent without
/// its outcome (`PendingEviction`), which only the next actingd start completes. `Unrecorded`,
/// `Evicted` and `FailedEviction` pass. The detail counts the distinct pending artifacts. #422
/// LN-VERIFY: `verify` without `--full` reads no history for this: as at the start, the next
/// start completes an unsettled eviction.
fn require_settled_retention(events: &[actingcommand_ledger::PersistedEvent]) -> Result<()> {
    let pending = events
        .iter()
        .flat_map(actingcommand_ledger::PersistedEvent::artifacts)
        .filter(|artifact| {
            matches!(
                artifact.availability(),
                actingcommand_ledger::ArtifactAvailability::PendingEviction(_)
            )
        })
        .map(|artifact| *artifact.artifact_id())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    if pending > 0 {
        // Workflow #378 A6a: the distinct pending artifacts are the value `count`.
        let mut error = failure(
            HostCode::MaintenanceArtifactMaterialUnavailable,
            HostLocation::VerifyCompleteArtifactMaterial,
        );
        error.outcome = error.outcome.count(pending);
        error.cause = format!("pending_evictions={pending}");
        return Err(error);
    }
    Ok(())
}

/// Workflow #375 R5a: the binding lists every reference and eviction proof from the rows; it
/// reads no artifact material.
fn binding(
    database: &Arc<RuntimeDatabase>,
    maintenance: &LedgerMaintenance,
    ledger: LedgerStorageStatus,
    state_sha256: String,
) -> Result<BackupBinding> {
    let (source, references, artifact_evictions) = if ledger == LedgerStorageStatus::Missing {
        let source = maintenance.source()?;
        (
            Some(source.identity().clone()),
            source.artifacts(),
            source.artifact_evictions(),
        )
    } else {
        let snapshot = maintenance.read_formal(database)?;
        (
            None,
            snapshot
                .events()
                .iter()
                .flat_map(|event| {
                    event
                        .artifacts()
                        .iter()
                        .map(|reference| reference.project(true))
                })
                .collect(),
            snapshot
                .events()
                .iter()
                .flat_map(actingcommand_ledger::PersistedEvent::artifact_evictions)
                .map(|proof| (proof.identity.artifact.artifact_id, proof.clone()))
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_values()
                .collect(),
        )
    };
    Ok(BackupBinding {
        ledger,
        state_sha256,
        source,
        artifacts: references,
        artifact_evictions,
        artifact_material_included: false,
    })
}

fn verify_backup_binding(
    database: &RuntimeDatabase,
    backup_root: &Path,
    backup: &DatabaseBackup,
    limits: MaintenanceLimits,
    deadline: Instant,
) -> Result<BackupBinding> {
    let verified = database.verify_backup(backup_root, limits, deadline)?;
    if verified != *backup {
        return Err(failure(
            HostCode::BackupChanged,
            HostLocation::VerifyBackupBinding,
        ));
    }
    let expected: BackupBinding = serde_json::from_value(backup.binding.clone()).map_err(|_| {
        failure(
            HostCode::BackupBindingInvalid,
            HostLocation::DecodeBackupBinding,
        )
    })?;
    if expected.artifact_material_included {
        return Err(failure(
            HostCode::BackupBindingInvalid,
            HostLocation::VerifyBackupBinding,
        ));
    }
    let archived_database = Arc::new(RuntimeDatabase::open_existing(backup_root, true)?);
    let state = RuntimeStateStore::from_database(Arc::clone(&archived_database))?;
    let state_sha256 = state.maintenance_digest(limits, deadline)?;
    let archived = LedgerMaintenance::acquire(backup_root, false, limits, deadline)?;
    let result = (|| {
        let ledger = archived.status(&archived_database)?;
        let actual = binding(&archived_database, &archived, ledger, state_sha256)?;
        if actual != expected {
            return Err(failure(
                HostCode::BackupProjectionMismatch,
                HostLocation::VerifyBackupBinding,
            ));
        }
        Ok(actual)
    })();
    finish(result, archived.close().map_err(Into::into))
}

fn restore(
    root: &Path,
    events: &RuntimeEvents,
    database: &RuntimeDatabase,
    maintenance: &LedgerMaintenance,
    current: (LedgerStorageStatus, String),
    request: &LedgerMaintenanceRequest,
    deadline: Instant,
) -> Result<LedgerMaintenanceReceipt> {
    let (current, current_state) = current;
    let backup_root = required(&request.backup)?;
    let target = required(&request.target)?;
    require_disjoint(root, target)?;
    require_disjoint(backup_root, target)?;
    let backup = database.verify_backup(backup_root, request.limits, deadline)?;
    let artifact_root = request.artifact_root.as_deref().unwrap_or(root);
    // Workflow #375 R5a: a backup that records evictions restores too; the copy below skips
    // evicted and absent material.
    let expected = verify_backup_binding(database, backup_root, &backup, request.limits, deadline)?;
    if current_state != expected.state_sha256 {
        return Err(failure(
            HostCode::RestoreStateHasAdvanced,
            HostLocation::AdmitDatabaseRestore,
        ));
    }
    match (&expected.ledger, &current) {
        (LedgerStorageStatus::Missing, LedgerStorageStatus::Missing) => {
            let source = maintenance.source()?;
            if expected.source.as_ref() != Some(source.identity()) {
                return Err(failure(
                    HostCode::RestoreSourceChanged,
                    HostLocation::AdmitDatabaseRestore,
                ));
            }
        }
        (
            LedgerStorageStatus::Missing,
            LedgerStorageStatus::Ready {
                head_sequence,
                migration: Some(record),
                ..
            },
        ) if *head_sequence == record.cutover_sequence
            && record.backup_sha256 == backup.backup_id
            && expected
                .source
                .as_ref()
                .is_some_and(|source| source.source_sha256 == record.source_sha256) => {}
        (expected, actual) if expected == actual => {}
        _ => {
            return Err(failure(
                HostCode::RestoreWouldDiscardNewEvents,
                HostLocation::AdmitDatabaseRestore,
            ));
        }
    }
    if target.exists() {
        return Err(failure(
            HostCode::RestoreTargetExists,
            HostLocation::AdmitDatabaseRestore,
        ));
    }
    std::fs::create_dir(target)
        .map_err(|error| io(HostLocation::CreateRestoreTarget, IoOp::CreateDir, &error))?;
    let OwnerStartup {
        guard: mut target_owner,
        ..
    } = OwnerGuard::acquire(target, events.issuer(), now()?)?;
    let result = (|| {
        database.restore_backup(backup_root, target, request.limits, deadline)?;
        let target_artifacts = ArtifactStore::open(target)?;
        // Workflow #375 R5a: each referenced artifact without a recorded eviction is copied as
        // a verified copy when its file exists; evicted and absent ones are skipped and
        // counted. The limits bound the copies attempted.
        let evicted = expected
            .artifact_evictions
            .iter()
            .filter(|proof| {
                matches!(
                    proof.disposition,
                    Some(
                        actingcommand_contract::ArtifactEvictionDisposition::Deleted
                            | actingcommand_contract::ArtifactEvictionDisposition::RecoveryAbsent
                    )
                )
            })
            .map(|proof| proof.identity.artifact.artifact_id)
            .collect::<std::collections::BTreeSet<_>>();
        let mut material = LedgerMaintenanceRestoredMaterial::default();
        let mut artifact_bytes = 0_u64;
        let mut attempted = 0_usize;
        let mut seen = std::collections::BTreeSet::new();
        for reference in &expected.artifacts {
            if !seen.insert(reference.object_key().map(str::to_owned)) {
                continue;
            }
            if evicted.contains(&reference.artifact_id) {
                material.evicted += 1;
                continue;
            }
            artifact_bytes = artifact_bytes
                .checked_add(reference.byte_count)
                .ok_or_else(|| {
                    failure(
                        HostCode::RestoreArtifactSizeOverflow,
                        HostLocation::RestoreArtifactMaterial,
                    )
                })?;
            attempted += 1;
            request.limits.check(artifact_bytes, attempted, deadline)?;
            match target_artifacts.restore_recovery_reference(
                artifact_root,
                reference,
                request.limits.max_bytes,
                deadline,
            ) {
                Ok(_) => material.copied += 1,
                Err(error) if error.is_material_missing() => material.absent += 1,
                Err(error) => return Err(error.into()),
            }
        }
        let restored_db = Arc::new(RuntimeDatabase::open_existing(target, true)?);
        let restored_state = RuntimeStateStore::from_database(Arc::clone(&restored_db))?;
        if restored_state.maintenance_digest(request.limits, deadline)? != expected.state_sha256 {
            return Err(failure(
                HostCode::RestoredStateMismatch,
                HostLocation::VerifyRestoredRoot,
            ));
        }
        let restored = LedgerMaintenance::acquire(target, false, request.limits, deadline)?;
        let verified = (|| {
            let ledger = restored.status(&restored_db)?;
            let actual = binding(
                &restored_db,
                &restored,
                ledger,
                expected.state_sha256.clone(),
            )?;
            if actual != expected {
                return Err(failure(
                    HostCode::RestoredProjectionMismatch,
                    HostLocation::VerifyRestoredRoot,
                ));
            }
            let mut restored_receipt = receipt("restored", actual.ledger, Some(&backup));
            restored_receipt.restored_material = Some(material);
            Ok(restored_receipt)
        })();
        finish(verified, restored.close().map_err(Into::into))
    })();
    finish(
        result,
        now().and_then(|time| target_owner.close(time).map_err(Into::into)),
    )
}

fn receipt(
    status: &'static str,
    ledger: LedgerStorageStatus,
    backup: Option<&DatabaseBackup>,
) -> LedgerMaintenanceReceipt {
    LedgerMaintenanceReceipt {
        schema_version: "actingcommand.ledger-maintenance.v2",
        status,
        ledger,
        backup_id: backup.map(|backup| backup.backup_id.clone()),
        warnings: backup.map_or_else(Vec::new, |backup| backup.warnings.clone()),
        activated: false,
        restored_material: None,
        frame_query: None,
    }
}
fn required(path: &Option<PathBuf>) -> Result<&Path> {
    path.as_deref().ok_or_else(|| {
        failure(
            HostCode::MaintenancePathMissing,
            HostLocation::ValidateLedgerMaintenance,
        )
    })
}
fn failure(code: impl Into<Code>, operation: impl Into<Location>) -> LedgerMaintenanceFailure {
    let code: Code = code.into();
    let operation: Location = operation.into();
    LedgerMaintenanceFailure::new(
        Outcome::new(code).operation(operation),
        format!("{code} during {operation}"),
    )
}
/// An OS failure of a maintenance step (Workflow #378 A6a): `maintenance_io_failed` with the
/// OS error as its `foreign_os_error` link.
fn io(
    operation: impl Into<Location>,
    io_op: IoOp,
    error: &std::io::Error,
) -> LedgerMaintenanceFailure {
    let mut result = failure(HostCode::MaintenanceIoFailed, operation);
    result.outcome = result
        .outcome
        .caused_by(Outcome::from_io_error(error, io_op));
    result.cause.push_str(&format!(
        ": kind={:?};os={:?}",
        error.kind(),
        error.raw_os_error()
    ));
    result
}
fn now() -> Result<u64> {
    crate::SystemRuntimeClock::new()
        .sample()
        .map(|sample| sample.unix_ms)
        .map_err(Into::into)
}
fn finish<T>(result: Result<T>, cleanup: Result<()>) -> Result<T> {
    match (result, cleanup) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(error),
        (Err(mut original), Err(error)) => {
            original.cause.push_str(&format!("; cleanup: {error}"));
            Err(original.linked(CauseRelation::Cleanup, error.outcome))
        }
    }
}
