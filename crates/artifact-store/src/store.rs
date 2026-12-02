// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::{StoreCode, StoreLocation};
use crate::{ArtifactStoreError, ArtifactStoreResult, ArtifactUseGuard};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::Location;
use actingcommand_contract::{
    ArtifactFailureStage, ArtifactIssuePolicy, ArtifactKind, ArtifactLinksDraft, ArtifactMaterial,
    ArtifactMaterialAccumulator, ArtifactPayloadDraft, ArtifactReference, ArtifactStoreIssuer,
    AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity, EventSource,
    IdentifierIssuer, ObservedMicroseconds, OriginModule, ProjectedArtifactReference,
    StoreIssuedArtifact, TaskRecordSubphaseSummary, TaskTimingResult, TimingObservationIssue,
    VerifiedArtifactReference,
};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(1);

pub trait ArtifactEventSink {
    fn append(&mut self, draft: EventDraft) -> ArtifactStoreResult<()>;
}

/// Runtime injects its committed B3 projection. This boundary never samples or writes a ledger;
/// the Runtime's owner may re-sample a stale fact through its own monitor (#411 A34).
pub trait ArtifactCapacityAdmission: Send + Sync {
    fn decide(
        &self,
        path: &Path,
        bytes: u64,
    ) -> ArtifactStoreResult<actingcommand_contract::CapacityDecision>;
}

#[derive(Debug, Clone, Copy, Default)]
enum ArtifactWriteClass {
    #[default]
    Business,
    Drain,
}

#[derive(Debug, Clone)]
pub struct ArtifactWriteContext {
    artifact_links: ArtifactLinksDraft,
    event_links: EventLinksDraft,
    created_at_unix_ms: u64,
    write_class: ArtifactWriteClass,
    pub(crate) capacity: Option<actingcommand_contract::CapacityDecision>,
    bound_volume: Option<String>,
}

impl ArtifactWriteContext {
    pub fn new(
        artifact_links: ArtifactLinksDraft,
        event_links: EventLinksDraft,
        created_at_unix_ms: u64,
    ) -> Self {
        Self {
            artifact_links,
            event_links,
            created_at_unix_ms,
            write_class: ArtifactWriteClass::Business,
            capacity: None,
            bound_volume: None,
        }
    }

    pub fn event_links(&self) -> &EventLinksDraft {
        &self.event_links
    }

    /// For trusted lifecycle/terminal/error owners only; never selected from client/resource input.
    pub fn for_drain(mut self) -> Self {
        self.write_class = ArtifactWriteClass::Drain;
        self
    }

    pub const fn created_at_unix_ms(&self) -> u64 {
        self.created_at_unix_ms
    }
}

pub struct ArtifactWriteRequest<'a> {
    kind: actingcommand_contract::ArtifactKind,
    bytes: &'a [u8],
    context: ArtifactWriteContext,
    policy: ArtifactIssuePolicy,
}

impl<'a> ArtifactWriteRequest<'a> {
    pub fn context(&self) -> &ArtifactWriteContext {
        &self.context
    }

    pub fn new(
        kind: actingcommand_contract::ArtifactKind,
        bytes: &'a [u8],
        context: ArtifactWriteContext,
        policy: ArtifactIssuePolicy,
    ) -> Self {
        Self {
            kind,
            bytes,
            context,
            policy,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StoredArtifact {
    pub(crate) issued: StoreIssuedArtifact,
    path: PathBuf,
}

impl StoredArtifact {
    pub const fn reference(&self) -> &ArtifactReference {
        self.issued.reference()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Store-issued identity held before an artifact transaction is published.
pub struct PreparedArtifact {
    _use_guard: ArtifactUseGuard,
    issued: StoreIssuedArtifact,
    path: PathBuf,
    context: ArtifactWriteContext,
}

impl PreparedArtifact {
    /// Returns the reserved reference used to preflight dependent records.
    pub const fn reference(&self) -> &ArtifactReference {
        self.issued.reference()
    }
}

/// An unpublished stream owned by one task. The owner must seal it or explicitly abort it.
/// Fatal process termination can leave a partial file, which is never a verified artifact.
#[must_use = "seal the artifact stream or abort it before normal task termination"]
pub struct ArtifactStream {
    root: PathBuf,
    temp_path: PathBuf,
    file: Option<File>,
    kind: ArtifactKind,
    context: ArtifactWriteContext,
    policy: ArtifactIssuePolicy,
    material: ArtifactMaterialAccumulator,
    failure: Option<ArtifactStoreError>,
    capacity: Option<Arc<dyn ArtifactCapacityAdmission>>,
    append_timing: Option<ArtifactAppendTiming>,
    /// Workflow #407 PF-1: the bytes one capacity decision covers, fixed when the stream opens;
    /// 0 judges every write.
    admit_chunk_bytes: u64,
    /// Workflow #407 PF-1: what is left of the last decision's chunk.
    admitted_unspent: u64,
}

/// Direct call observations from one logical append, without task or record identity.
pub struct ArtifactAppendTiming {
    pub capacity_admit: TaskRecordSubphaseSummary,
    pub file_write: TaskRecordSubphaseSummary,
    pub material_update: TaskRecordSubphaseSummary,
}

impl Default for ArtifactAppendTiming {
    fn default() -> Self {
        Self {
            capacity_admit: TaskRecordSubphaseSummary::default(),
            file_write: TaskRecordSubphaseSummary {
                successful_returned_bytes: Some(0),
                ..TaskRecordSubphaseSummary::default()
            },
            material_update: TaskRecordSubphaseSummary::default(),
        }
    }
}

fn observed_span(started: Instant) -> ObservedMicroseconds {
    match Instant::now().checked_duration_since(started) {
        Some(elapsed) => u64::try_from(elapsed.as_micros()).map_or(
            ObservedMicroseconds::Unavailable {
                reason: TimingObservationIssue::DurationOverflow,
            },
            |value| ObservedMicroseconds::Measured { value },
        ),
        None => ObservedMicroseconds::Unavailable {
            reason: TimingObservationIssue::ClockReversed,
        },
    }
}

impl ArtifactStream {
    /// Called only once execution has reached its trusted terminal/error path.
    pub fn for_drain(&mut self) {
        self.context.write_class = ArtifactWriteClass::Drain;
    }

    pub fn append(&mut self, bytes: &[u8]) -> ArtifactStoreResult<()> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.write_all(bytes).map_err(|error| {
            self.failure.clone().unwrap_or_else(|| {
                ArtifactStoreError::new(
                    SharedCode::ArtifactWriteFailed.code(),
                    StoreLocation::WriteArtifactStream.location(),
                    error.to_string(),
                )
            })
        })
    }

    /// Measures only entered calls inside this original append, including its Err path.
    /// The returned observations precede owner abort and are never retained for another append.
    pub fn append_observed(
        &mut self,
        bytes: &[u8],
    ) -> (ArtifactStoreResult<()>, ArtifactAppendTiming) {
        self.append_timing = Some(ArtifactAppendTiming::default());
        let result = self.append(bytes);
        let timing = self
            .append_timing
            .take()
            .expect("append observation remains owned by this call");
        (result, timing)
    }

    /// Abandons unpublished bytes. Cleanup errors propagate to the task's existing fatal path.
    pub fn abort(mut self) -> ArtifactStoreResult<()> {
        self.file.take();
        let removal = fs::remove_file(&self.temp_path);
        match removal {
            Ok(()) => self.failure.map_or(Ok(()), Err),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.failure.map_or(Ok(()), Err)
            }
            Err(error) => {
                let cleanup = ArtifactStoreError::new(
                    StoreCode::ArtifactCleanupFailed.code(),
                    StoreLocation::CleanupArtifactTemp.location(),
                    error.to_string(),
                )
                .with_raw_os_error(error.raw_os_error())
                .with_capacity(self.context.capacity.clone());
                Err(self
                    .failure
                    .map_or_else(|| cleanup.clone(), |error| error.with_secondary(&cleanup)))
            }
        }
    }

    fn fail(&mut self, error: ArtifactStoreError) -> ArtifactStoreError {
        let error = error.with_capacity(self.context.capacity.clone());
        self.file.take();
        let error = cleanup_temp(&self.temp_path, error);
        self.failure = Some(error.clone());
        error
    }

    /// Workflow #407 PF-1 (`artifact_store.stream_admit_chunk_bytes`): a write within what is left
    /// of the last decision's chunk needs no new decision. A write beyond it takes one for its own
    /// bytes, so a refusal means what it always meant, and the decision then covers the rest of a
    /// new chunk. A refusal or a binding change therefore surfaces at most one chunk late. A short
    /// write's remainder is charged again, which can only bring the next decision forward.
    fn admit_stream_bytes(&mut self, bytes: u64) -> ArtifactStoreResult<()> {
        if let Some(unspent) = self.admitted_unspent.checked_sub(bytes) {
            self.admitted_unspent = unspent;
            return Ok(());
        }
        self.admitted_unspent = 0;
        admit_bytes(
            self.capacity.as_deref(),
            &mut self.context,
            &self.temp_path,
            bytes,
        )?;
        self.admitted_unspent = self.admit_chunk_bytes.saturating_sub(bytes);
        Ok(())
    }
}

impl Write for ArtifactStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Some(error) = &self.failure {
            return Err(std::io::Error::other(error.clone()));
        }
        let started = self.append_timing.as_ref().map(|_| Instant::now());
        let admission = self.admit_stream_bytes(bytes.len() as u64);
        if let (Some(started), Some(timing)) = (started, self.append_timing.as_mut()) {
            timing.capacity_admit.observe(
                observed_span(started),
                if admission.is_ok() {
                    TaskTimingResult::Ok
                } else {
                    TaskTimingResult::Err
                },
                None,
            );
        }
        if let Err(error) = admission {
            return Err(std::io::Error::other(self.fail(error)));
        }
        let result = self
            .file
            .as_mut()
            .ok_or_else(|| std::io::Error::other("artifact stream is closed"))
            .and_then(|file| {
                let started = self.append_timing.as_ref().map(|_| Instant::now());
                let result = file.write(bytes);
                if let (Some(started), Some(timing)) = (started, self.append_timing.as_mut()) {
                    timing.file_write.observe(
                        observed_span(started),
                        if result.is_ok() {
                            TaskTimingResult::Ok
                        } else {
                            TaskTimingResult::Err
                        },
                        result.as_ref().ok().map(|count| *count as u64),
                    );
                }
                result
            })
            .and_then(|count| {
                if count == 0 && !bytes.is_empty() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WriteZero,
                        "artifact stream write returned zero",
                    ));
                }
                let started = self.append_timing.as_ref().map(|_| Instant::now());
                let update = self.material.update(&bytes[..count]);
                if let (Some(started), Some(timing)) = (started, self.append_timing.as_mut()) {
                    timing.material_update.observe(
                        observed_span(started),
                        if update.is_ok() {
                            TaskTimingResult::Ok
                        } else {
                            TaskTimingResult::Err
                        },
                        None,
                    );
                }
                update?;
                Ok(count)
            });
        result.map_err(|error| {
            std::io::Error::other(
                self.fail(
                    ArtifactStoreError::new(
                        SharedCode::ArtifactWriteFailed.code(),
                        StoreLocation::WriteArtifactStream.location(),
                        error.to_string(),
                    )
                    .with_raw_os_error(error.raw_os_error()),
                ),
            )
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(error) = &self.failure {
            return Err(std::io::Error::other(error.clone()));
        }
        // File writes have no userspace buffer; durability is required by seal_stream.
        Ok(())
    }
}

pub struct ArtifactStore {
    root: PathBuf,
    artifacts: ArtifactStoreIssuer,
    events: IdentifierIssuer,
    writer: Mutex<()>,
    capacity: OnceLock<Arc<dyn ArtifactCapacityAdmission>>,
    /// Workflow #407 PF-1: what a stream opened from now on takes as its chunk; 0 until an owner
    /// sets it, so a store nobody configures judges every write.
    stream_admit_chunk_bytes: AtomicU64,
}

impl ArtifactStore {
    pub fn open(root: impl AsRef<Path>) -> ArtifactStoreResult<Self> {
        fs::create_dir_all(root.as_ref()).map_err(|error| {
            ArtifactStoreError::new(
                StoreCode::ArtifactRootFailed.code(),
                StoreLocation::OpenArtifactStore.location(),
                error.to_string(),
            )
        })?;
        let root = root.as_ref().canonicalize().map_err(|error| {
            ArtifactStoreError::new(
                StoreCode::ArtifactRootFailed.code(),
                StoreLocation::CanonicalizeArtifactRoot.location(),
                error.to_string(),
            )
        })?;
        Ok(Self {
            root,
            artifacts: ArtifactStoreIssuer::new().map_err(|error| {
                ArtifactStoreError::new(
                    StoreCode::ArtifactIssuerFailed.code(),
                    StoreLocation::OpenArtifactStore.location(),
                    error.to_string(),
                )
            })?,
            events: IdentifierIssuer::new().map_err(|error| {
                ArtifactStoreError::new(
                    SharedCode::EventIssuerFailed.code(),
                    StoreLocation::OpenArtifactStore.location(),
                    error.to_string(),
                )
            })?,
            writer: Mutex::new(()),
            capacity: OnceLock::new(),
            stream_admit_chunk_bytes: AtomicU64::new(0),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Workflow #407 PF-1: the bytes one capacity decision covers on a stream opened from now on
    /// (`artifact_store.stream_admit_chunk_bytes`); a stream already open keeps its own.
    pub fn set_stream_admit_chunk_bytes(&self, bytes: u64) {
        self.stream_admit_chunk_bytes
            .store(bytes, Ordering::Relaxed);
    }

    /// Installed once before new-byte admission. Read-only stores may remain without an owner.
    pub fn install_capacity_admission(
        &self,
        admission: Arc<dyn ArtifactCapacityAdmission>,
    ) -> ArtifactStoreResult<()> {
        self.capacity.set(admission).map_err(|_| {
            ArtifactStoreError::new(
                StoreCode::CapacityAdmissionAlreadyInstalled.code(),
                StoreLocation::InstallCapacityAdmission.location(),
                "capacity owner cannot be replaced",
            )
        })
    }

    #[cfg(feature = "capture")]
    pub(crate) fn inherit_capacity(&self, source: &Self) -> ArtifactStoreResult<()> {
        let admission = source.capacity.get().ok_or_else(|| {
            ArtifactStoreError::new(
                SharedCode::CapacityOwnerMissing.code(),
                StoreLocation::AdmitArtifactBytes.location(),
                "artifact writes require the committed capacity owner",
            )
        })?;
        self.install_capacity_admission(Arc::clone(admission))
    }

    #[cfg(feature = "capture")]
    pub(crate) fn admit_new_bytes(
        &self,
        context: &mut ArtifactWriteContext,
        path: &Path,
        bytes: u64,
    ) -> ArtifactStoreResult<()> {
        admit_bytes(self.capacity.get().map(Arc::as_ref), context, path, bytes)
    }

    /// Restores the exact external bytes of an already persisted Ledger reference.
    /// The enclosing offline maintenance owner controls activation of the target root.
    pub fn restore_recovery_reference(
        &self,
        source_root: &Path,
        reference: &ProjectedArtifactReference,
        max_bytes: u64,
        deadline: std::time::Instant,
    ) -> ArtifactStoreResult<VerifiedArtifactReference> {
        if reference.byte_count > max_bytes || std::time::Instant::now() >= deadline {
            return Err(ArtifactStoreError::new(
                StoreCode::ArtifactRestoreBudgetExceeded.code(),
                StoreLocation::RestoreRecoveryArtifact.location(),
                "bounded restore budget exhausted",
            ));
        }
        let source_root = source_root.canonicalize().map_err(|error| {
            ArtifactStoreError::new(
                StoreCode::ArtifactRootFailed.code(),
                StoreLocation::RestoreRecoveryArtifact.location(),
                error.to_string(),
            )
        })?;
        let (mut source, _target_use) = if self.root <= source_root {
            let guard = crate::usage::publication_guard(&self.root, reference)?;
            (open_projected_stream(&source_root, reference)?, guard)
        } else {
            let reader = open_projected_stream(&source_root, reference)?;
            (
                reader,
                crate::usage::publication_guard(&self.root, reference)?,
            )
        };
        let _writer = self.writer.lock().map_err(|_| {
            ArtifactStoreError::new(
                StoreCode::ArtifactWriterPoisoned.code(),
                StoreLocation::RestoreRecoveryArtifact.location(),
                "artifact writer lock is poisoned",
            )
        })?;
        let object_key = reference.object_key().ok_or_else(|| {
            ArtifactStoreError::new(
                SharedCode::ArtifactObjectKeyMissing.code(),
                StoreLocation::RestoreRecoveryArtifact.location(),
                "object key missing",
            )
        })?;
        // Workflow #375 R5d: a frame found in the source's `kept\` lands at the same `kept\`
        // path in the target, which is verified there and put into the target's kept map.
        let relative = source.resolved_relative_path().to_path_buf();
        let kept = relative != Path::new(object_key);
        let path = safe_object_path(&self.root, relative.as_path())?;
        let finish_kept = |verified: VerifiedArtifactReference| -> ArtifactStoreResult<_> {
            verify_file(&path, verified.reference())?;
            if let Some(object_file) = Path::new(object_key)
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
            {
                crate::kept::remember(&self.root, object_file, path.clone());
            }
            Ok(verified)
        };
        if path.exists() {
            let mut buffer = [0; 65_536];
            loop {
                if std::time::Instant::now() >= deadline {
                    return Err(ArtifactStoreError::new(
                        StoreCode::ArtifactRestoreBudgetExceeded.code(),
                        StoreLocation::RestoreRecoveryArtifact.location(),
                        "restore deadline exhausted",
                    ));
                }
                if source.read_chunk(&mut buffer)? == 0 {
                    break;
                }
            }
            let verified = source.finish()?;
            if kept {
                return finish_kept(verified);
            }
            return self.verify_recovery_reference(reference);
        }
        let parent = path.parent().ok_or_else(|| {
            ArtifactStoreError::new(
                StoreCode::ArtifactPathInvalid.code(),
                StoreLocation::RestoreRecoveryArtifact.location(),
                "object parent missing",
            )
        })?;
        fs::create_dir_all(parent).map_err(|error| {
            ArtifactStoreError::new(
                StoreCode::ArtifactDirectoryFailed.code(),
                StoreLocation::RestoreRecoveryArtifact.location(),
                error.to_string(),
            )
        })?;
        let temporary = temporary_path(&path)?;
        let result = (|| {
            let mut destination = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|error| {
                    ArtifactStoreError::new(
                        SharedCode::ArtifactWriteFailed.code(),
                        StoreLocation::RestoreRecoveryArtifact.location(),
                        error.to_string(),
                    )
                })?;
            let mut buffer = [0; 65_536];
            loop {
                if std::time::Instant::now() >= deadline {
                    return Err(ArtifactStoreError::new(
                        StoreCode::ArtifactRestoreBudgetExceeded.code(),
                        StoreLocation::RestoreRecoveryArtifact.location(),
                        "restore deadline exhausted",
                    ));
                }
                let read = source.read_chunk(&mut buffer)?;
                if read == 0 {
                    break;
                }
                destination.write_all(&buffer[..read]).map_err(|error| {
                    ArtifactStoreError::new(
                        SharedCode::ArtifactWriteFailed.code(),
                        StoreLocation::RestoreRecoveryArtifact.location(),
                        error.to_string(),
                    )
                })?;
            }
            let verified = source.finish()?;
            destination.sync_all().map_err(|error| {
                ArtifactStoreError::new(
                    StoreCode::ArtifactSyncFailed.code(),
                    StoreLocation::RestoreRecoveryArtifact.location(),
                    error.to_string(),
                )
            })?;
            drop(destination);
            verify_file(&temporary, verified.reference())?;
            publish_temp(&temporary, &path)?;
            if kept {
                return finish_kept(verified);
            }
            self.verify_recovery_reference(reference)
        })();
        result.map_err(|error| cleanup_temp(&temporary, error))
    }

    /// Opens a task-owned staging stream without publishing an identity or ledger event.
    pub fn begin_stream(
        &self,
        kind: ArtifactKind,
        mut context: ArtifactWriteContext,
        policy: ArtifactIssuePolicy,
    ) -> ArtifactStoreResult<ArtifactStream> {
        if context.created_at_unix_ms == 0 {
            return Err(ArtifactStoreError::new(
                StoreCode::ArtifactIssueFailed.code(),
                StoreLocation::BeginArtifactStream.location(),
                "artifact timestamp must be positive",
            ));
        }
        let temp_path = temporary_path(&self.root.join("artifact-stream"))?;
        let capacity = self.capacity.get().cloned();
        admit_bytes(capacity.as_deref(), &mut context, &temp_path, 0)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .map_err(|error| {
                ArtifactStoreError::new(
                    SharedCode::ArtifactWriteFailed.code(),
                    StoreLocation::CreateArtifactTemp.location(),
                    error.to_string(),
                )
                .with_raw_os_error(error.raw_os_error())
                .with_capacity(context.capacity.clone())
            })?;
        Ok(ArtifactStream {
            root: self.root.clone(),
            temp_path,
            file: Some(file),
            kind,
            context,
            policy,
            material: ArtifactMaterialAccumulator::default(),
            failure: None,
            capacity,
            append_timing: None,
            admit_chunk_bytes: self.stream_admit_chunk_bytes.load(Ordering::Relaxed),
            admitted_unspent: 0,
        })
    }

    /// Syncs and re-reads actual staged bytes, then publishes once through created → verified.
    pub fn seal_stream(
        &self,
        mut stream: ArtifactStream,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<StoredArtifact> {
        if let Some(error) = stream.failure.clone() {
            return Err(stream.fail(error));
        }
        if stream.root != self.root {
            return Err(stream.fail(ArtifactStoreError::new(
                StoreCode::ArtifactPathInvalid.code(),
                StoreLocation::SealArtifactStream.location(),
                "stream belongs to another artifact root",
            )));
        }
        let material = (|| {
            let file = stream.file.as_mut().ok_or_else(|| {
                ArtifactStoreError::new(
                    SharedCode::ArtifactWriteFailed.code(),
                    StoreLocation::SealArtifactStream.location(),
                    "artifact stream is closed",
                )
            })?;
            file.sync_all().map_err(|error| {
                ArtifactStoreError::new(
                    StoreCode::ArtifactSyncFailed.code(),
                    StoreLocation::SyncArtifactTemp.location(),
                    error.to_string(),
                )
                .with_raw_os_error(error.raw_os_error())
            })?;
            file.rewind().map_err(|error| {
                ArtifactStoreError::new(
                    SharedCode::ArtifactVerifyFailed.code(),
                    StoreLocation::RewindArtifactTemp.location(),
                    error.to_string(),
                )
                .with_raw_os_error(error.raw_os_error())
            })?;
            ArtifactMaterial::read_from(file).map_err(|error| {
                ArtifactStoreError::new(
                    SharedCode::ArtifactVerifyFailed.code(),
                    StoreLocation::ReadArtifactForVerification.location(),
                    error.to_string(),
                )
                .with_raw_os_error(error.raw_os_error())
            })
        })()
        .map_err(|error| stream.fail(error))?;
        let written = std::mem::take(&mut stream.material).finish();
        if material.byte_count() != written.byte_count() || material.sha256() != written.sha256() {
            // #411 A36b: nothing is published yet, so only the stream's owner fails. #503
            // SEAL-KEEP: the staging file is kept in the store's quarantine for a person to read,
            // found by its size and SHA-256, which the failure carries; its bytes never.
            let mismatch = ArtifactStoreError::seal_mismatch(crate::ArtifactComparedBytes {
                written_bytes: written.byte_count(),
                staged_bytes: material.byte_count(),
                staged_sha256: material.sha256().to_owned(),
            })
            .with_capacity(stream.context.capacity.clone());
            stream.file.take();
            return Err(match self.quarantine_staging(&stream) {
                Ok(None) => mismatch,
                Ok(Some(left)) => mismatch.with_secondary(&left),
                Err(unkept) => cleanup_temp(&stream.temp_path, mismatch.with_secondary(&unkept)),
            });
        }
        let issued = self
            .artifacts
            .issue(
                stream.kind,
                stream.context.artifact_links.clone(),
                material,
                stream.context.created_at_unix_ms,
                stream.policy,
            )
            .map_err(|error| {
                stream.fail(ArtifactStoreError::new(
                    StoreCode::ArtifactIssueFailed.code(),
                    StoreLocation::SealArtifactStream.location(),
                    error.to_string(),
                ))
            })?;
        let path = safe_object_path(&self.root, issued.reference().object_key())
            .map_err(|error| stream.fail(error))?;
        let use_guard =
            crate::usage::publication_guard(&self.root, &issued.reference().project(true))
                .map_err(|error| stream.fail(error))?;
        let _writer = self.writer.lock().map_err(|_| {
            stream.fail(ArtifactStoreError::new(
                StoreCode::ArtifactWriterPoisoned.code(),
                StoreLocation::StoreArtifact.location(),
                "artifact writer lock is poisoned",
            ))
        })?;
        // Already-written bytes drain through the owner retained when this stream opened.
        let Some(admission) = stream.capacity.clone() else {
            stream.context.capacity = None;
            return Err(stream.fail(ArtifactStoreError::new(
                SharedCode::CapacityOwnerMissing.code(),
                StoreLocation::AdmitArtifactBytes.location(),
                "artifact writes require the committed capacity owner",
            )));
        };
        stream.context.capacity = Some(
            admission
                .decide(&path, 0)
                .map_err(|error| stream.fail(error))?,
        );
        stream.file.take();
        let publication = (|| {
            let parent = path.parent().ok_or_else(|| {
                ArtifactStoreError::new(
                    StoreCode::ArtifactPathInvalid.code(),
                    StoreLocation::StoreArtifact.location(),
                    "artifact object has no parent directory",
                )
            })?;
            fs::create_dir_all(parent).map_err(|error| {
                ArtifactStoreError::new(
                    StoreCode::ArtifactDirectoryFailed.code(),
                    StoreLocation::StoreArtifact.location(),
                    error.to_string(),
                )
            })?;
            publish_temp(&stream.temp_path, &path)
        })();
        if let Err(error) = publication {
            let error = stream.fail(error);
            return Err(self.report_failure(
                error,
                sink,
                &stream.context,
                &issued,
                ArtifactFailureStage::BeforePublication,
            ));
        }
        self.finish_publication(
            PreparedArtifact {
                _use_guard: use_guard,
                issued,
                path,
                context: stream.context,
            },
            sink,
        )
    }

    pub fn put(
        &self,
        request: ArtifactWriteRequest<'_>,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<StoredArtifact> {
        let bytes = request.bytes;
        let prepared = self.prepare(request)?;
        self.commit_prepared(prepared, bytes, sink)
    }

    /// Reserves store-issued artifact identity without publishing bytes or ledger events.
    ///
    /// Callers may use the projected reference to validate a larger transaction, then either
    /// abandon the preparation or commit it exactly once through `commit_prepared`.
    pub fn prepare(
        &self,
        request: ArtifactWriteRequest<'_>,
    ) -> ArtifactStoreResult<PreparedArtifact> {
        let issued = self
            .artifacts
            .issue(
                request.kind,
                request.context.artifact_links.clone(),
                request.bytes,
                request.context.created_at_unix_ms,
                request.policy,
            )
            .map_err(|error| {
                ArtifactStoreError::new(
                    StoreCode::ArtifactIssueFailed.code(),
                    StoreLocation::StoreArtifact.location(),
                    error.to_string(),
                )
            })?;
        let path = safe_object_path(&self.root, issued.reference().object_key())?;
        let use_guard =
            crate::usage::publication_guard(&self.root, &issued.reference().project(true))?;
        Ok(PreparedArtifact {
            _use_guard: use_guard,
            issued,
            path,
            context: request.context,
        })
    }

    /// Publishes bytes and ledger events for one previously prepared artifact.
    pub fn commit_prepared(
        &self,
        mut prepared: PreparedArtifact,
        bytes: &[u8],
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<StoredArtifact> {
        let _writer = self.writer.lock().map_err(|_| {
            ArtifactStoreError::new(
                StoreCode::ArtifactWriterPoisoned.code(),
                StoreLocation::StoreArtifact.location(),
                "artifact writer lock is poisoned",
            )
        })?;
        verify_bytes(bytes, prepared.issued.reference())?;

        if let Err(error) = admit_bytes(
            self.capacity.get().map(Arc::as_ref),
            &mut prepared.context,
            &prepared.path,
            bytes.len() as u64,
        ) {
            return Err(self.report_failure(
                error,
                sink,
                &prepared.context,
                &prepared.issued,
                ArtifactFailureStage::BeforePublication,
            ));
        }

        let result = self.write_and_verify(bytes, &prepared.path, prepared.issued.reference());
        if let Err(error) = result {
            return Err(self.report_failure(
                error,
                sink,
                &prepared.context,
                &prepared.issued,
                ArtifactFailureStage::BeforePublication,
            ));
        }

        self.finish_publication(prepared, sink)
    }

    fn finish_publication(
        &self,
        prepared: PreparedArtifact,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<StoredArtifact> {
        // Publication is the retention boundary: an append error can be reported
        // after the ledger has already committed a reference to this object.
        if let Err(error) = self.append_event(
            sink,
            &prepared.context,
            EventSeverity::Info,
            ArtifactPayloadDraft::created(AuditInput::new()),
            Some(prepared.issued.clone()),
        ) {
            return Err(self.report_failure(
                error,
                sink,
                &prepared.context,
                &prepared.issued,
                ArtifactFailureStage::CreatedRecord,
            ));
        }

        if let Err(error) = verify_file(&prepared.path, prepared.issued.reference()) {
            // Both callers still hold the writer and publication guards. Only a
            // successful rename gives this attempt ownership of the temporary path.
            let rollback = temporary_path(&prepared.path).and_then(|temp_path| {
                publish_temp(&prepared.path, &temp_path)?;
                Ok(temp_path)
            });
            let error = match rollback {
                Ok(temp_path) => cleanup_temp(&temp_path, error),
                Err(rollback_error) => error.with_secondary(&rollback_error),
            };
            return Err(self.report_failure(
                error,
                sink,
                &prepared.context,
                &prepared.issued,
                ArtifactFailureStage::PublishedVerification,
            ));
        }

        if let Err(error) = self.append_event(
            sink,
            &prepared.context,
            EventSeverity::Info,
            ArtifactPayloadDraft::verified(AuditInput::new()),
            Some(prepared.issued.clone()),
        ) {
            return Err(self.report_failure(
                error,
                sink,
                &prepared.context,
                &prepared.issued,
                ArtifactFailureStage::VerifiedRecord,
            ));
        }

        Ok(StoredArtifact {
            issued: prepared.issued,
            path: prepared.path,
        })
    }

    pub fn read_verified(&self, reference: &ArtifactReference) -> ArtifactStoreResult<Vec<u8>> {
        read_projected_verified(&self.root, &reference.project(true))
    }

    pub fn verify_recovery_reference(
        &self,
        projected: &ProjectedArtifactReference,
    ) -> ArtifactStoreResult<VerifiedArtifactReference> {
        open_projected_stream(&self.root, projected)?
            .finish()
            .map_err(|error| {
                if error.code() == StoreCode::ArtifactHashMismatch.as_str() {
                    ArtifactStoreError::new(
                        SharedCode::ArtifactVerifyFailed.code(),
                        StoreLocation::VerifyRecoveryArtifact.location(),
                        error.detail(),
                    )
                    .with_secondary(&error)
                } else {
                    error
                }
            })
    }

    fn write_and_verify(
        &self,
        bytes: &[u8],
        final_path: &Path,
        reference: &ArtifactReference,
    ) -> ArtifactStoreResult<()> {
        let parent = final_path.parent().ok_or_else(|| {
            ArtifactStoreError::new(
                StoreCode::ArtifactPathInvalid.code(),
                StoreLocation::StoreArtifact.location(),
                "artifact object has no parent directory",
            )
        })?;
        fs::create_dir_all(parent).map_err(|error| {
            ArtifactStoreError::new(
                StoreCode::ArtifactDirectoryFailed.code(),
                StoreLocation::StoreArtifact.location(),
                error.to_string(),
            )
            .with_raw_os_error(error.raw_os_error())
        })?;
        if final_path.exists() {
            return Err(ArtifactStoreError::new(
                StoreCode::ArtifactCollision.code(),
                StoreLocation::StoreArtifact.location(),
                "artifact object key already exists",
            ));
        }

        let temp_path = temporary_path(final_path)?;
        let write_result = write_synced(&temp_path, bytes)
            .and_then(|()| verify_file(&temp_path, reference))
            .and_then(|()| publish_temp(&temp_path, final_path));
        if let Err(error) = write_result {
            return Err(cleanup_temp(&temp_path, error));
        }
        Ok(())
    }

    fn append_event(
        &self,
        sink: &mut dyn ArtifactEventSink,
        context: &ArtifactWriteContext,
        severity: EventSeverity,
        payload: ArtifactPayloadDraft,
        artifact: Option<StoreIssuedArtifact>,
    ) -> ArtifactStoreResult<()> {
        let draft = EventDraft::new(
            self.events.mint_event_id().map_err(|error| {
                ArtifactStoreError::new(
                    SharedCode::EventIssuerFailed.code(),
                    StoreLocation::AppendArtifactEvent.location(),
                    error.to_string(),
                )
            })?,
            context.created_at_unix_ms,
            severity,
            EventOrigin::new(
                EventSource::System,
                OriginModule::ArtifactStore,
                EventActor::System,
            ),
            context.event_links.clone(),
            payload.into(),
        )
        .with_artifacts(artifact.into_iter().collect());
        sink.append(draft)
    }

    fn report_failure(
        &self,
        error: ArtifactStoreError,
        sink: &mut dyn ArtifactEventSink,
        context: &ArtifactWriteContext,
        issued: &StoreIssuedArtifact,
        stage: ArtifactFailureStage,
    ) -> ArtifactStoreError {
        let error = error.with_capacity(context.capacity.clone());
        let payload = ArtifactPayloadDraft::persistence_failed(
            error.failure_draft(*issued.reference().artifact_id(), stage),
            AuditInput::new(),
        );
        match self.append_event(sink, context, EventSeverity::Error, payload, None) {
            Ok(()) => error,
            Err(event_error) => error.with_secondary(&event_error),
        }
    }

    /// #503 SEAL-KEEP: moves the staging file of `stream`, whose seal read back other bytes than
    /// it wrote, into the quarantine below the store's root ([`SEAL_QUARANTINE_DIRECTORY`]), named
    /// after the next sequence and the staging file, then removes the oldest files the quarantine
    /// keeps beyond [`SEAL_QUARANTINE_LIMIT`]. The quarantine is outside the object folder: no
    /// verification, retention, cleanup or capacity decision of published artifacts reads it,
    /// and nothing of it is recorded but the failure's size and digest. `Ok(None)`: kept within
    /// the bound; `Ok(Some(_))`: kept, an older file not removed; `Err(_)`: not moved, the file
    /// still at its staging path. Either failure is a non-fatal `artifact_quarantine_failed`.
    fn quarantine_staging(
        &self,
        stream: &ArtifactStream,
    ) -> ArtifactStoreResult<Option<ArtifactStoreError>> {
        let unkept = |detail: String, error: Option<&std::io::Error>| {
            quarantine_failed(StoreLocation::SealArtifactQuarantine, detail, error)
        };
        let _writer = self
            .writer
            .lock()
            .map_err(|_| unkept("artifact writer lock is poisoned".to_owned(), None))?;
        let directory = self.root.join(SEAL_QUARANTINE_DIRECTORY);
        fs::create_dir_all(&directory).map_err(|error| unkept(error.to_string(), Some(&error)))?;
        let mut kept = Vec::new();
        for entry in
            fs::read_dir(&directory).map_err(|error| unkept(error.to_string(), Some(&error)))?
        {
            let entry = entry.map_err(|error| unkept(error.to_string(), Some(&error)))?;
            if let Some(sequence) = entry.file_name().to_str().and_then(quarantine_sequence) {
                kept.push((sequence, entry.path()));
            }
        }
        let sequence = kept
            .iter()
            .map(|(sequence, _)| *sequence)
            .max()
            .map_or(1, |last| last.saturating_add(1));
        let staging = stream
            .temp_path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .ok_or_else(|| {
                unkept(
                    "artifact staging filename is not valid UTF-8".to_owned(),
                    None,
                )
            })?;
        let target = directory.join(format!(
            "{sequence:020}{SEAL_QUARANTINE_MARK}{}.{}",
            staging.trim_start_matches('.'),
            stream.kind.extension()
        ));
        fs::rename(&stream.temp_path, &target)
            .map_err(|error| unkept(error.to_string(), Some(&error)))?;
        kept.push((sequence, target));
        kept.sort();
        let excess = kept.len().saturating_sub(SEAL_QUARANTINE_LIMIT);
        let mut left = None;
        for (_, path) in kept.iter().take(excess) {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) if left.is_none() => {
                    left = Some(quarantine_failed(
                        StoreLocation::CleanupArtifactQuarantine,
                        error.to_string(),
                        Some(&error),
                    ));
                }
                Err(_) => {}
            }
        }
        Ok(left)
    }
}

/// #503 SEAL-KEEP: the folder below the store's root where a stream whose seal read back other
/// bytes than it wrote leaves its staging file, for a person to read.
const SEAL_QUARANTINE_DIRECTORY: &str = "seal-quarantine";
/// #503 SEAL-KEEP: how many staging files the quarantine keeps; a new one removes the oldest.
const SEAL_QUARANTINE_LIMIT: usize = 8;
/// #503 SEAL-KEEP: what follows the 20-digit sequence of a quarantined file's name, before the
/// name of the staging file it was and its kind's extension.
const SEAL_QUARANTINE_MARK: &str = ".quarantined.";

/// #503 SEAL-KEEP: the sequence of a file the quarantine wrote, from its name; `None` for any
/// other name, which the quarantine never counts or removes.
fn quarantine_sequence(name: &str) -> Option<u64> {
    let (digits, rest) = name.split_at_checked(20)?;
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) || !rest.starts_with(SEAL_QUARANTINE_MARK)
    {
        return None;
    }
    digits.parse().ok()
}

/// #503 SEAL-KEEP: a step of the quarantine that failed at `operation`, which leaves the seal's
/// mismatch non-fatal.
fn quarantine_failed(
    operation: StoreLocation,
    detail: String,
    error: Option<&std::io::Error>,
) -> ArtifactStoreError {
    let failure = ArtifactStoreError::new(
        StoreCode::ArtifactQuarantineFailed.code(),
        operation.location(),
        detail,
    )
    .non_fatal();
    match error {
        Some(error) => failure.with_io_error(error),
        None => failure,
    }
}

fn admit_bytes(
    admission: Option<&dyn ArtifactCapacityAdmission>,
    context: &mut ArtifactWriteContext,
    path: &Path,
    bytes: u64,
) -> ArtifactStoreResult<()> {
    let Some(admission) = admission else {
        context.capacity = None;
        return Err(ArtifactStoreError::new(
            SharedCode::CapacityOwnerMissing.code(),
            StoreLocation::AdmitArtifactBytes.location(),
            "artifact writes require the committed capacity owner",
        ));
    };
    let mut decision = admission.decide(path, bytes)?;
    if context
        .bound_volume
        .as_ref()
        .is_some_and(|bound| decision.target_volume.as_ref() != Some(bound))
    {
        decision.admission_result = actingcommand_contract::CapacityAdmissionOutcome::Unknown;
        decision.reason = actingcommand_contract::CapacityAdmissionReason::BindingChanged;
    }
    if context.bound_volume.is_none() {
        context.bound_volume = decision.target_volume.clone();
    }
    let allowed = decision.admission_result.allows()
        || matches!(context.write_class, ArtifactWriteClass::Drain);
    context.capacity = Some(decision.clone());
    if !allowed {
        return Err(ArtifactStoreError::capacity_refused(decision));
    }
    Ok(())
}

/// A bounded reader whose bytes remain provisional until `finish` verifies the entire object.
/// Consumers must obtain their reference from the ledger and enforce its privacy policy.
#[must_use = "finish the reader before treating any streamed bytes as verified"]
pub struct ArtifactReader {
    file: File,
    _use_guard: ArtifactUseGuard,
    reference: ProjectedArtifactReference,
    /// The opened file below the store root: the object key, or its `kept\` path.
    relative: PathBuf,
    material: ArtifactMaterialAccumulator,
    verified: Option<VerifiedArtifactReference>,
    failure: Option<ArtifactStoreError>,
}

impl ArtifactReader {
    /// Workflow #375 R5d: the file this reader opened, relative to the store root: the object
    /// key, or the `kept\<date>\<leaf>\<file>` path of a frame the cleaner moved.
    pub fn resolved_relative_path(&self) -> &Path {
        &self.relative
    }

    pub fn read_chunk(&mut self, buffer: &mut [u8]) -> ArtifactStoreResult<usize> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        if buffer.is_empty() || self.verified.is_some() {
            return Ok(0);
        }
        let result = self.read_next(buffer);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    fn read_next(&mut self, buffer: &mut [u8]) -> ArtifactStoreResult<usize> {
        let remaining = self
            .reference
            .byte_count
            .saturating_sub(self.material.byte_count());
        let limit = usize::try_from(remaining.saturating_add(1))
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        let count = self.file.read(&mut buffer[..limit]).map_err(|error| {
            ArtifactStoreError::new(
                SharedCode::ArtifactReadFailed.code(),
                StoreLocation::ReadProjectedArtifact.location(),
                error.to_string(),
            )
            .with_io_error(&error)
        })?;
        self.material.update(&buffer[..count]).map_err(|error| {
            ArtifactStoreError::new(
                SharedCode::ArtifactVerifyFailed.code(),
                StoreLocation::ReadProjectedArtifact.location(),
                error.to_string(),
            )
        })?;
        if self.material.byte_count() > self.reference.byte_count {
            return Err(ArtifactStoreError::new(
                StoreCode::ArtifactHashMismatch.code(),
                StoreLocation::VerifyProjectedArtifact.location(),
                "artifact exceeds its published byte count",
            ));
        }
        if count == 0 {
            let material = std::mem::take(&mut self.material).finish();
            verify_projected_material(&material, &self.reference)?;
            self.verified = Some(
                ArtifactStoreIssuer::new()
                    .map_err(|error| {
                        ArtifactStoreError::new(
                            StoreCode::ArtifactIssuerFailed.code(),
                            StoreLocation::VerifyProjectedReadOnly.location(),
                            error.to_string(),
                        )
                    })?
                    .verify_existing_material(self.reference.clone(), material)
                    .map_err(|error| {
                        ArtifactStoreError::new(
                            SharedCode::ArtifactVerifyFailed.code(),
                            StoreLocation::VerifyProjectedReadOnly.location(),
                            error.to_string(),
                        )
                    })?,
            );
        }
        Ok(count)
    }

    /// Drains the remaining bytes in bounded chunks and returns authority only after full validation.
    pub fn finish(mut self) -> ArtifactStoreResult<VerifiedArtifactReference> {
        let mut buffer = [0_u8; 65_536];
        while self.read_chunk(&mut buffer)? != 0 {}
        self.verified.ok_or_else(|| {
            ArtifactStoreError::new(
                SharedCode::ArtifactVerifyFailed.code(),
                StoreLocation::VerifyProjectedReadOnly.location(),
                "artifact did not reach a verified EOF",
            )
        })
    }

    /// Returns all bytes only after verified EOF, within the caller's allocation and time bounds.
    /// The deadline is cooperative around synchronous reads; it does not cancel system I/O.
    pub fn read_verified_complete(
        mut self,
        max_material_bytes: usize,
        deadline: Instant,
    ) -> ArtifactStoreResult<(VerifiedArtifactReference, Vec<u8>)> {
        material_read_deadline(deadline)?;
        let limit_error = ArtifactStoreError::read_material_limit_exceeded;
        let expected_length = usize::try_from(self.reference.byte_count)
            .ok()
            .filter(|length| {
                max_material_bytes > 0
                    && max_material_bytes <= isize::MAX as usize
                    && *length <= max_material_bytes
            })
            .ok_or_else(limit_error)?;
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 65_536];
        loop {
            material_read_deadline(deadline)?;
            let count = self.read_chunk(&mut buffer)?;
            material_read_deadline(deadline)?;
            if count == 0 {
                break;
            }
            let next_length = bytes
                .len()
                .checked_add(count)
                .filter(|length| *length <= expected_length)
                .ok_or_else(limit_error)?;
            if next_length > bytes.capacity() {
                let capacity = bytes
                    .capacity()
                    .checked_mul(2)
                    .unwrap_or(max_material_bytes)
                    .clamp(next_length, max_material_bytes);
                bytes
                    .try_reserve_exact(capacity - bytes.len())
                    .map_err(|error| {
                        ArtifactStoreError::new(
                            StoreCode::ArtifactReadAllocationFailed.code(),
                            StoreLocation::ReadProjectedArtifactComplete.location(),
                            error.to_string(),
                        )
                    })?;
                if bytes.capacity() > max_material_bytes {
                    return Err(limit_error());
                }
            }
            bytes.extend_from_slice(&buffer[..count]);
        }
        let verified = self.finish()?;
        material_read_deadline(deadline)?;
        if bytes.len() != expected_length {
            return Err(ArtifactStoreError::new(
                SharedCode::ArtifactVerifyFailed.code(),
                StoreLocation::ReadProjectedArtifactComplete.location(),
                "complete material length differs from its verified reference",
            ));
        }
        Ok((verified, bytes))
    }

    /// Retains only the selected range. No byte leaves this reader before verified EOF.
    pub fn read_verified_range(
        mut self,
        offset: u64,
        requested_length: u32,
        deadline: Instant,
    ) -> ArtifactStoreResult<VerifiedArtifactRange> {
        let end = offset
            .checked_add(u64::from(requested_length))
            .filter(|_| {
                offset < self.reference.byte_count
                    && (1..=actingcommand_contract::MAX_RUNTIME_MATERIAL_CHUNK_BYTES)
                        .contains(&requested_length)
            })
            .ok_or_else(|| {
                ArtifactStoreError::new(
                    SharedCode::ArtifactReadRangeInvalid.code(),
                    ContractLocation::ReadProjectedArtifactRange.location(),
                    "range exceeds its committed material identity",
                )
            })?
            .min(self.reference.byte_count);
        let mut bytes = Vec::with_capacity((end - offset) as usize);
        let mut buffer = [0_u8; 65_536];
        let mut position = 0_u64;
        loop {
            material_read_deadline(deadline)?;
            let count = self.read_chunk(&mut buffer)?;
            material_read_deadline(deadline)?;
            if count == 0 {
                break;
            }
            let next = position.checked_add(count as u64).ok_or_else(|| {
                ArtifactStoreError::new(
                    SharedCode::ArtifactReadRangeInvalid.code(),
                    ContractLocation::ReadProjectedArtifactRange.location(),
                    "read position overflow",
                )
            })?;
            let selected_start = offset.max(position);
            let selected_end = end.min(next);
            if selected_start < selected_end {
                bytes.extend_from_slice(
                    &buffer
                        [(selected_start - position) as usize..(selected_end - position) as usize],
                );
            }
            position = next;
        }
        let verified = self.finish()?;
        material_read_deadline(deadline)?;
        Ok(VerifiedArtifactRange {
            verified,
            offset,
            bytes,
        })
    }

    /// Retains every byte from offset 0 through the same verified-EOF path as
    /// `read_verified_range`. The caller bounds the object size it is willing to hold.
    pub fn read_verified_all(
        mut self,
        deadline: Instant,
    ) -> ArtifactStoreResult<VerifiedArtifactRange> {
        let mut bytes = Vec::new();
        let mut buffer = [0_u8; 65_536];
        loop {
            material_read_deadline(deadline)?;
            let count = self.read_chunk(&mut buffer)?;
            material_read_deadline(deadline)?;
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..count]);
        }
        let verified = self.finish()?;
        material_read_deadline(deadline)?;
        Ok(VerifiedArtifactRange {
            verified,
            offset: 0,
            bytes,
        })
    }
}

pub struct VerifiedArtifactRange {
    verified: VerifiedArtifactReference,
    offset: u64,
    bytes: Vec<u8>,
}

impl VerifiedArtifactRange {
    pub fn into_parts(self) -> (VerifiedArtifactReference, u64, Vec<u8>) {
        (self.verified, self.offset, self.bytes)
    }
}

fn material_read_deadline(deadline: Instant) -> ArtifactStoreResult<()> {
    if Instant::now() >= deadline {
        return Err(ArtifactStoreError::read_budget_exceeded());
    }
    Ok(())
}

impl Read for ArtifactReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.read_chunk(buffer).map_err(std::io::Error::other)
    }
}

/// Opens an immutable ledger-referenced object without taking a writer lock or repairing files.
/// Opening or reading a prefix does not verify it; the caller must complete `finish`.
pub fn open_projected_stream(
    root: impl AsRef<Path>,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<ArtifactReader> {
    reference.validate().map_err(|error| {
        ArtifactStoreError::new(
            SharedCode::ArtifactReferenceInvalid.code(),
            StoreLocation::ReadProjectedArtifact.location(),
            error.to_string(),
        )
    })?;
    let object_key = reference.object_key().ok_or_else(|| {
        ArtifactStoreError::new(
            SharedCode::ArtifactObjectKeyMissing.code(),
            StoreLocation::ReadProjectedArtifact.location(),
            "projected artifact reference does not include an object key",
        )
    })?;
    let root = root.as_ref().canonicalize().map_err(|error| {
        ArtifactStoreError::new(
            StoreCode::ArtifactRootFailed.code(),
            StoreLocation::ReadProjectedArtifact.location(),
            error.to_string(),
        )
        .with_io_error(&error)
    })?;
    let path = safe_object_path(&root, object_key)?;
    // Workflow #375 R5d: the cleaner holds a frame for a moment while it removes or moves it,
    // so a busy open (os error 32 or 33, or a held lock) is retried, the original path and
    // then the kept lookup, up to 3 times 20 ms apart.
    let mut retries = 0;
    loop {
        match open_material(&root, reference, object_key, &path) {
            Err(error) if error.is_busy() && retries < READ_BUSY_RETRIES => {
                retries += 1;
                std::thread::sleep(READ_BUSY_PAUSE);
            }
            opened => return opened,
        }
    }
}

const READ_BUSY_RETRIES: u32 = 3;
const READ_BUSY_PAUSE: std::time::Duration = std::time::Duration::from_millis(20);

/// The object at its key, or else (Workflow #375 R5d) the frame the cleaner moved into
/// `kept\`, found by its artifact id. A frame in neither place is `artifact_read_failed`
/// with `NotFound`, which readers report as missing.
fn open_material(
    root: &Path,
    reference: &ProjectedArtifactReference,
    object_key: &str,
    path: &Path,
) -> ArtifactStoreResult<ArtifactReader> {
    let read_failed = |error: std::io::Error| {
        ArtifactStoreError::new(
            SharedCode::ArtifactReadFailed.code(),
            StoreLocation::ReadProjectedArtifact.location(),
            error.to_string(),
        )
        .with_io_error(&error)
    };
    let (file, relative) = match File::open(path) {
        Ok(file) => (file, PathBuf::from(object_key)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let object_file = Path::new(object_key)
                .file_name()
                .and_then(std::ffi::OsStr::to_str);
            let kept = match object_file {
                Some(object_file) => crate::kept::find(root, object_file)?,
                None => None,
            };
            let Some(kept) = kept else {
                return Err(read_failed(error));
            };
            match File::open(&kept) {
                Ok(file) => {
                    let relative = kept
                        .strip_prefix(root)
                        .map_err(|_| {
                            ArtifactStoreError::new(
                                StoreCode::ArtifactPathInvalid.code(),
                                StoreLocation::ReadProjectedArtifact.location(),
                                "kept frame outside the store root",
                            )
                        })?
                        .to_path_buf();
                    (file, relative)
                }
                // Gone since the lookup: the frame is missing.
                Err(kept_error) if kept_error.kind() == std::io::ErrorKind::NotFound => {
                    if let Some(object_file) = object_file {
                        crate::kept::forget(root, object_file);
                    }
                    return Err(read_failed(error));
                }
                Err(kept_error) => return Err(read_failed(kept_error)),
            }
        }
        Err(error) => return Err(read_failed(error)),
    };
    let use_guard = crate::usage::reader_guard(root, reference, &file)?;
    Ok(ArtifactReader {
        file,
        _use_guard: use_guard,
        reference: reference.clone(),
        relative,
        material: ArtifactMaterialAccumulator::default(),
        verified: None,
        failure: None,
    })
}

pub fn read_projected_verified(
    root: impl AsRef<Path>,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<Vec<u8>> {
    let mut reader = open_projected_stream(root, reference)?;
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 65_536];
    loop {
        let count = reader.read_chunk(&mut buffer)?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count]);
    }
    reader.finish()?;
    Ok(bytes)
}

pub fn verify_projected_read_only(
    root: impl AsRef<Path>,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<VerifiedArtifactReference> {
    open_projected_stream(root, reference)?.finish()
}

pub(crate) fn safe_object_path(
    root: &Path,
    object_key: impl AsRef<Path>,
) -> ArtifactStoreResult<PathBuf> {
    let relative = object_key.as_ref();
    if relative.is_absolute()
        || relative.components().any(|component| {
            !matches!(component, Component::Normal(_)) && !matches!(component, Component::CurDir)
        })
        || relative
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::Prefix(_)))
    {
        return Err(ArtifactStoreError::new(
            StoreCode::ArtifactPathInvalid.code(),
            StoreLocation::ResolveArtifactPath.location(),
            "artifact object key is not a safe relative path",
        ));
    }
    let path = root.join(relative);
    if !path.starts_with(root) || path == root {
        return Err(ArtifactStoreError::new(
            StoreCode::ArtifactPathInvalid.code(),
            StoreLocation::ResolveArtifactPath.location(),
            "artifact object key escapes the store root",
        ));
    }
    Ok(path)
}

fn temporary_path(final_path: &Path) -> ArtifactStoreResult<PathBuf> {
    let file_name = final_path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| {
            ArtifactStoreError::new(
                StoreCode::ArtifactPathInvalid.code(),
                StoreLocation::CreateArtifactTempPath.location(),
                "artifact filename is not valid UTF-8",
            )
        })?;
    let nonce = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
    Ok(final_path.with_file_name(format!(
        ".{file_name}.partial-{}-{nonce}",
        std::process::id()
    )))
}

fn write_synced(path: &Path, bytes: &[u8]) -> ArtifactStoreResult<()> {
    write_synced_with(path, bytes, File::sync_all)
}

fn write_synced_with(
    path: &Path,
    bytes: &[u8],
    sync: impl FnOnce(&File) -> std::io::Result<()>,
) -> ArtifactStoreResult<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            ArtifactStoreError::new(
                SharedCode::ArtifactWriteFailed.code(),
                StoreLocation::CreateArtifactTemp.location(),
                error.to_string(),
            )
            .with_raw_os_error(error.raw_os_error())
        })?;
    file.write_all(bytes).map_err(|error| {
        ArtifactStoreError::new(
            SharedCode::ArtifactWriteFailed.code(),
            StoreLocation::WriteArtifactTemp.location(),
            error.to_string(),
        )
        .with_raw_os_error(error.raw_os_error())
    })?;
    sync(&file).map_err(|error| {
        ArtifactStoreError::new(
            StoreCode::ArtifactSyncFailed.code(),
            StoreLocation::SyncArtifactTemp.location(),
            error.to_string(),
        )
        .with_raw_os_error(error.raw_os_error())
    })
}

fn publish_temp(temp_path: &Path, final_path: &Path) -> ArtifactStoreResult<()> {
    // Runtime owns one artifact-store writer per state root; the store mutex makes this
    // no-overwrite check and same-filesystem rename indivisible relative to its writers.
    if final_path.exists() {
        return Err(ArtifactStoreError::new(
            StoreCode::ArtifactCollision.code(),
            StoreLocation::PublishArtifact.location(),
            "artifact object key already exists",
        ));
    }
    publish_temp_with(temp_path, final_path, |from, to| fs::rename(from, to))
}

fn publish_temp_with(
    temp_path: &Path,
    final_path: &Path,
    rename: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> ArtifactStoreResult<()> {
    rename(temp_path, final_path).map_err(|error| {
        ArtifactStoreError::new(
            StoreCode::ArtifactPublishFailed.code(),
            StoreLocation::PublishArtifact.location(),
            error.to_string(),
        )
        .with_raw_os_error(error.raw_os_error())
    })
}

fn verify_file(path: &Path, reference: &ArtifactReference) -> ArtifactStoreResult<()> {
    let mut file = File::open(path).map_err(|error| {
        ArtifactStoreError::new(
            SharedCode::ArtifactVerifyFailed.code(),
            StoreLocation::OpenArtifactForVerification.location(),
            error.to_string(),
        )
    })?;
    let material = ArtifactMaterial::read_from(&mut file).map_err(|error| {
        ArtifactStoreError::new(
            SharedCode::ArtifactVerifyFailed.code(),
            StoreLocation::ReadArtifactForVerification.location(),
            error.to_string(),
        )
    })?;
    if material.byte_count() != reference.byte_count() || material.sha256() != reference.sha256() {
        return Err(ArtifactStoreError::new(
            StoreCode::ArtifactHashMismatch.code(),
            StoreLocation::VerifyArtifact.location(),
            "artifact byte count or SHA-256 does not match issued metadata",
        ));
    }
    Ok(())
}

fn verify_projected_material(
    material: &ArtifactMaterial,
    reference: &ProjectedArtifactReference,
) -> ArtifactStoreResult<()> {
    if material.byte_count() != reference.byte_count() || material.sha256() != reference.sha256() {
        return Err(ArtifactStoreError::new(
            StoreCode::ArtifactHashMismatch.code(),
            StoreLocation::VerifyProjectedArtifact.location(),
            "artifact byte count or SHA-256 does not match projected metadata",
        ));
    }
    Ok(())
}

fn verify_bytes(bytes: &[u8], reference: &ArtifactReference) -> ArtifactStoreResult<()> {
    let byte_count = u64::try_from(bytes.len()).map_err(|_| {
        ArtifactStoreError::new(
            SharedCode::ArtifactVerifyFailed.code(),
            StoreLocation::VerifyArtifact.location(),
            "artifact byte count exceeds u64",
        )
    })?;
    if byte_count != reference.byte_count() || canonical_sha256(bytes) != reference.sha256() {
        return Err(ArtifactStoreError::new(
            StoreCode::ArtifactHashMismatch.code(),
            StoreLocation::VerifyArtifact.location(),
            "artifact byte count or SHA-256 does not match issued metadata",
        ));
    }
    Ok(())
}

pub(crate) fn canonical_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut value = String::with_capacity(71);
    value.push_str("sha256:");
    for byte in digest {
        use std::fmt::Write as _;
        write!(value, "{byte:02x}").expect("writing to a String cannot fail");
    }
    value
}

fn cleanup_temp(path: &Path, error: ArtifactStoreError) -> ArtifactStoreError {
    cleanup_path(path, StoreLocation::CleanupArtifactTemp.location(), error)
}

fn cleanup_path(path: &Path, operation: Location, error: ArtifactStoreError) -> ArtifactStoreError {
    match fs::remove_file(path) {
        Ok(()) => error,
        Err(remove_error) if remove_error.kind() == std::io::ErrorKind::NotFound => error,
        Err(remove_error) => error.with_secondary(
            &ArtifactStoreError::new(
                StoreCode::ArtifactCleanupFailed.code(),
                operation,
                remove_error.to_string(),
            )
            .with_raw_os_error(remove_error.raw_os_error()),
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use actingcommand_contract::{
        ArtifactKind, ArtifactProducer, ArtifactRedactionState, EventType, IssuedCorrelationId,
        IssuedFrameId, IssuedRunId, RetentionClass, SanitizationError, SecretField,
        SecretFingerprinter, Sha256Fingerprint,
    };

    #[derive(Default)]
    pub(crate) struct RecordingSink {
        pub(crate) capacity_root: Option<std::path::PathBuf>,
        pub(crate) capacity_limit: Option<u64>,
        pub(crate) capacity_fact:
            std::sync::OnceLock<actingcommand_contract::CapacityFactReference>,
        pub(crate) event_types: Vec<EventType>,
        pub(crate) references: Vec<ArtifactReference>,
        pub(crate) payloads: Vec<actingcommand_contract::EventPayload>,
        pub(crate) fail_at: Option<usize>,
        pub(crate) fail_artifact_created: bool,
        pub(crate) fail_next: Option<EventType>,
    }

    impl crate::ArtifactCapacityAdmission for RecordingSink {
        fn decide(
            &self,
            path: &std::path::Path,
            bytes: u64,
        ) -> ArtifactStoreResult<actingcommand_contract::CapacityDecision> {
            use actingcommand_contract::{CapacityAdmissionOutcome, CapacityAdmissionReason};
            let root = self.capacity_root.as_deref().ok_or_else(|| {
                ArtifactStoreError::fatal(
                    "fixture_capacity_unconfigured",
                    "fixture_capacity_admission",
                    "the existing fixture must name its admitted target root",
                )
            })?;
            let root = root.to_str().expect("fixture root is UTF-8");
            let path = path.to_str().expect("fixture target is UTF-8");
            let root = std::path::Path::new(root.strip_prefix(r"\\?\").unwrap_or(root));
            let path = std::path::Path::new(path.strip_prefix(r"\\?\").unwrap_or(path));
            let fact = self.capacity_fact.get_or_init(|| {
                let ids =
                    actingcommand_contract::IdentifierIssuer::new().expect("fixture identity");
                actingcommand_contract::CapacityFactReference {
                    event_id: *ids.mint_event_id().expect("capacity event").transport(),
                    sequence: 1,
                    owner_epoch: *ids.mint_owner_epoch().expect("capacity owner").transport(),
                    observed_at_unix_ms: 1,
                    observed_at_monotonic_ms: 0,
                }
            });
            let (outcome, reason) = if !path.starts_with(root)
                || path
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                (
                    CapacityAdmissionOutcome::Unknown,
                    CapacityAdmissionReason::BindingChanged,
                )
            } else if bytes > self.capacity_limit.unwrap_or(64 * 1024 * 1024) {
                (
                    CapacityAdmissionOutcome::HardPressure,
                    CapacityAdmissionReason::HardThreshold,
                )
            } else {
                (
                    CapacityAdmissionOutcome::Allowed,
                    CapacityAdmissionReason::FreshSample,
                )
            };
            Ok(actingcommand_contract::CapacityDecision {
                owner_epoch: fact.owner_epoch,
                decided_at_unix_ms: 1,
                decided_at_monotonic_ms: 0,
                requested_bytes: bytes,
                target_volume: Some("fixture-volume".to_owned()),
                admission_result: outcome,
                reason,
                fact: Some(fact.clone()),
            })
        }
    }

    impl ArtifactEventSink for RecordingSink {
        fn append(&mut self, draft: EventDraft) -> ArtifactStoreResult<()> {
            if self.fail_at == Some(self.event_types.len()) {
                return Err(ArtifactStoreError::fatal(
                    "injected_event_failure",
                    "append_event",
                    "injected event sink failure",
                ));
            }
            let sanitized = draft.sanitize(&TestFingerprinter).map_err(|error| {
                ArtifactStoreError::fatal(
                    "event_sanitize_failed",
                    "append_event",
                    error.to_string(),
                )
            })?;
            if self.fail_artifact_created && sanitized.event_type() == EventType::ArtifactCreated {
                return Err(ArtifactStoreError::fatal(
                    "injected_event_failure",
                    "test_sink",
                    "injected artifact-created failure",
                ));
            }
            if self.fail_next == Some(sanitized.event_type()) {
                self.fail_next = None;
                return Err(ArtifactStoreError::fatal(
                    "injected_event_failure",
                    "test_sink",
                    "injected evidence event failure",
                ));
            }
            self.event_types.push(sanitized.event_type());
            self.references.extend_from_slice(sanitized.artifacts());
            self.payloads.push(sanitized.payload().clone());
            Ok(())
        }
    }

    pub(crate) struct TestFingerprinter;

    impl SecretFingerprinter for TestFingerprinter {
        fn fingerprint(
            &self,
            _field: SecretField,
            original: &str,
        ) -> Result<Sha256Fingerprint, SanitizationError> {
            Sha256Fingerprint::new(format!("sha256:{}", "a".repeat(64)), original)
        }
    }

    #[test]
    fn prepared_artifact_has_no_material_or_event_until_committed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink::default();
        let prepared = store
            .prepare(request(b"prepared artifact bytes"))
            .expect("prepared artifact");
        let reference = prepared.reference().clone();

        assert!(sink.event_types.is_empty());
        assert!(material_files(temp.path()).is_empty());

        let stored = store
            .commit_prepared(prepared, b"prepared artifact bytes", &mut sink)
            .expect("committed artifact");
        assert_eq!(stored.reference(), &reference);
        assert_eq!(
            sink.event_types,
            [EventType::ArtifactCreated, EventType::ArtifactVerified]
        );
    }

    #[test]
    fn prepared_artifact_rejects_different_bytes_before_publication() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink::default();
        let prepared = store
            .prepare(request(b"expected artifact bytes"))
            .expect("prepared artifact");

        let error = store
            .commit_prepared(prepared, b"different artifact bytes", &mut sink)
            .expect_err("mismatched prepared bytes");
        assert_eq!(error.code(), "artifact_hash_mismatch");
        assert!(sink.event_types.is_empty());
        assert!(material_files(temp.path()).is_empty());
    }

    #[test]
    fn put_atomically_writes_verifies_and_emits_created_then_verified() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink::default();
        let stored = store
            .put(request(b"trusted artifact bytes"), &mut sink)
            .expect("stored artifact");

        assert_eq!(
            fs::read(stored.path()).expect("stored bytes"),
            b"trusted artifact bytes"
        );
        assert!(stored.path().starts_with(store.root()));
        assert_eq!(
            sink.event_types,
            [EventType::ArtifactCreated, EventType::ArtifactVerified]
        );
        assert_eq!(stored.reference().kind(), ArtifactKind::CaptureFrame);
        assert_eq!(
            stored.reference().retention_class(),
            RetentionClass::DebugFull
        );

        let request = request(b"stream context");
        let expected_links = request.context.artifact_links.clone();
        let mut stream = store
            .begin_stream(
                ArtifactKind::DiagnosticJson,
                request.context,
                request.policy,
            )
            .expect("begin stream");
        let staging = stream.temp_path.clone();
        let mut stream_sink = RecordingSink::default();
        let mut expected_hash = Sha256::new();
        stream.append(b"\"").expect("open JSON string");
        expected_hash.update(b"\"");
        for index in 0..257 {
            let chunk = [b'a' + (index % 26) as u8; 4096];
            stream.append(&chunk[..17]).expect("partial chunk");
            stream.append(&chunk[17..]).expect("remaining chunk");
            expected_hash.update(chunk);
        }
        stream.append(b"\"").expect("close JSON string");
        expected_hash.update(b"\"");
        let expected_bytes = 257 * 4096 + 2;
        assert!(expected_bytes > 1_048_576);
        assert_eq!(
            fs::metadata(&staging).expect("staging metadata").len(),
            expected_bytes
        );
        assert!(stream_sink.event_types.is_empty());
        assert_eq!(material_files(temp.path()).len(), 2);

        let streamed = store
            .seal_stream(stream, &mut stream_sink)
            .expect("sealed stream");
        assert!(!staging.exists());
        assert_eq!(material_files(temp.path()).len(), 2);
        assert!(streamed.path().starts_with(store.root()));
        assert_eq!(streamed.reference().kind(), ArtifactKind::DiagnosticJson);
        assert_eq!(streamed.reference().byte_count(), expected_bytes);
        assert_eq!(
            streamed.reference().sha256(),
            format!("sha256:{:x}", expected_hash.finalize())
        );
        assert_eq!(
            stream_sink.event_types,
            [EventType::ArtifactCreated, EventType::ArtifactVerified]
        );
        assert_eq!(
            stream_sink.references,
            [streamed.reference().clone(), streamed.reference().clone()]
        );
        let expected = store
            .artifacts
            .issue(
                ArtifactKind::DiagnosticJson,
                expected_links,
                b"link comparison",
                1_752_147_200_000,
                request.policy,
            )
            .expect("comparison reference");
        assert_eq!(streamed.reference().run_id(), expected.reference().run_id());
        assert_eq!(
            streamed.reference().frame_id(),
            expected.reference().frame_id()
        );
        assert_eq!(
            streamed.reference().correlation_id(),
            expected.reference().correlation_id()
        );
        assert_ne!(
            streamed.reference().artifact_id(),
            stored.reference().artifact_id()
        );
        assert_eq!(
            store
                .verify_recovery_reference(&streamed.reference().project(true))
                .expect("stream recovery")
                .reference(),
            streamed.reference()
        );
    }

    #[test]
    fn projected_reference_reads_only_verified_artifact_bytes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink::default();
        let stored = store
            .put(request(b"trusted projected bytes"), &mut sink)
            .expect("stored artifact");
        let projected = stored.reference().project(true);

        assert_eq!(
            read_projected_verified(temp.path(), &projected).expect("read projected artifact"),
            b"trusted projected bytes"
        );

        let request = request(b"stream context");
        let mut stream = store
            .begin_stream(ArtifactKind::TextReport, request.context, request.policy)
            .expect("begin stream");
        let chunk = [b'v'; 4093];
        for _ in 0..257 {
            stream.append(&chunk).expect("stream chunk");
        }
        let streamed = store.seal_stream(stream, &mut sink).expect("sealed stream");
        let stream_reference = streamed.reference().project(true);
        let mut reader =
            open_projected_stream(temp.path(), &stream_reference).expect("open stream");
        let mut buffer = [0_u8; 997];
        let first = reader.read_chunk(&mut buffer).expect("first chunk");
        assert!(first > 0);
        assert!(buffer[..first].iter().all(|value| *value == b'v'));
        assert!(reader.verified.is_none());
        let mut total = first;
        loop {
            let count = reader.read_chunk(&mut buffer).expect("read chunk");
            if count == 0 {
                break;
            }
            assert!(buffer[..count].iter().all(|value| *value == b'v'));
            total += count;
        }
        assert_eq!(total, 257 * chunk.len());
        assert!(total > 1_048_576);
        assert_eq!(
            reader.finish().expect("complete verification").reference(),
            streamed.reference()
        );
        assert_eq!(
            verify_projected_read_only(temp.path(), &stream_reference)
                .expect("read-only verification")
                .reference(),
            streamed.reference()
        );

        let mut reader =
            open_projected_stream(temp.path(), &stream_reference).expect("open before corruption");
        reader.read_chunk(&mut buffer).expect("provisional prefix");
        assert!(reader.verified.is_none());
        drop(reader);
        let mut corrupt = OpenOptions::new()
            .write(true)
            .open(streamed.path())
            .expect("open tail");
        corrupt.seek(std::io::SeekFrom::End(-1)).expect("seek tail");
        corrupt.write_all(b"x").expect("corrupt same-length tail");
        drop(corrupt);
        let mut reader =
            open_projected_stream(temp.path(), &stream_reference).expect("open corrupt material");
        reader.read_chunk(&mut buffer).expect("provisional prefix");
        assert!(reader.verified.is_none());
        assert_eq!(
            reader
                .finish()
                .expect_err("corrupt tail cannot verify a prefix")
                .code(),
            "artifact_hash_mismatch"
        );

        fs::write(stored.path(), b"tampered projected bytes").expect("tamper artifact");
        assert_eq!(
            read_projected_verified(temp.path(), &projected)
                .expect_err("tampered artifact")
                .code(),
            "artifact_hash_mismatch"
        );
    }

    #[test]
    fn recovery_verifier_promotes_only_matching_persisted_artifacts() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink::default();
        let stored = store
            .put(request(b"durable recovery bytes"), &mut sink)
            .expect("stored artifact");
        let projected = stored.reference().project(true);

        let verified = store
            .verify_recovery_reference(&projected)
            .expect("verified recovery artifact");
        assert_eq!(verified.reference(), stored.reference());

        fs::write(stored.path(), b"tampered recovery bytes").expect("tamper artifact");
        assert_eq!(
            store
                .verify_recovery_reference(&projected)
                .expect_err("tampered recovery artifact")
                .code(),
            "artifact_verify_failed"
        );
    }

    #[test]
    fn projected_reference_without_safe_object_key_is_rejected() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink::default();
        let stored = store
            .put(request(b"trusted projected bytes"), &mut sink)
            .expect("stored artifact");
        let mut missing = stored.reference().project(true);
        missing.object_key = None;
        assert_eq!(
            read_projected_verified(temp.path(), &missing)
                .expect_err("missing object key")
                .code(),
            "artifact_object_key_missing"
        );

        let mut escaped = stored.reference().project(true);
        escaped.object_key = Some("../escape".to_string());
        assert_eq!(
            read_projected_verified(temp.path(), &escaped)
                .expect_err("escaped object key")
                .code(),
            "artifact_reference_invalid"
        );
    }

    #[test]
    fn empty_artifact_fails_before_any_event_or_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink::default();
        let error = store
            .put(request(b""), &mut sink)
            .expect_err("empty rejected");

        assert_eq!(error.code(), "artifact_issue_failed");
        assert!(error.is_fatal());
        assert!(sink.event_types.is_empty());
        assert!(!temp.path().join("artifacts").exists());
    }

    #[test]
    fn required_created_event_failure_preserves_published_file_and_returns_error() {
        // First red: Workflow #269, issuecomment-5576835769 (ARTIFACT-PERSIST-v2).
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink {
            fail_at: Some(0),
            ..RecordingSink::default()
        };
        let error = store
            .put(request(b"must not become success"), &mut sink)
            .expect_err("event failure");

        assert_eq!(error.code(), "injected_event_failure");
        assert_eq!(material_files(temp.path()).len(), 1);
        assert_eq!(
            fs::read(&material_files(temp.path())[0]).expect("published bytes"),
            b"must not become success"
        );
        assert!(
            error
                .native_detail()
                .text()
                .contains("secondary injected_event_failure during append_event")
        );

        let request = request(b"stream context");
        let mut stream = store
            .begin_stream(
                ArtifactKind::DiagnosticJson,
                request.context,
                request.policy,
            )
            .expect("begin stream");
        stream.append(b"{\"result\":").expect("first chunk");
        stream.append(b"\"complete\"}").expect("second chunk");
        let error = store
            .seal_stream(stream, &mut sink)
            .expect_err("stream created failure");
        assert_eq!(error.code(), "injected_event_failure");
        assert!(error.is_fatal());
        assert!(sink.event_types.is_empty());
        assert_eq!(material_files(temp.path()).len(), 2);
    }

    #[test]
    fn required_verified_event_failure_preserves_published_file_and_returns_error() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut sink = RecordingSink {
            fail_at: Some(1),
            ..RecordingSink::default()
        };
        let error = store
            .put(request(b"verified bytes"), &mut sink)
            .expect_err("verified event failure");

        assert_eq!(error.code(), "injected_event_failure");
        assert_eq!(sink.event_types, [EventType::ArtifactCreated]);
        assert_eq!(material_files(temp.path()).len(), 1);
        assert_eq!(
            store
                .read_verified(&sink.references[0])
                .expect("created reference remains readable"),
            b"verified bytes"
        );
        assert!(
            error
                .to_string()
                .contains("secondary injected_event_failure during append_event")
        );

        let request = request(b"stream context");
        let mut stream = store
            .begin_stream(
                ArtifactKind::DiagnosticJson,
                request.context,
                request.policy,
            )
            .expect("begin stream");
        stream.append(b"{\"result\":").expect("first chunk");
        stream.append(b"\"complete\"}").expect("second chunk");
        let mut stream_sink = RecordingSink {
            fail_at: Some(1),
            ..RecordingSink::default()
        };
        let error = store
            .seal_stream(stream, &mut stream_sink)
            .expect_err("stream verified failure");
        assert_eq!(error.code(), "injected_event_failure");
        assert!(error.is_fatal());
        assert_eq!(stream_sink.event_types, [EventType::ArtifactCreated]);
        assert_eq!(stream_sink.references.len(), 1);
        assert_eq!(material_files(temp.path()).len(), 2);
        assert_eq!(
            store
                .read_verified(&stream_sink.references[0])
                .expect("stream reference remains readable"),
            b"{\"result\":\"complete\"}"
        );
    }

    #[test]
    fn hash_mismatch_is_fatal() {
        let temp = tempfile::tempdir().expect("tempdir");
        let issuer = ArtifactStoreIssuer::new().expect("artifact issuer");
        let issued = issuer
            .issue(
                ArtifactKind::CaptureFrame,
                ArtifactLinksDraft::default(),
                b"expected",
                1_752_147_200_000,
                ArtifactIssuePolicy::new(
                    ArtifactProducer::ArtifactStore,
                    RetentionClass::Adaptive,
                    ArtifactRedactionState::NotRequired,
                ),
            )
            .expect("issued");
        let path = temp.path().join("corrupt.bin");
        fs::write(&path, b"different").expect("corrupt file");
        let error = verify_file(&path, issued.reference()).expect_err("mismatch");
        assert_eq!(error.code(), "artifact_hash_mismatch");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let prepared = store.prepare(request(b"expected")).expect("prepared");
        store
            .write_and_verify(b"expected", &prepared.path, prepared.reference())
            .expect("publish");
        let published = prepared.path.clone();
        fs::write(&published, b"different").expect("media corruption");
        let mut sink = RecordingSink::default();
        let error = store
            .finish_publication(prepared, &mut sink)
            .expect_err("post-publication verification");
        assert_eq!(error.code(), "artifact_hash_mismatch");
        assert!(error.is_fatal());
        assert!(!published.exists());
        assert_eq!(material_files(temp.path()), [path]);
        assert_eq!(
            sink.event_types,
            [
                EventType::ArtifactCreated,
                EventType::ArtifactVerificationFailed
            ]
        );
        assert_eq!(sink.references.len(), 1);
        let failure = sink.payloads[1]
            .artifact_failure()
            .expect("typed verification failure");
        assert_eq!(failure.stage, ArtifactFailureStage::PublishedVerification);
        // Ledger revision 3 (Workflow #378 A3): the failed step is the payload's outcome.
        assert_eq!(
            sink.payloads[1]
                .outcome()
                .expect("failure outcome")
                .code()
                .as_str(),
            error.code()
        );
    }

    // #411 A36b S1 (production 10-20 18:02:07 JST): a foreign write lands in an open stream's
    // staging file, so the bytes its seal reads back are not the bytes its writes reported. The
    // seal fails with `artifact_hash_mismatch` at `seal_artifact_stream`, a failure that does not
    // stop the Runtime, with the two byte counts it compared. Nothing is published, no event is
    // recorded and the staging file leaves its path. #503 SEAL-KEEP: it is kept in the store's
    // quarantine, the only file left (`seal_keep_*`).
    #[test]
    fn a36b_a_stream_whose_staging_file_changed_fails_its_seal_without_stopping_the_runtime() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let request = request(b"stream context");
        let mut stream = store
            .begin_stream(
                ArtifactKind::DiagnosticJson,
                request.context,
                request.policy,
            )
            .expect("begin stream");
        let written = b"{\"records\":[\n]}\n";
        stream.append(written).expect("the stream's own bytes");
        let staging = stream.temp_path.clone();
        let foreign = b"a foreign line\n";
        OpenOptions::new()
            .append(true)
            .open(&staging)
            .and_then(|mut file| file.write_all(foreign))
            .expect("a foreign write into the staging file");
        let mut sink = RecordingSink::default();

        let error = store
            .seal_stream(stream, &mut sink)
            .expect_err("the seal finds the foreign bytes");

        assert_eq!(error.code(), StoreCode::ArtifactHashMismatch.as_str());
        assert_eq!(
            error.operation(),
            StoreLocation::SealArtifactStream.as_str()
        );
        assert!(!error.is_fatal(), "{error}");
        let compared = error.compared_bytes().expect("the compared bytes");
        assert_eq!(compared.written_bytes, written.len() as u64);
        assert_eq!(
            compared.staged_bytes,
            (written.len() + foreign.len()) as u64
        );
        assert!(sink.event_types.is_empty());
        assert!(!staging.exists());
        assert_eq!(material_files(store.root()), quarantined(&store));
    }

    // ---- #503 SEAL-KEEP (0.12.123; production 12-03 06:19): a stream's seal that read back 124
    // bytes more than the stream wrote failed `artifact_hash_mismatch`, and the staging file that
    // held them was removed, so nobody could read what they were. Required: the store keeps the
    // staging file in its quarantine, at most eight of them, the oldest leaving first, found by
    // the size and digest the failure carries; the run's result does not change, and a seal that
    // matches leaves nothing there.

    /// The files the store's quarantine holds, oldest first.
    fn quarantined(store: &ArtifactStore) -> Vec<PathBuf> {
        let directory = store.root().join(SEAL_QUARANTINE_DIRECTORY);
        let Ok(entries) = fs::read_dir(&directory) else {
            return Vec::new();
        };
        let mut files = entries
            .map(|entry| entry.expect("quarantine entry").path())
            .collect::<Vec<_>>();
        files.sort();
        files
    }

    /// A store with the fixture's capacity owner.
    fn owned_store(temp: &tempfile::TempDir) -> ArtifactStore {
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        store
    }

    /// A diagnostic stream of `store` that wrote `written` and whose staging file then got
    /// `extra` more bytes through the stream's own handle, past the stream's count (as a library
    /// writing to a handle number the system gave the stream would); the stream's staging path.
    fn grown_stream(
        store: &ArtifactStore,
        written: &[u8],
        extra: &[u8],
    ) -> (ArtifactStream, PathBuf) {
        let request = request(b"stream context");
        let mut stream = store
            .begin_stream(
                ArtifactKind::DiagnosticJson,
                request.context,
                request.policy,
            )
            .expect("begin stream");
        stream.append(written).expect("the stream's own bytes");
        stream
            .file
            .as_mut()
            .expect("the stream's handle")
            .write_all(extra)
            .expect("bytes through the same handle");
        let staging = stream.temp_path.clone();
        (stream, staging)
    }

    // The staging file grew by bytes written through the stream's own handle: the seal fails
    // `artifact_hash_mismatch` at `seal_artifact_stream`, not fatal, nothing published or
    // recorded; the staging file is in the quarantine, named as quarantined after the staging
    // file it was, holding every byte, and its size and SHA-256 are the failure's staged bytes
    // and digest.
    #[test]
    fn seal_keep_a_staging_file_grown_through_its_handle_is_kept_with_its_size_and_digest() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = owned_store(&temp);
        let written = b"{\"records\":[\n]}\n";
        let extra = b"124 bytes or so of something else\n";
        let (stream, staging) = grown_stream(&store, written, extra);
        let staging_name = staging
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .expect("staging name")
            .trim_start_matches('.')
            .to_owned();
        let mut sink = RecordingSink::default();

        let error = store
            .seal_stream(stream, &mut sink)
            .expect_err("the seal finds the bytes the stream did not write");

        assert_eq!(error.code(), StoreCode::ArtifactHashMismatch.as_str());
        assert_eq!(
            error.operation(),
            StoreLocation::SealArtifactStream.as_str()
        );
        assert!(!error.is_fatal(), "{error}");
        assert!(sink.event_types.is_empty());
        assert!(!staging.exists());
        let [kept]: [PathBuf; 1] = quarantined(&store)
            .try_into()
            .expect("one quarantined file");
        let name = kept
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .expect("quarantined name");
        assert!(
            name.contains(SEAL_QUARANTINE_MARK) && name.contains(&staging_name),
            "{name} says it is quarantined and which stream's"
        );
        assert_eq!(material_files(store.root()), std::slice::from_ref(&kept));
        let bytes = fs::read(&kept).expect("the kept bytes");
        assert_eq!(bytes, [&written[..], &extra[..]].concat());
        let compared = error.compared_bytes().expect("the compared bytes");
        assert_eq!(compared.written_bytes, written.len() as u64);
        assert_eq!(compared.staged_bytes, bytes.len() as u64);
        assert_eq!(compared.staged_sha256, canonical_sha256(&bytes));
    }

    // Nine seals that mismatch: the quarantine keeps eight, the first one's file leaves when the
    // ninth comes, and the other eight stay.
    #[test]
    fn seal_keep_the_ninth_kept_file_pushes_out_the_first() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = owned_store(&temp);
        let mut kept = Vec::new();
        for _ in 0..9 {
            let (stream, _) = grown_stream(&store, b"{}", b"x");
            let error = store
                .seal_stream(stream, &mut RecordingSink::default())
                .expect_err("a mismatch");
            assert_eq!(error.code(), StoreCode::ArtifactHashMismatch.as_str());
            assert!(!error.is_fatal(), "{error}");
            let now = quarantined(&store);
            let new = now
                .iter()
                .find(|path| !kept.contains(*path))
                .cloned()
                .expect("the new seal's file");
            kept.push(new);
            assert_eq!(now.len(), kept.len().min(SEAL_QUARANTINE_LIMIT));
        }
        assert_eq!(quarantined(&store), kept[1..].to_vec());
        assert!(!kept[0].exists(), "the first kept file left");
    }

    // A seal that matches publishes as before and leaves nothing in the quarantine.
    #[test]
    fn seal_keep_a_seal_that_matches_keeps_nothing() {
        let temp = tempfile::tempdir().expect("tempdir");
        let store = owned_store(&temp);
        let (stream, staging) = grown_stream(&store, b"{\"result\":\"complete\"}", b"");
        let mut sink = RecordingSink::default();

        let stored = store
            .seal_stream(stream, &mut sink)
            .expect("the seal publishes");

        assert!(!staging.exists());
        assert_eq!(
            sink.event_types,
            [EventType::ArtifactCreated, EventType::ArtifactVerified]
        );
        assert!(!store.root().join(SEAL_QUARANTINE_DIRECTORY).exists());
        assert!(quarantined(&store).is_empty());
        assert!(stored.path().exists());
        assert_eq!(
            material_files(store.root()).len(),
            1,
            "the published object alone"
        );
    }

    // Workflow #407 PF-1 (`rd-1031/check-speed/model-check.md` §3, §7): a fake owner that keeps
    // every amount it is asked about and answers with the outcome and volume it holds now.
    struct ChunkOwner {
        asked: Mutex<Vec<u64>>,
        outcome: Mutex<actingcommand_contract::CapacityAdmissionOutcome>,
        volume: Mutex<String>,
    }

    impl ChunkOwner {
        fn new() -> Self {
            Self {
                asked: Mutex::new(Vec::new()),
                outcome: Mutex::new(actingcommand_contract::CapacityAdmissionOutcome::Allowed),
                volume: Mutex::new("fixture-volume".to_owned()),
            }
        }

        fn asked(&self) -> Vec<u64> {
            self.asked.lock().expect("asked").clone()
        }
    }

    impl crate::ArtifactCapacityAdmission for ChunkOwner {
        fn decide(
            &self,
            _path: &std::path::Path,
            bytes: u64,
        ) -> ArtifactStoreResult<actingcommand_contract::CapacityDecision> {
            use actingcommand_contract::{CapacityAdmissionOutcome, CapacityAdmissionReason};
            self.asked.lock().expect("asked").push(bytes);
            let ids = IdentifierIssuer::new().expect("fixture identity");
            let outcome = *self.outcome.lock().expect("outcome");
            Ok(actingcommand_contract::CapacityDecision {
                owner_epoch: *ids.mint_owner_epoch().expect("capacity owner").transport(),
                decided_at_unix_ms: 1,
                decided_at_monotonic_ms: 0,
                requested_bytes: bytes,
                target_volume: Some(self.volume.lock().expect("volume").clone()),
                admission_result: outcome,
                reason: if outcome == CapacityAdmissionOutcome::Allowed {
                    CapacityAdmissionReason::FreshSample
                } else {
                    CapacityAdmissionReason::HardThreshold
                },
                fact: None,
            })
        }
    }

    /// A stream of a store whose chunk is `chunk` bytes, with the fake owner behind it; the owner
    /// has already been asked once, for 0 bytes, by the stream's opening.
    fn chunked_stream(temp: &tempfile::TempDir, chunk: u64) -> (Arc<ChunkOwner>, ArtifactStream) {
        let (owner, store) = chunked_store(temp, chunk);
        let stream = open_stream(&store);
        assert_eq!(owner.asked(), [0], "the stream's opening asks once");
        (owner, stream)
    }

    /// A store whose chunk is `chunk` bytes, with the fake owner behind it.
    fn chunked_store(temp: &tempfile::TempDir, chunk: u64) -> (Arc<ChunkOwner>, ArtifactStore) {
        let store = ArtifactStore::open(temp.path()).expect("store");
        let owner = Arc::new(ChunkOwner::new());
        store
            .install_capacity_admission(owner.clone())
            .expect("fixture capacity owner");
        store.set_stream_admit_chunk_bytes(chunk);
        (owner, store)
    }

    fn open_stream(store: &ArtifactStore) -> ArtifactStream {
        let request = request(b"stream context");
        store
            .begin_stream(
                ArtifactKind::DiagnosticJson,
                request.context,
                request.policy,
            )
            .expect("begin stream")
    }

    // Addendum item 2: the allowance is each stream's own, so two streams on one store and one
    // owner never spend each other's chunk, and after the volume fills each may still write what
    // is left of its own: late by at most a chunk per stream, a chunk times the live streams for
    // the machine.
    #[test]
    fn two_streams_each_admit_on_their_own_chunk() {
        use actingcommand_contract::CapacityAdmissionOutcome;
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, store) = chunked_store(&temp, 1000);
        let mut first = open_stream(&store);
        let mut second = open_stream(&store);
        assert_eq!(owner.asked(), [0, 0]);

        first.append(&[b'x'; 600]).expect("the first decision");
        second.append(&[b'x'; 600]).expect("the second decision");
        assert_eq!(owner.asked(), [0, 0, 600, 600], "neither shares a chunk");
        first.append(&[b'x'; 300]).expect("within the first chunk");
        second
            .append(&[b'x'; 300])
            .expect("within the second chunk");
        assert_eq!(owner.asked(), [0, 0, 600, 600]);

        // Only the first stream's chunk runs out; the second keeps its 100 bytes.
        first.append(&[b'x'; 300]).expect("a new first chunk");
        assert_eq!(owner.asked(), [0, 0, 600, 600, 300]);

        // The volume fills: each stream still writes exactly what is left of its own chunk.
        *owner.outcome.lock().expect("outcome") = CapacityAdmissionOutcome::HardPressure;
        first.append(&[b'x'; 700]).expect("the first stream's rest");
        second
            .append(&[b'x'; 100])
            .expect("the second stream's rest");
        assert_eq!(owner.asked(), [0, 0, 600, 600, 300]);
        for stream in [&mut first, &mut second] {
            let error = stream.append(b"x").expect_err("the next byte is refused");
            assert_eq!(error.code(), SharedCode::CapacityAdmissionRefused.as_str());
        }
        assert_eq!(owner.asked(), [0, 0, 600, 600, 300, 1, 1]);
    }

    // Addendum item 2: a single write beyond what is left takes one decision for all of its own
    // bytes. What was left of the chunk does not count towards it, nothing of it is written
    // before the answer, and it leaves nothing over.
    #[test]
    fn a_write_larger_than_a_chunk_is_admitted_as_itself() {
        use actingcommand_contract::CapacityAdmissionOutcome;
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, mut stream) = chunked_stream(&temp, 1000);
        stream.append(&[b'x'; 100]).expect("the decision's write");

        stream.append(&[b'x'; 2500]).expect("the large write");
        assert_eq!(owner.asked(), [0, 100, 2500]);
        let decision = stream.context.capacity.as_ref().expect("the last decision");
        assert_eq!(decision.requested_bytes, 2500);
        assert_eq!(stream.material.byte_count(), 2600);
        assert_eq!(stream.admitted_unspent, 0);

        // Refused as a whole, with 900 bytes of a new chunk still unspent.
        stream.append(&[b'x'; 100]).expect("a new chunk");
        assert_eq!(owner.asked(), [0, 100, 2500, 100]);
        assert_eq!(stream.admitted_unspent, 900);
        *owner.outcome.lock().expect("outcome") = CapacityAdmissionOutcome::HardPressure;
        let staging = stream.temp_path.clone();
        let error = stream
            .append(&[b'x'; 2500])
            .expect_err("refused as a whole");
        assert_eq!(error.code(), SharedCode::CapacityAdmissionRefused.as_str());
        assert_eq!(
            error.capacity().expect("the decision").requested_bytes,
            2500
        );
        assert_eq!(stream.material.byte_count(), 2700, "none of it was written");
        assert!(!staging.exists());
    }

    // Addendum item 2: a decision reserves nothing, so an allowance is only a count on its own
    // stream. A file write that fails inside a chunk is the stream's fatal write failure, with the
    // last decision as context and no new one; the stream stays failed, its count goes with it, and
    // no other stream's chunk or any later stream's decision moves.
    #[test]
    fn an_io_failure_after_admission_is_reported_and_the_allowance_is_not_leaked() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, store) = chunked_store(&temp, 1000);
        let mut failing = open_stream(&store);
        let mut sibling = open_stream(&store);
        failing.append(&[b'x'; 100]).expect("the decision's write");
        sibling
            .append(&[b'x'; 100])
            .expect("the sibling's decision");
        assert_eq!(owner.asked(), [0, 0, 100, 100]);

        // A read-only handle makes the next native write fail, inside the admitted chunk.
        let staging = failing.temp_path.clone();
        failing.file = Some(File::open(&staging).expect("read-only stream handle"));
        let error = failing.append(&[b'x'; 100]).expect_err("the write fails");
        assert_eq!(error.code(), SharedCode::ArtifactWriteFailed.as_str());
        assert_eq!(
            error.operation(),
            StoreLocation::WriteArtifactStream.as_str()
        );
        assert!(error.is_fatal(), "{error}");
        assert!(
            error.capacity().is_some(),
            "the last decision is its context"
        );
        assert!(!staging.exists());
        assert_eq!(owner.asked(), [0, 0, 100, 100], "no decision was involved");

        // Reported from then on, with no new decision and no bytes.
        let again = failing.append(b"x").expect_err("the stream stays failed");
        assert_eq!(again, error);
        assert_eq!(owner.asked(), [0, 0, 100, 100]);
        assert_eq!(failing.abort().expect_err("the cached failure"), error);

        // The sibling still has its own 900 bytes, and no more.
        sibling.append(&[b'x'; 900]).expect("the sibling's chunk");
        assert_eq!(owner.asked(), [0, 0, 100, 100]);
        sibling.append(b"x").expect("the sibling's next chunk");
        assert_eq!(owner.asked(), [0, 0, 100, 100, 1]);

        // A later stream starts from nothing: its opening, then its own first decision.
        let mut later = open_stream(&store);
        later
            .append(&[b'x'; 10])
            .expect("the later stream's decision");
        assert_eq!(owner.asked(), [0, 0, 100, 100, 1, 0, 10]);
    }

    #[test]
    fn stream_admits_once_per_chunk() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, mut stream) = chunked_stream(&temp, 1000);
        // Ten writes of 300 bytes: a decision covers three of them and 100 bytes go unused.
        for _ in 0..10 {
            let (appended, timing) = stream.append_observed(&[b'x'; 300]);
            appended.expect("an admitted write");
            // The check is entered and measured on every write, a decision or not.
            assert_eq!(timing.capacity_admit.attempts, Some(1));
        }
        assert_eq!(
            owner.asked(),
            [0, 300, 300, 300, 300],
            "each decision is asked about the write that needs it, never about the chunk"
        );

        // A write larger than a chunk takes its own decision and leaves nothing over.
        stream.append(&[b'x'; 2500]).expect("a large write");
        stream.append(&[b'x'; 1]).expect("the next write");
        assert_eq!(owner.asked(), [0, 300, 300, 300, 300, 2500, 1]);

        // No key, as a store nobody configures has: every write takes a decision.
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, mut stream) = chunked_stream(&temp, 0);
        for _ in 0..3 {
            stream.append(&[b'x'; 7]).expect("a judged write");
        }
        assert_eq!(owner.asked(), [0, 7, 7, 7]);
    }

    #[test]
    fn stream_refusal_surfaces_within_one_chunk() {
        use actingcommand_contract::CapacityAdmissionOutcome;
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, mut stream) = chunked_stream(&temp, 1000);
        let staging = stream.temp_path.clone();
        stream.append(&[b'x'; 100]).expect("the decision's write");

        // The volume fills. Only what is left of the chunk may still go.
        *owner.outcome.lock().expect("outcome") = CapacityAdmissionOutcome::HardPressure;
        let mut written_after = 0_u64;
        let error = loop {
            match stream.append(&[b'x'; 100]) {
                Ok(()) => written_after += 100,
                Err(error) => break error,
            }
            assert!(written_after < 1000, "the refusal surfaces within a chunk");
        };
        assert_eq!(written_after, 900);
        assert_eq!(error.code(), SharedCode::CapacityAdmissionRefused.as_str());
        assert_eq!(
            error.operation(),
            StoreLocation::AdmitArtifactBytes.as_str()
        );
        assert!(!error.is_fatal(), "{error}");

        // It is the refusal of today's stream: the staging file is gone, and the stream stays
        // failed without asking again.
        assert!(!staging.exists());
        let asked = owner.asked().len();
        let again = stream.append(b"x").expect_err("the stream stays failed");
        assert_eq!(again, error);
        assert_eq!(owner.asked().len(), asked);
        assert_eq!(stream.abort().expect_err("the cached refusal"), error);

        // A trusted terminal owner still drains through a refused decision.
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, mut stream) = chunked_stream(&temp, 1000);
        stream.for_drain();
        *owner.outcome.lock().expect("outcome") = CapacityAdmissionOutcome::HardPressure;
        stream.append(&[b'x'; 2500]).expect("a drain write");
        stream.abort().expect("nothing failed");
    }

    #[test]
    fn stream_binding_change_is_seen_at_next_chunk() {
        let temp = tempfile::tempdir().expect("tempdir");
        let (owner, mut stream) = chunked_stream(&temp, 1000);
        stream.append(&[b'x'; 400]).expect("the decision's write");

        // The target moves to another volume: unseen until the chunk is used up.
        *owner.volume.lock().expect("volume") = "other-volume".to_owned();
        stream.append(&[b'x'; 500]).expect("within the chunk");
        assert_eq!(owner.asked(), [0, 400]);

        let error = stream
            .append(&[b'x'; 200])
            .expect_err("the next decision sees the change");
        assert_eq!(owner.asked(), [0, 400, 200]);
        assert_eq!(error.code(), SharedCode::CapacityAdmissionRefused.as_str());
        let decision = error.capacity().expect("the refusal's decision");
        assert_eq!(
            decision.reason,
            actingcommand_contract::CapacityAdmissionReason::BindingChanged
        );
        assert_eq!(
            decision.admission_result,
            actingcommand_contract::CapacityAdmissionOutcome::Unknown
        );
    }

    #[test]
    fn publish_collision_preserves_existing_file() {
        let temp = tempfile::tempdir().expect("tempdir");
        let final_path = temp.path().join("final.bin");
        let temp_path = temp.path().join("pending.bin");
        fs::write(&final_path, b"old").expect("old file");
        fs::write(&temp_path, b"new").expect("temp file");
        let error = publish_temp(&temp_path, &final_path).expect_err("collision");
        assert_eq!(error.code(), "artifact_collision");
        assert_eq!(fs::read(&final_path).expect("old bytes"), b"old");
        assert_eq!(fs::read(&temp_path).expect("new bytes"), b"new");
    }

    #[test]
    fn sync_failure_is_fatal_and_partial_file_is_removed_by_cleanup() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("pending.bin");
        let error = write_synced_with(&path, b"partial", |_| {
            Err(std::io::Error::other("injected sync failure"))
        })
        .expect_err("sync failure");
        assert_eq!(error.code(), "artifact_sync_failed");
        assert!(path.exists());

        let error = cleanup_temp(&path, error);
        assert_eq!(error.code(), "artifact_sync_failed");
        assert!(!path.exists());
        let store = ArtifactStore::open(temp.path()).expect("store");
        store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let prepared = store.prepare(request(b"partial")).expect("prepared");
        let cleanup_block = temp.path().join("cleanup-block");
        fs::create_dir(&cleanup_block).expect("cleanup failure target");
        let error = cleanup_temp(&cleanup_block, error);
        let mut sink = RecordingSink::default();
        let error = store.report_failure(
            error,
            &mut sink,
            &prepared.context,
            &prepared.issued,
            ArtifactFailureStage::BeforePublication,
        );
        assert_eq!(error.code(), "artifact_sync_failed");
        assert!(sink.references.is_empty());
        let failure = sink.payloads[0].artifact_failure().expect("typed failure");
        assert_eq!(failure.artifact_id, *prepared.reference().artifact_id());
        // Ledger revision 3 (Workflow #378 A3): the failed steps are the payload's outcome: the
        // primary on top with its native text as the `caused_by` foreign link, each secondary
        // step a `secondary` link.
        use actingcommand_contract::outcome::CauseRelation;
        let outcome = sink.payloads[0].outcome().expect("failure outcome");
        let operation = |step: &actingcommand_contract::outcome::Outcome| {
            step.value("operation")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        };
        assert_eq!(operation(outcome).as_deref(), Some("sync_artifact_temp"));
        assert!(
            outcome
                .causes()
                .iter()
                .find(|link| *link.relation() == CauseRelation::CausedBy)
                .and_then(|link| link.outcome().value("raw_text"))
                .and_then(|value| value.as_str())
                .is_some_and(|text| text.contains("injected sync failure"))
        );
        let secondary = outcome
            .causes()
            .iter()
            .filter(|link| *link.relation() == CauseRelation::Secondary)
            .collect::<Vec<_>>();
        assert_eq!(secondary.len(), 1);
        assert_eq!(
            secondary[0].outcome().code().as_str(),
            "artifact_cleanup_failed"
        );
        assert_eq!(
            operation(secondary[0].outcome()).as_deref(),
            Some("cleanup_artifact_temp")
        );
        assert!(sink.payloads[0].sensitivity() >= actingcommand_contract::Sensitivity::Sensitive);
        let public = format!("{:?}", sink.payloads[0].public_projection());
        assert!(!public.contains("injected sync failure"));
        assert!(!public.contains("native_detail"));

        let large = ArtifactStoreError::fatal(
            "artifact_sync_failed",
            "sync_artifact_temp",
            "界".repeat(1000),
        )
        .with_secondary(&error);
        let native = large.native_detail();
        assert!(native.truncated());
        assert!(native.text().len() <= 1024);
        assert!(
            native
                .text()
                .contains("secondary artifact_cleanup_failed during cleanup_artifact_temp")
        );

        // A read-only temporary handle makes
        // the next native write fail without exhausting or modifying a volume.
        let request = request(b"stream failure context");
        let mut stream = store
            .begin_stream(
                ArtifactKind::DiagnosticJson,
                request.context,
                request.policy,
            )
            .expect("stream");
        let path = stream.temp_path.clone();
        stream.file = Some(File::open(&path).expect("read-only stream handle"));
        let primary = stream
            .append(b"unpublished")
            .expect_err("native stream write failure");
        assert_eq!(primary.code(), "artifact_write_failed");
        assert_eq!(primary.operation(), "write_artifact_stream");
        assert!(!primary.detail().is_empty());
        assert!(!path.exists());
        let aborted = stream.abort().expect_err("cached failure remains visible");
        assert_eq!(aborted, primary);
        assert_eq!(aborted.native_detail(), primary.native_detail());
    }

    #[test]
    fn rename_failure_is_fatal_and_does_not_publish() {
        let temp = tempfile::tempdir().expect("tempdir");
        let pending = temp.path().join("pending.bin");
        let final_path = temp.path().join("final.bin");
        fs::write(&pending, b"pending").expect("pending file");

        let error = publish_temp_with(&pending, &final_path, |_, _| {
            Err(std::io::Error::other("injected rename failure"))
        })
        .expect_err("rename failure");
        assert_eq!(error.code(), "artifact_publish_failed");
        assert_eq!(error.operation(), "publish_artifact");
        assert_eq!(error.detail(), "injected rename failure");
        assert!(pending.exists());
        assert!(!final_path.exists());
    }

    #[test]
    fn write_failure_is_fatal() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("missing").join("pending.bin");
        let error = write_synced(&path, b"bytes").expect_err("write failure");
        assert_eq!(error.code(), "artifact_write_failed");
        assert!(!path.exists());
    }

    #[test]
    fn unsafe_object_keys_are_rejected() {
        let temp = tempfile::tempdir().expect("tempdir");
        for key in ["../escape", "/absolute", "artifacts/../../escape"] {
            let error = safe_object_path(temp.path(), key).expect_err("unsafe path");
            assert_eq!(error.code(), "artifact_path_invalid");
        }
    }

    fn request(bytes: &[u8]) -> ArtifactWriteRequest<'_> {
        let identifiers = IdentifierIssuer::new().expect("identifiers");
        let run: IssuedRunId = identifiers.mint_run_id().expect("run");
        let frame: IssuedFrameId = identifiers.mint_frame_id().expect("frame");
        let correlation: IssuedCorrelationId =
            identifiers.mint_correlation_id().expect("correlation");
        let context = ArtifactWriteContext::new(
            ArtifactLinksDraft::default()
                .with_run_id(run)
                .with_frame_id(frame)
                .with_correlation_id(correlation),
            EventLinksDraft::default()
                .with_run_id(run)
                .with_frame_id(frame)
                .with_correlation_id(correlation),
            1_752_147_200_000,
        );
        ArtifactWriteRequest::new(
            ArtifactKind::CaptureFrame,
            bytes,
            context,
            ArtifactIssuePolicy::new(
                ArtifactProducer::ArtifactStore,
                RetentionClass::DebugFull,
                ArtifactRedactionState::NotRequired,
            ),
        )
    }

    fn material_files(root: &Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        if !root.exists() {
            return files;
        }
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(directory).expect("read directory") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    // Fixed OS locks coordinate use; material and staging files stay counted.
                    if path != root.join("artifact-use-locks") {
                        pending.push(path);
                    }
                } else {
                    files.push(path);
                }
            }
        }
        files
    }
}
