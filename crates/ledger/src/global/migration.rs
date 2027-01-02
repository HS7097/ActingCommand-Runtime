// SPDX-License-Identifier: AGPL-3.0-only

use super::storage::LockedWriterFile;
use super::*;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::{LedgerMigrationPhase, LedgerMigrationRecord, LedgerMigrationResult};
use actingcommand_runtime_database::{
    DatabaseUsage, MaintenanceFile, MaintenanceLimits, RuntimeDatabase, digest, list_material,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerSourceIdentity {
    pub source_sha256: String,
    pub event_count: u64,
    pub first_sequence: u64,
    pub last_sequence: u64,
    pub head_sha256: String,
    pub content_sha256: String,
    pub files: Vec<MaintenanceFile>,
}

pub struct FrozenLedgerSource {
    pub(super) identity: LedgerSourceIdentity,
    pub(super) events: Vec<PersistedEvent>,
}

impl FrozenLedgerSource {
    pub fn identity(&self) -> &LedgerSourceIdentity {
        &self.identity
    }
    pub fn artifacts(&self) -> Vec<ProjectedArtifactReference> {
        self.events
            .iter()
            .flat_map(PersistedEvent::artifacts)
            .map(|reference| reference.project(true))
            .collect()
    }

    pub fn artifact_evictions(&self) -> Vec<actingcommand_contract::ArtifactEvictionProof> {
        self.events
            .iter()
            .flat_map(PersistedEvent::artifact_evictions)
            .map(|proof| (proof.identity.artifact.artifact_id, proof.clone()))
            .collect::<std::collections::BTreeMap<_, _>>()
            .into_values()
            .collect()
    }

    pub fn migration_record(
        &self,
        backup_sha256: &str,
        state_sha256: &str,
    ) -> GlobalLedgerResult<LedgerMigrationRecord> {
        let material = serde_json::to_vec(&(&self.identity, backup_sha256, state_sha256)).map_err(
            |error| {
                GlobalLedgerError::json(
                    LedgerCode::MigrationIdentityInvalid.code(),
                    LedgerLocation::EncodeMigrationIdentity.location(),
                    &error,
                )
            },
        )?;
        let record = LedgerMigrationRecord {
            migration_id: digest(&material).replacen("sha256:", "migration:", 1),
            source_sha256: self.identity.source_sha256.clone(),
            backup_sha256: backup_sha256.into(),
            source_event_count: self.identity.event_count,
            source_first_sequence: self.identity.first_sequence,
            source_last_sequence: self.identity.last_sequence,
            source_head_sha256: self.identity.head_sha256.clone(),
            imported_content_sha256: self.identity.content_sha256.clone(),
            state_sha256: state_sha256.into(),
            cutover_sequence: self.identity.last_sequence.checked_add(1).ok_or_else(|| {
                failure(
                    LedgerCode::SequenceExhausted.code(),
                    LedgerLocation::PrepareMigration.location(),
                )
            })?,
            phase: LedgerMigrationPhase::Cutover,
            result: LedgerMigrationResult::Committed,
        };
        record.validate().map_err(|error| {
            failure(
                error.code(),
                LedgerLocation::ValidateMigrationRecord.location(),
            )
        })?;
        Ok(record)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum LedgerStorageStatus {
    Missing,
    Candidate,
    Ready {
        head_sequence: u64,
        head_sha256: Option<String>,
        migration: Option<Box<LedgerMigrationRecord>>,
        /// Workflow #285 R2 (since 0.12.206): records of the imported prefix were reclaimed, so a
        /// complete read could not compare the prefix's identity with `migration`'s. Left out
        /// otherwise, as in the status of a read that compares no prefix.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        prefix_reclaimed: bool,
        /// Workflow #285 R2 (since 0.12.206): of how many segments the read found the row that says
        /// which of their records are reclaimed and could not trust it. A record missing in one of
        /// them is not told from a lost one and was let through. Left out when there is none.
        #[serde(default, skip_serializing_if = "is_zero")]
        reclaimed_unreadable_segments: u64,
        /// Workflow #285 R2 (since 0.12.206): why a complete read did not check the retention records
        /// against the earlier records they go by. Left out when it did, and in the status of a read
        /// that builds no retention state.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retention_unchecked: Option<LedgerRetentionUnchecked>,
    },
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// Workflow #285 R2 (since 0.12.206, `contracts/ledger-observer.md` §11.12): why a complete read did
/// not check a ledger's retention records against the earlier records they go by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerRetentionUnchecked {
    /// Some of the ledger's records are reclaimed, and those they go by may be among them.
    RecordsReclaimed,
}

/// Only the head is authenticated. These lengths do not verify records or measure all history.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerUsage {
    pub head_sequence: u64,
    pub canonical_record_sample: LedgerLengthSample,
}

#[derive(Debug, Clone, Serialize)]
pub struct LedgerLengthSample {
    pub limit: u64,
    pub first_sequence: Option<u64>,
    pub last_sequence: Option<u64>,
    pub sample_count: u64,
    pub sample_bytes: u64,
}

/// Limits on one contiguous archive planning read, independent of the SQL read budget.
pub const ARCHIVE_MAX_RECORDS: u64 = 4_096;
pub const ARCHIVE_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// In-memory only: the exact stored BLOBs in sequence order, never a maintenance receipt.
pub struct LedgerArchiveSegment {
    pub head_sequence: u64,
    pub records: Vec<Vec<u8>>,
}

// Workflow #285 R1: what a reclaim would let go of a stopped ledger or of a marked copy of one; R4: the
// database written anew without it, and its comparison with the one it was made from; R5: what either
// says of itself when one takes the other's place, and the records written back.
pub use super::sqlite::reclaim::{
    LEDGER_RECLAIM_PLAN_SCHEMA, LedgerReclaimAmount, LedgerReclaimAnswer, LedgerReclaimApproval,
    LedgerReclaimBits, LedgerReclaimBuildInputs, LedgerReclaimBuilt, LedgerReclaimCheck,
    LedgerReclaimCheckResult, LedgerReclaimClass, LedgerReclaimCompareInputs,
    LedgerReclaimComparison, LedgerReclaimCutoffs, LedgerReclaimFileCounts, LedgerReclaimFiles,
    LedgerReclaimHold, LedgerReclaimInputs, LedgerReclaimJudged, LedgerReclaimKept,
    LedgerReclaimKind, LedgerReclaimLines, LedgerReclaimLoss, LedgerReclaimOrigin,
    LedgerReclaimOwn, LedgerReclaimPass, LedgerReclaimPlan, LedgerReclaimProgress,
    LedgerReclaimPublished, LedgerReclaimRestated, LedgerReclaimRestoreInputs,
    LedgerReclaimRestored, LedgerReclaimRule, LedgerReclaimSide, LedgerReclaimSignals,
    LedgerReclaimSince, LedgerReclaimStanding, LedgerReclaimStartLine, LedgerReclaimStarts,
    LedgerReclaimStep, LedgerReclaimStretch, LedgerReclaimUndecided, LedgerReclaimUnfinished,
    LedgerReclaimUnfinishedRuns, LedgerReclaimUnjudged, LedgerReclaimWatch,
};

/// No journal writes occur until this same held file is moved into the final writer.
pub struct LedgerMaintenance {
    root: PathBuf,
    lock: LockedWriterFile,
    compatibility: Option<LockedWriterFile>,
    limits: MaintenanceLimits,
    deadline: Instant,
    /// Workflow #285 R1: the root is a copy taken of a running Runtime's, whose writer record says
    /// that its writer is at work: nobody is. Only the reclaim's commands read such a root.
    copied: bool,
}

impl LedgerMaintenance {
    pub fn acquire(
        root: &Path,
        allow_new: bool,
        limits: MaintenanceLimits,
        deadline: Instant,
    ) -> GlobalLedgerResult<Self> {
        limits.check(0, 0, deadline)?;
        let root = root.canonicalize().map_err(|error| {
            GlobalLedgerError::io(
                LedgerCode::LedgerIo.code(),
                LedgerLocation::ResolveMaintenanceRoot.location(),
                &error,
            )
        })?;
        let compatibility_path = root.join("writer.lock");
        let compatibility = match fs::symlink_metadata(&compatibility_path) {
            Ok(_) => {
                let lock = LockedWriterFile::open(&compatibility_path, false)?;
                lock.require_closed()?;
                Some(lock)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::InspectCandidateWriterLock.location(),
                    &error,
                ));
            }
        };
        let ledger_root = root.join("ledger");
        if allow_new {
            fs::create_dir_all(&ledger_root).map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::LedgerIo.code(),
                    LedgerLocation::CreateRuntimeLedgerRoot.location(),
                    &error,
                )
            })?;
        }
        let lock = LockedWriterFile::open(&ledger_root.join("writer.lock"), allow_new)?;
        Ok(Self {
            root,
            lock,
            compatibility,
            limits,
            deadline,
            copied: false,
        })
    }

    /// Workflow #285 R1: the ledger's file lock alone, of a copy of a state root the caller knows for
    /// one. Nothing is written to it, and its writer record is not asked whether the writer closed.
    /// A root a Runtime runs on is refused all the same: it holds this lock.
    pub fn acquire_copy(
        root: &Path,
        limits: MaintenanceLimits,
        deadline: Instant,
    ) -> GlobalLedgerResult<Self> {
        limits.check(0, 0, deadline)?;
        let root = root.canonicalize().map_err(|error| {
            GlobalLedgerError::io(
                LedgerCode::LedgerIo.code(),
                LedgerLocation::ResolveMaintenanceRoot.location(),
                &error,
            )
        })?;
        let lock = LockedWriterFile::open(&root.join("ledger").join("writer.lock"), false)?;
        Ok(Self {
            root,
            lock,
            compatibility: None,
            limits,
            deadline,
            copied: true,
        })
    }

    /// Workflow #285 R1: the database of this stopped root, or of this copy, opened to be read without
    /// the whole-file check. The deadline of the pass is looked at here for the last time.
    pub fn open_for_reclaim(&self) -> GlobalLedgerResult<Arc<RuntimeDatabase>> {
        if !self.copied {
            self.lock.require_closed()?;
        }
        self.limits.check(0, 0, self.deadline)?;
        let (database, _) = RuntimeDatabase::open_existing_for_usage(&self.root)?;
        Ok(Arc::new(database))
    }

    /// Workflow #285 R1: whether a dump an earlier Runtime left waits for the next start of this root: in
    /// the root itself, or in `fallback_dir`, where one is named by the path of the root it was written
    /// for. That path is not known of a copy, so there only the copy itself is looked at.
    pub fn dump_waits(&self, fallback_dir: Option<&Path>) -> GlobalLedgerResult<bool> {
        let fallback = fallback_dir
            .filter(|_| !self.copied)
            .map(|directory| fallback_dump_path(directory, &self.root));
        write_failure::dump_at(
            &self.root.join(LEDGER_DUMP_FILE_NAME),
            fallback.as_deref(),
            LedgerLocation::LedgerReclaimPlan,
        )
    }

    /// Workflow #285 R1 (`contracts/ledger-maintenance.md`, "What a reclaim would let go"): judges every
    /// record of `database`, which [`Self::open_for_reclaim`] opened, and changes nothing. There is no
    /// time limit: `look` is asked before it begins and while it runs, and stops it with `true`.
    pub fn reclaim_plan(
        &self,
        database: &RuntimeDatabase,
        inputs: &LedgerReclaimInputs,
        look: impl FnMut(LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> GlobalLedgerResult<LedgerReclaimAnswer> {
        self.require_root(database.root())?;
        sqlite::reclaim::plan(database, inputs, look)
    }

    /// Workflow #285 R4 (`contracts/ledger-maintenance.md`, "A database without the reclaimed
    /// records"): writes a new database from `database`, which [`Self::open_for_reclaim`] opened,
    /// without the records both the approved plan and a judgment made now let go. `database` is only
    /// read. `judged` is told what that comes to before a file is made; where it is too little of the
    /// plan, none is (`ledger_reclaim_shortfall`). No time limit; `None`: `watch` stopped it, and what is
    /// in the folder is no database. What it returns is none to use before [`Self::reclaim_compare`]
    /// passed it.
    pub fn reclaim_build(
        &self,
        database: &RuntimeDatabase,
        inputs: &LedgerReclaimBuildInputs,
        watch: &Arc<LedgerReclaimWatch>,
        judged: impl FnOnce(&LedgerReclaimJudged),
    ) -> GlobalLedgerResult<Option<LedgerReclaimBuilt>> {
        self.require_root(database.root())?;
        sqlite::reclaim::build(database, inputs, watch, judged)
    }

    /// Workflow #285 R4: holds `built`, a database [`Self::reclaim_build`] wrote, against the `database`
    /// it was made from. Both are only read. `None`: `watch` stopped it.
    pub fn reclaim_compare(
        &self,
        database: &Arc<RuntimeDatabase>,
        built: &Arc<RuntimeDatabase>,
        inputs: LedgerReclaimCompareInputs<'_>,
        watch: &Arc<LedgerReclaimWatch>,
    ) -> GlobalLedgerResult<Option<LedgerReclaimComparison>> {
        self.require_root(database.root())?;
        sqlite::reclaim::compare(database, built, inputs, watch)
    }

    /// Workflow #285 R5 (`contracts/ledger-maintenance.md`, "Putting the new database in its place"):
    /// what `database`, read with the key of this root, says of itself, for `operation`. It may lie in
    /// a folder beside the root: while the two are moved, the root has none of its own.
    pub fn reclaim_standing(
        &self,
        database: &RuntimeDatabase,
        operation: LedgerLocation,
    ) -> GlobalLedgerResult<LedgerReclaimStanding> {
        sqlite::reclaim::standing(database, operation)
    }

    /// Workflow #285 R5: what `database` was given after its record `after`, each record read and
    /// checked, and the first `listed` of those that may not be lost with it, `own` being what a start
    /// writes of itself that the records' types do not tell. `None`: `watch` stopped it.
    pub fn reclaim_since(
        &self,
        database: &RuntimeDatabase,
        (after, listed): (u64, usize),
        own: &LedgerReclaimOwn<'_>,
        watch: &Arc<LedgerReclaimWatch>,
    ) -> GlobalLedgerResult<Option<LedgerReclaimSince>> {
        sqlite::reclaim::since(database, (after, listed), own, watch)
    }

    /// Workflow #285 R5 (`contracts/ledger-maintenance.md`, "Writing reclaimed records back"): writes
    /// back into `database`, this root's own opened to be written, what `inputs` name of `old`, the
    /// database it was made from, which is only read. Stopped by `watch`, it says what it had written.
    pub fn reclaim_restore(
        &self,
        database: &RuntimeDatabase,
        old: &RuntimeDatabase,
        inputs: &LedgerReclaimRestoreInputs<'_>,
        watch: &Arc<LedgerReclaimWatch>,
    ) -> GlobalLedgerResult<LedgerReclaimRestored> {
        self.require_root(database.root())?;
        sqlite::reclaim::restore(database, old, inputs, watch)
    }

    /// Freezes a Segment root as an import source. Workflow #375 R5a: it reads no artifact
    /// material; a reference without an eviction proof is imported `Unrecorded`.
    pub fn source(&self) -> GlobalLedgerResult<FrozenLedgerSource> {
        self.lock.require_closed()?;
        let before = self.source_files()?;
        let snapshot = GlobalLedgerReadOnly::open_unread(
            GlobalLedgerReadOnlyConfig::new(self.root.join("ledger")).with_budget(
                self.limits.max_bytes,
                self.limits.max_events,
                self.deadline,
            ),
        )?;
        let physical = snapshot.storage_snapshot();
        if !physical.read_complete
            || physical.read_bytes != physical.observed_bytes
            || physical.verified_prefix_bytes != physical.observed_bytes
            || snapshot.corrupt_tail().is_some()
            || snapshot.repairs().iter().any(|repair| !repair.completed())
        {
            return Err(failure(
                LedgerCode::MigrationSourceIncomplete.code(),
                LedgerLocation::ValidateSegmentImportSource.location(),
            ));
        }
        // The native reader's physical atomic=false remains unchanged. These locks and
        // the frozen material identity are the offline migration's consistency boundary.
        storage::verify_completed_repairs(&self.root.join("ledger"), snapshot.events())?;
        let after = self.source_files()?;
        if before != after {
            return Err(failure(
                LedgerCode::MigrationSourceChanged.code(),
                LedgerLocation::FreezeSegmentImportSource.location(),
            ));
        }
        let events = snapshot.events().to_vec();
        let prefix = canonical_digest(&events)?;
        let identity = LedgerSourceIdentity {
            source_sha256: digest(&serde_json::to_vec(&before).map_err(|error| {
                GlobalLedgerError::json(
                    LedgerCode::MigrationSourceInvalid.code(),
                    LedgerLocation::EncodeSourceMaterial.location(),
                    &error,
                )
            })?),
            event_count: events.len() as u64,
            first_sequence: events.first().map_or(0, PersistedEvent::sequence),
            last_sequence: events.last().map_or(0, PersistedEvent::sequence),
            head_sha256: prefix.head_sha256,
            content_sha256: prefix.content_sha256,
            files: before,
        };
        Ok(FrozenLedgerSource { identity, events })
    }

    pub fn source_files(&self) -> GlobalLedgerResult<Vec<MaintenanceFile>> {
        Ok(list_material(
            &self.root,
            "ledger",
            &["ledger/writer.lock"],
            self.limits,
            self.deadline,
        )?
        .into_iter()
        .filter(|file| file.relative_path != "ledger/writer.lock")
        .collect())
    }

    /// Copies metadata through the already locked handles, without changing the source journals.
    pub fn locked_material(&self) -> GlobalLedgerResult<Vec<(String, Vec<u8>)>> {
        let mut material = vec![("ledger/writer.lock".into(), self.lock.bytes()?)];
        if let Some(lock) = &self.compatibility {
            material.push(("writer.lock".into(), lock.bytes()?));
        }
        Ok(material)
    }

    /// #285 D2a: a stopped formal root, under the same locks and deadline as backup. A database
    /// larger than the backup bound must still be measurable; the read budget is for the probe.
    pub fn usage(&self, root: &Path) -> GlobalLedgerResult<(DatabaseUsage, LedgerUsage)> {
        self.validate_root(root)?;
        self.lock.require_closed()?;
        let (database, pages) = RuntimeDatabase::open_existing_for_usage(root)?;
        self.validate_database(&database)?;
        let ledger = sqlite::usage(
            &database,
            (self.limits.max_bytes, self.limits.max_events, self.deadline),
        )?;
        self.limits.check(0, 0, self.deadline)?;
        Ok((pages, ledger))
    }

    /// Reads exactly `(after, through]` under this stopped root's locks. For a nonzero
    /// `after` the stored hash at that position anchors the first row; no prefix is verified.
    pub fn archive_segment(
        &self,
        root: &Path,
        after: u64,
        through: u64,
    ) -> GlobalLedgerResult<LedgerArchiveSegment> {
        self.validate_root(root)?;
        self.lock.require_closed()?;
        if after >= through {
            return Err(GlobalLedgerError::request(
                LedgerCode::InvalidSequence.code(),
                LedgerLocation::MaintainLedger.location(),
            ));
        }
        let count = through - after;
        if count > ARCHIVE_MAX_RECORDS || count > self.limits.max_events as u64 {
            return Err(GlobalLedgerError::request(
                LedgerCode::LedgerReadBudgetExceeded.code(),
                LedgerLocation::MaintainLedger.location(),
            ));
        }
        let (database, _) = RuntimeDatabase::open_existing_for_usage(root)?;
        self.validate_database(&database)?;
        let segment = sqlite::archive_segment(
            &database,
            after,
            through,
            (self.limits.max_bytes, self.limits.max_events, self.deadline),
        )?;
        self.limits.check(0, 0, self.deadline)?;
        Ok(segment)
    }

    /// A formal read under the maintenance limits (backup binding). Workflow #375 R5a: it
    /// reads no artifact material; a reference without an eviction proof is `Unrecorded`.
    pub fn read_formal(
        &self,
        database: &RuntimeDatabase,
    ) -> GlobalLedgerResult<SqliteLedgerReadOnly> {
        self.validate_database(database)?;
        sqlite::SqliteLedgerReadOnly::open_formal_unread(database, self.budget())
    }

    /// #422 LN-VERIFY: the bounded verification of a formal root for `ledger-maintenance verify`
    /// without flags: what the start's open does to authenticate the ledger, through the same code
    /// (`verify_open_tail`), plus the contiguity of the stored sequences: the newest `tail_records`
    /// records and no other, within the held deadline. It writes nothing and takes no writer step;
    /// an older record is authenticated when it is read, by the background re-check and by
    /// [`Self::verify_formal`]. It returns the root's storage status at the head. `timing` keeps
    /// the phases that ran (`meta_ms`, `tail_ms` and the tail's `events`), also when an error is
    /// returned.
    pub fn verify_formal_bounded(
        &self,
        database: &RuntimeDatabase,
        tail_records: usize,
        timing: &mut LedgerOpenTiming,
    ) -> GlobalLedgerResult<LedgerStorageStatus> {
        self.validate_database(database)?;
        sqlite::SqliteLedgerReadOnly::verify_formal_bounded(
            database,
            self.deadline,
            tail_records,
            timing,
        )
    }

    /// Workflow #375 H2: the single complete verification of a formal root for
    /// `ledger-maintenance verify --full`. It reads no further than the authenticated head and
    /// finishes within the held operation deadline, with no event or byte cap, like
    /// `open_writer`; it returns the restored events with the root's storage status.
    /// Workflow #375 R5a: it reads no artifact material. `timing` keeps the phases that ran,
    /// also when an error is returned.
    pub fn verify_formal(
        &self,
        database: &RuntimeDatabase,
        timing: &mut LedgerOpenTiming,
    ) -> GlobalLedgerResult<(Vec<PersistedEvent>, LedgerStorageStatus)> {
        self.validate_database(database)?;
        sqlite::SqliteLedgerReadOnly::read_formal_verified(database, self.deadline, timing)
    }

    /// #422 LN-7c V (`rd-1026/ln7c/final-query.md` §7 row V, §6): after [`Self::verify_formal`],
    /// the frame cleaner's statements W, L and K on `database`, as the cleaner runs them, against
    /// the full view of `events` (the verified records), over the root's `artifacts\` and `kept\`
    /// listings and `check`'s clock, within the held deadline. A difference §6 neither rules nor
    /// calls safe is `ledger_index_mismatch` of `verify_frame_query` with the frame's
    /// `artifact_id` and the answer's differing `field`. It reads no artifact material: the
    /// listings are names only. Offline only: the Runtime never runs it.
    pub fn verify_frame_queries(
        &self,
        database: &Arc<RuntimeDatabase>,
        events: &[PersistedEvent],
        check: FrameQueryCheckSettings,
    ) -> GlobalLedgerResult<FrameQueryCheck> {
        self.validate_database(database)?;
        sqlite::frame_query::check_frame_queries(
            Arc::clone(database),
            events,
            &check,
            self.deadline,
        )
    }

    /// The storage status from one complete authenticated read. Workflow #375 R5a: it reads
    /// no artifact material.
    pub fn status(&self, database: &RuntimeDatabase) -> GlobalLedgerResult<LedgerStorageStatus> {
        self.validate_database(database)?;
        sqlite::storage_status(database, self.budget())
    }

    /// Classifies the formal medium by authenticating only its keyed meta row; no history
    /// is read. True does not mean the history is verified: `open_writer` verifies the newest
    /// records (LN-8), and the single complete verification is `verify_formal`.
    pub fn formal_ready(&self, database: &RuntimeDatabase) -> GlobalLedgerResult<bool> {
        self.validate_database(database)?;
        sqlite::formal_ready(database)
    }

    pub fn import(
        &self,
        database: &RuntimeDatabase,
        source: &FrozenLedgerSource,
        record: &LedgerMigrationRecord,
        completion: SanitizedEventDraft,
        dry_run: bool,
    ) -> GlobalLedgerResult<LedgerStorageStatus> {
        self.validate_database(database)?;
        self.lock.require_closed()?;
        if self.source_files()? != source.identity.files {
            return Err(failure(
                LedgerCode::MigrationSourceChanged.code(),
                ContractLocation::ImportSegmentLedger.location(),
            ));
        }
        let expected = source.migration_record(&record.backup_sha256, &record.state_sha256)?;
        if expected != *record {
            return Err(failure(
                LedgerCode::MigrationBindingMismatch.code(),
                ContractLocation::ImportSegmentLedger.location(),
            ));
        }
        sqlite::import_source(database, source, record, completion, dry_run, self.budget())
    }

    pub fn initialize_empty(&self, database: &RuntimeDatabase) -> GlobalLedgerResult<()> {
        self.validate_database(database)?;
        if !self.lock.newly_created()
            || self.compatibility.is_some()
            || !self.source_files()?.is_empty()
        {
            return Err(failure(
                LedgerCode::LedgerNotAnEmptyRoot.code(),
                LedgerLocation::InitializeRuntimeLedger.location(),
            ));
        }
        sqlite::initialize_formal_empty(database)
    }

    /// Opens the formal writer on the held lock. LN-8 (#422, LEAN-L §3.2 step 2): it
    /// authenticates the keyed meta row, the end of the stored rows at its head and the newest
    /// `ledger_observer.open_verify_tail_records` records (4096 unless the plan names another
    /// number), within the held operation deadline; an older record is authenticated when it is
    /// read, and by `verify_formal` (`--full`). Workflow #375 R5a: it reads no artifact material; a
    /// reference without an eviction proof is `Unrecorded`, so a missing or damaged artifact file
    /// never stops the open.
    pub fn open_writer(
        self,
        database: Arc<RuntimeDatabase>,
        owner_id: String,
    ) -> GlobalLedgerResult<GlobalLedger> {
        self.open_writer_timed(database, owner_id, None, &mut LedgerOpenTiming::default())
    }

    /// `open_writer` that also reports its phase timings (Workflow #375 H1); `timing`
    /// keeps the phases that ran, also when an error is returned.
    ///
    /// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9, §12 step 2): with a `plan` it
    /// opens the running Runtime's writer. The open imports a dump an earlier run left before
    /// any new record; the writer reads back and retries a failed write, and dumps and stops by
    /// `plan`. Without one (an offline writer, §6) a failed write is not tried again.
    pub fn open_writer_timed(
        self,
        database: Arc<RuntimeDatabase>,
        owner_id: String,
        plan: Option<super::LedgerFailurePlan>,
        timing: &mut LedgerOpenTiming,
    ) -> GlobalLedgerResult<GlobalLedger> {
        self.validate_database(&database)?;
        // LN-9 (#422, LEAN-L §6): a plan's scrub reads this database on its own connection.
        // #422 RB-1: a plan's reader pool builds its Lab relations within the open's deadline
        // (`ledger_observer.open_timeout_ms`, in whole seconds as the open counts it), taken
        // afresh when the build starts.
        let config = GlobalLedgerConfig::new(self.root.join("ledger"), owner_id)
            .with_scrub_database(Arc::clone(&database))
            .with_lab_relations_timeout(Duration::from_secs(self.limits.timeout_seconds));
        let config = match plan {
            Some(plan) => config.with_failure_plan(plan),
            None => config,
        };
        let deadline = self.deadline;
        GlobalLedger::open_with_store(config, move |config| {
            sqlite::open_formal(
                config,
                database,
                self.lock,
                self.compatibility,
                deadline,
                timing,
            )
        })
    }

    pub fn close(self) -> GlobalLedgerResult<()> {
        let result = self.lock.close();
        let compatibility = self.compatibility.map_or(Ok(()), LockedWriterFile::close);
        match result {
            Ok(()) => compatibility,
            Err(error) => Err(error.with_close_result(compatibility)),
        }
    }

    fn budget(&self) -> Option<(u64, usize, Instant)> {
        Some((self.limits.max_bytes, self.limits.max_events, self.deadline))
    }
    fn validate_database(&self, database: &RuntimeDatabase) -> GlobalLedgerResult<()> {
        self.validate_root(database.root())
    }
    fn validate_root(&self, root: &Path) -> GlobalLedgerResult<()> {
        self.require_root(root)?;
        self.limits.check(0, 0, self.deadline)?;
        Ok(())
    }
    /// The root this pass holds, whatever the time.
    fn require_root(&self, root: &Path) -> GlobalLedgerResult<()> {
        if root.canonicalize().map_err(|error| {
            GlobalLedgerError::io(
                LedgerCode::LedgerIo.code(),
                LedgerLocation::ResolveDatabaseRoot.location(),
                &error,
            )
        })? != self.root
        {
            return Err(failure(
                LedgerCode::LedgerDatabaseRootMismatch.code(),
                LedgerLocation::MaintainLedger.location(),
            ));
        }
        Ok(())
    }
}

/// Write side only: the canonical bytes that append and import store for a fact.
pub(super) fn canonical_record(event: &PersistedEvent) -> GlobalLedgerResult<Vec<u8>> {
    serde_json::to_vec(&crate::fact::StoredEventRecord::from_event(event)).map_err(|error| {
        GlobalLedgerError::json(
            LedgerCode::MigrationRecordInvalid.code(),
            LedgerLocation::EncodeImportRecord.location(),
            &error,
        )
    })
}
/// The source identity: a `PrefixDigest` over the write-side canonical bytes.
pub(super) fn canonical_digest(events: &[PersistedEvent]) -> GlobalLedgerResult<PrefixIdentity> {
    let mut prefix = PrefixDigest::new();
    for event in events {
        prefix.push(&canonical_record(event)?);
    }
    Ok(prefix.finish())
}

/// Record count, content digest and last-record digest of a ledger prefix.
pub(super) struct PrefixIdentity {
    pub(super) count: u64,
    pub(super) content_sha256: String,
    pub(super) head_sha256: String,
}

/// Each record's length (u64 big-endian) and bytes into one SHA-256 (`sha256:{hex}`), and
/// `digest` of the last record (`digest(&[])` for an empty prefix). The import side passes
/// the write-side canonical bytes; verification passes the stored blobs as read. A decoded
/// record is never re-encoded for this identity.
pub(super) struct PrefixDigest {
    hash: Sha256,
    count: u64,
    head: Option<String>,
}

impl PrefixDigest {
    pub(super) fn new() -> Self {
        Self {
            hash: Sha256::new(),
            count: 0,
            head: None,
        }
    }
    pub(super) fn push(&mut self, bytes: &[u8]) {
        self.hash.update((bytes.len() as u64).to_be_bytes());
        self.hash.update(bytes);
        self.count += 1;
        self.head = Some(digest(bytes));
    }
    pub(super) fn count(&self) -> u64 {
        self.count
    }
    pub(super) fn finish(self) -> PrefixIdentity {
        PrefixIdentity {
            count: self.count,
            content_sha256: format!("sha256:{:x}", self.hash.finalize()),
            head_sha256: self.head.unwrap_or_else(|| digest(&[])),
        }
    }
}
fn failure(code: Code, operation: Location) -> GlobalLedgerError {
    GlobalLedgerError::fatal(code, operation)
}
