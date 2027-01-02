// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::HostLocation;
use actingcommand_artifact_store::{
    ArtifactStore, ArtifactStoreError, ArtifactStoreResult, FrameFileOutcome, KEPT_DIRECTORY,
    KeptLeafListing, KeptMoves, MaterialSize, StoreLocation, list_kept_folders, list_live_objects,
    move_frame_file, remove_diagnostic_file, remove_frame_file, remove_kept_frame_file,
    try_artifact_delete_guard,
};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ArtifactId, ArtifactKind, ArtifactPayloadDraft, ArtifactPinReason, ArtifactPinRecord,
    ArtifactRetentionFact, ArtifactRetentionIdentity, AuditInput, DiagnosticCode,
    DiagnosticDetailDraft, EffectDisposition, EventActor, EventLinksDraft, EventSeverity,
    EventSource, EventType, FRAME_RETENTION_POLICY_VERSION, FrameId, InstanceId, LeaseId,
    LedgerHolds, OriginModule, OwnerEpoch, ProjectedArtifactReference, RETENTION_ROUND_BYTES,
    RETENTION_ROUND_OBJECTS, RETENTION_ROUND_START_BUDGET_MS, RunId, RuntimeErrorCode,
    RuntimePayloadDraft, TerminalEvent,
};
use actingcommand_ledger::{
    ArtifactEvictionAdmission, DiagnosticAnswer, DiagnosticQueryAction, FrameChanges, FrameQuery,
    FrameQueryAction, FrameQueryFrame, FrameQueryOutcome, FrameQuerySettings, FrameQueryStop,
    FrameRetentionSwitches, FrameWaits, GlobalLedger, GlobalLedgerError, KeptFrameAnswer,
    KeptFrameFolder, LedgerRunSpan, LiveFrameAnswer, PersistedEvent,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::codes::HostCode;
use crate::{RuntimeHostError, RuntimeHostResult, events::RuntimeEvents};

impl super::HostShared {
    /// The configuration of every capture frame store the host opens: the host's physical memory
    /// sample, (#411 A67-R) the host's one floor watch, so the budgets of all of them enter and
    /// leave the floor together, and (#407 PERF-READ) the host's one residency registry, which
    /// each store joins for its life so the performance status reads their sum.
    pub(super) fn capture_frame_store_config(
        &self,
    ) -> actingcommand_artifact_store::FrameStoreConfig {
        let config = actingcommand_artifact_store::FrameStoreConfig::default()
            .with_floor_watch(Arc::clone(&self.frame_store_floor))
            .with_residency(Arc::clone(&self.frame_store_residency));
        #[cfg(test)]
        if let Some(sample) = self.capture_memory_sample_for_test {
            return config.with_memory_source(
                actingcommand_artifact_store::MemorySampleSource::fixed(sample),
            );
        }
        config.with_memory_source(actingcommand_artifact_store::MemorySampleSource::live(
            || {
                let sample =
                    actingcommand_host_metrics::sample_physical_memory().map_err(|code| {
                        ArtifactStoreError::fatal(
                            code.as_str(),
                            "sample_capture_memory",
                            code.as_str(),
                        )
                    })?;
                Ok(actingcommand_artifact_store::MemorySample {
                    total_bytes: sample.total_bytes,
                    available_bytes: sample.available_bytes,
                })
            },
        ))
    }

    /// #411 A67-R (A67 R5): records each `frame_store_budget_floor_applied` the capture frame
    /// stores' budget entered since the last call, at the start's preparation or at a refresh:
    /// first to the daemon's log, then as one Warning `runtime.failed` with system links whose
    /// outcome is the warning, as the host's other warnings are. A budget that stays on the floor
    /// has nothing more to record; one that left it and came back is recorded again.
    pub(super) fn record_frame_store_floor_entries(&self) -> RuntimeHostResult<()> {
        let entered = self
            .frame_store_floor
            .take_entered()
            .map_err(RuntimeHostError::artifact)?;
        for warning in entered {
            self.fatal.report_warning(&warning);
            self.append_event_raw(
                // The envelope derives the record's severity from the warning's category.
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                self.events.system_links()?,
                RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::NotPerformed,
                    warning,
                    DiagnosticDetailDraft::new(
                        StoreLocation::FrameStore.as_str(),
                        StoreLocation::FrameStore,
                        "artifact_store",
                        StoreLocation::FrameStore.as_str(),
                    ),
                    AuditInput::new(),
                ),
            )?;
        }
        Ok(())
    }
}

pub(super) fn capture_pin_reason(
    request: &actingcommand_contract::ValidatedRuntimeRequest<'_>,
) -> ArtifactPinReason {
    if request.actor() == EventActor::Lab && request.source() == EventSource::Lab {
        ArtifactPinReason::Lab
    } else {
        ArtifactPinReason::Explicit
    }
}

pub(super) fn spill_root(
    root: &std::path::Path,
    identity: &impl serde::Serialize,
) -> ArtifactStoreResult<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    let canonical = serde_json::to_vec(identity).map_err(|error| {
        ArtifactStoreError::fatal(
            "frame_spill_identity_invalid",
            ContractLocation::OpenCapturePipeline.as_str(),
            error.to_string(),
        )
    })?;
    Ok(root
        .join("frame-spills")
        .join(format!("{:x}", Sha256::digest(canonical))))
}

impl super::HostShared {
    /// Workflow #375 R5d: one cleaner round. Its errors are ledger errors only; a frame that
    /// cannot be removed or moved is a Warning. Workflow #383 AO-1 (`contracts/ledger-observer.md`
    /// §9.5): a ledger read that fails without a fatal failure (a reply that did not come in
    /// time, a query statement that failed) is recorded as the round's error and the next pass
    /// reads again; only a fatal failure stops the Runtime. #422 LN-7c Q: the cleaner decides by
    /// ledger query; its keys are read here (`frame_cleaner_settings`), and the shutdown
    /// interrupts its statement in progress.
    pub(super) fn maintain_frame_retention(&self) -> RuntimeHostResult<bool> {
        let result = (|| {
            // Try-only, so a `clear-kept` that holds the lock makes the round skip.
            let mut retention = match self.frame_retention.try_lock() {
                Ok(retention) => retention,
                Err(std::sync::TryLockError::WouldBlock) => return Ok(true),
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    return Err(super::lock_poison_error(
                        HostLocation::MaintainFrameRetention,
                    ));
                }
            };
            let Some(retention) = retention.as_mut() else {
                return Ok(false);
            };
            // The Runtime's clock, which also dates the ledger's events.
            let clock = CleanerClock {
                unix_ms: self.clock.sample()?.unix_ms,
                monotonic_ms: retention.monotonic_ms(),
            };
            let settings = self.frame_cleaner_settings(retention.switches())?;
            // Workflow #285: what a person marked to be left, as the fact says it at this round, before
            // the round removes anything: a start's first round has it too.
            self.take_ledger_holds(retention)?;
            let fatal = self.fatal.clone();
            let stop: FrameQueryStop = Arc::new(move || fatal.is_shutdown_requested());
            // Workflow #503 SD-1 (ruling 7): the round's stop checks also give way to a shutdown
            // request's settling window; a statement in progress is interrupted only by the stop.
            let ended = retention.maintain(
                &self.ledger,
                self.artifacts.root(),
                clock,
                settings,
                stop,
                &|| self.retention_gives_way(),
                &mut |warning| self.record_frame_retention_warning(warning),
            );
            // Since 0.12.205: what the last pass start's walks counted is the storage watch's,
            // however the round ended.
            self.storage_watch.note_materials(retention.materials());
            // Workflow #285: and how many files the ledger holds keep now, which their list shows.
            self.ledger_holds.note_held_files(retention.held_files());
            match ended? {
                Some(PassEnd::Completed(report)) => {
                    println!("actingd frame_retention pass {report}");
                }
                Some(PassEnd::Skipped) => {
                    println!("actingd frame_retention pass skipped=frame_refs_incomplete");
                }
                None => {}
            }
            // A failure of the diagnostic JSON objects' work in this round's pass: the frames'
            // pass went on (and printed its line); the failure is the round's error all the same.
            if let Some(error) = retention.take_diagnostic_failure() {
                return Err(error);
            }
            Ok(true)
        })();
        match result {
            Ok(enabled) => Ok(enabled),
            Err(error) => {
                let mut failure = None;
                self.record_lifecycle_result(
                    super::RuntimeLifecycleFailureStage::OperationCleanup,
                    &mut failure,
                    Err(error),
                );
                let error =
                    failure.expect("retention error remains explicit after lifecycle recording");
                if !error.is_fatal() {
                    return Ok(true);
                }
                self.fatal.mark(error.clone())?;
                Err(error)
            }
        }
    }

    /// One Warning `runtime.failed` with system links for a frame the cleaner could not remove
    /// or move, or whose use lock it could not delete (Workflow #411 A29); its outcome carries
    /// the frame, the kept folder and the OS error as values.
    fn record_frame_retention_warning(
        &self,
        warning: &FrameRetentionWarning,
    ) -> RuntimeHostResult<()> {
        self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.events.system_links()?,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                warning.outcome(),
                DiagnosticDetailDraft::new(
                    "frame_retention",
                    warning.stage(),
                    "artifact_store",
                    HostLocation::MaintainFrameRetention.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        Ok(())
    }
}

/// Workflow #513, tests: the dedup switches a pass of the host's cleaner would begin with now, over
/// `held`, those the cleaner holds.
#[cfg(test)]
impl super::RuntimeHost {
    pub(crate) fn frame_dedup_switches_for_test(
        &self,
        held: FrameRetentionSwitches,
    ) -> RuntimeHostResult<FrameRetentionSwitches> {
        Ok(self
            .shared_ref(HostLocation::MaintainFrameRetention)?
            .frame_cleaner_settings(held)?
            .switches)
    }
}

/// The publication sink calls this while the original material publication guard is held.
pub(super) fn pin_published_frames(
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    owner_epoch: OwnerEpoch,
    verified: &PersistedEvent,
    reason: ArtifactPinReason,
) -> ArtifactStoreResult<()> {
    if verified.event_type() != EventType::ArtifactVerified {
        return Err(pin_failure(HostCode::ArtifactPinSourceNotVerified.as_str()));
    }
    let links = verified.links();
    for artifact in verified
        .artifacts()
        .iter()
        .filter(|artifact| artifact.kind() == ArtifactKind::CaptureFrame)
    {
        let identity = ArtifactRetentionIdentity {
            artifact: artifact.project(true),
            owner_epoch,
            instance_id: *links
                .instance_id()
                .ok_or_else(|| pin_failure(HostCode::ArtifactPinInstanceMissing.as_str()))?,
            request_id: *links
                .request_id()
                .ok_or_else(|| pin_failure(HostCode::ArtifactPinRequestMissing.as_str()))?,
            correlation_id: *links
                .correlation_id()
                .ok_or_else(|| pin_failure(HostCode::ArtifactPinCorrelationMissing.as_str()))?,
            run_id: links.run_id().copied(),
            lease_id: links.lease_id().copied(),
            policy_version: FRAME_RETENTION_POLICY_VERSION,
        };
        let draft = events
            .draft(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::ArtifactStore,
                EventActor::Runtime,
                EventLinksDraft::default(),
                ArtifactPayloadDraft::retention(
                    ArtifactRetentionFact::PinRecorded(ArtifactPinRecord {
                        identity,
                        reason,
                        trigger: TerminalEvent {
                            event_id: *verified.event_id(),
                            sequence: verified.sequence(),
                        },
                    }),
                    AuditInput::new(),
                ),
            )
            .and_then(|draft| events.sanitize(draft))
            .map_err(|error| {
                ArtifactStoreError::fatal(error.code(), "pin_published_frame", error.to_string())
            })?;
        let draft = links
            .artifact_retention_source()
            .apply_to(draft)
            .map_err(|error| {
                ArtifactStoreError::fatal(
                    "artifact_pin_source_conflict",
                    "pin_published_frame",
                    error.to_string(),
                )
            })?;
        ledger.append(draft).map_err(|error| {
            ArtifactStoreError::fatal(error.code(), "pin_published_frame", error.to_string())
        })?;
    }
    Ok(())
}

fn pin_failure(code: &'static str) -> ArtifactStoreError {
    ArtifactStoreError::fatal(
        code,
        "pin_published_frame",
        "verified frame source lacks its originating identity",
    )
}

#[cfg(test)]
mod tests;

/// Workflow #375 R5d: a pass starts at most this often; the first one starts at the first
/// round after the start.
const SWEEP_INTERVAL_MS: u64 = 600_000;
/// A day, and the age at which a resource reading frame is due (the view's own, LN-7b).
const DAY_MS: u64 = 86_400_000;
const READING_DAYS: u64 = 7;

/// #422 LN-7c Q: what the cleaner reads from the configuration in effect, at each round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CleanerSettings {
    /// Workflow #513: `frame_retention_dedup_error` and `frame_retention_dedup_lab`, taken at each
    /// pass start.
    pub(super) switches: FrameRetentionSwitches,
    /// `frame_retention_evidence_max_age_days`, taken at each pass start.
    pub(super) evidence_max_age_days: u64,
    /// `ledger_observer.frame_query_steps_per_second`, read after each statement.
    pub(super) steps_per_second: u64,
    /// `ledger_observer.frame_query_chunk_frames` (not settable: the value of the start).
    pub(super) chunk_frames: usize,
    /// `frame_retention_diagnostic_max_age_days`, taken at each pass start; `None` (no default
    /// anywhere): no JSON object is listed, asked about or removed.
    pub(super) diagnostic_max_age_days: Option<u64>,
}

/// #422 LN-7c Q: the clock of one round: the Runtime's (which dates the ledger's records) and a
/// monotonic one the pace and the pass interval count on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct CleanerClock {
    pub(super) unix_ms: u64,
    pub(super) monotonic_ms: u64,
}

/// A pass start's one walk of the live store ([`FrameRetention::list_store`]): its frames, and its
/// JSON objects while `frame_retention_diagnostic_max_age_days` is set (none otherwise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LiveStore {
    pub(super) frames: BTreeSet<ArtifactId>,
    pub(super) json: BTreeSet<ArtifactId>,
    /// Since 0.12.205: every file the same walk met, with its size.
    pub(super) size: MaterialSize,
}

/// Since 0.12.205 (`contracts/capacity-admission.md`, "How much is stored and how long the disk
/// lasts"): how large the live store and the kept frames were at a pass start, summed by the walks
/// the pass makes anyway, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MaterialsCount {
    pub(super) size: MaterialSize,
    pub(super) counted_at_unix_ms: u64,
}

/// #422 LN-7c Q: where a pass reads its answers (`final-query.md` §1.2): the ledger's frame query
/// in the Runtime, a test's fake in the cleaner's tests.
pub(super) trait FrameAnswers {
    /// Statement W, once per pass.
    fn answer_waits(&mut self) -> RuntimeHostResult<FrameQueryOutcome<FrameWaits>>;
    /// Workflow #503 FR-1, statement C, once per pass after the process's first completed pass:
    /// what was recorded after the head `after` that can end a wait or a keep.
    fn answer_changes(&mut self, after: u64) -> RuntimeHostResult<FrameQueryOutcome<FrameChanges>>;
    /// Statement L for one chunk of live frames.
    fn answer_live(
        &mut self,
        frames: &[ArtifactId],
        waits: &FrameWaits,
        settings: &FrameQuerySettings,
    ) -> RuntimeHostResult<FrameQueryOutcome<Vec<LiveFrameAnswer>>>;
    /// Statement K for one chunk of kept frames.
    fn answer_kept(
        &mut self,
        frames: &[ArtifactId],
        settings: &FrameQuerySettings,
    ) -> RuntimeHostResult<FrameQueryOutcome<Vec<KeptFrameAnswer>>>;
    /// The frame's own authenticated `artifact.verified` record, before it is acted on.
    fn verified_frame(
        &mut self,
        artifact: ArtifactId,
    ) -> RuntimeHostResult<Option<FrameQueryFrame>>;
    /// The kept folder of a frame to move, as Lab output (`lab`) or as an error frame.
    fn kept_folder(
        &mut self,
        frame: &FrameQueryFrame,
        lab: bool,
    ) -> RuntimeHostResult<KeptFrameFolder>;
    /// Statement D for one chunk of the live store's JSON objects, at `now_unix_ms` with the age
    /// `max_age_ms`.
    fn answer_diagnostics(
        &mut self,
        objects: &[ArtifactId],
        now_unix_ms: u64,
        max_age_ms: u64,
    ) -> RuntimeHostResult<FrameQueryOutcome<Vec<DiagnosticAnswer>>>;
    /// A diagnostic JSON object's own authenticated `artifact.verified` record, which names its
    /// object, before it is removed.
    fn verified_diagnostic(
        &mut self,
        artifact: ArtifactId,
    ) -> RuntimeHostResult<Option<ProjectedArtifactReference>>;
    /// Workflow #285: where the records of a run lie and the application one of them names, for a
    /// ledger hold of a range, which keeps every run it touches whole.
    fn span_of_run(&mut self, run: RunId) -> RuntimeHostResult<Option<LedgerRunSpan>>;
}

impl FrameAnswers for FrameQuery {
    fn answer_waits(&mut self) -> RuntimeHostResult<FrameQueryOutcome<FrameWaits>> {
        self.waits().map_err(ledger_failure)
    }

    fn answer_changes(&mut self, after: u64) -> RuntimeHostResult<FrameQueryOutcome<FrameChanges>> {
        self.changes(after).map_err(ledger_failure)
    }

    fn answer_live(
        &mut self,
        frames: &[ArtifactId],
        waits: &FrameWaits,
        settings: &FrameQuerySettings,
    ) -> RuntimeHostResult<FrameQueryOutcome<Vec<LiveFrameAnswer>>> {
        self.live(frames, waits, settings).map_err(ledger_failure)
    }

    fn answer_kept(
        &mut self,
        frames: &[ArtifactId],
        settings: &FrameQuerySettings,
    ) -> RuntimeHostResult<FrameQueryOutcome<Vec<KeptFrameAnswer>>> {
        self.kept(frames, settings).map_err(ledger_failure)
    }

    fn verified_frame(
        &mut self,
        artifact: ArtifactId,
    ) -> RuntimeHostResult<Option<FrameQueryFrame>> {
        self.frame(artifact).map_err(ledger_failure)
    }

    fn kept_folder(
        &mut self,
        frame: &FrameQueryFrame,
        lab: bool,
    ) -> RuntimeHostResult<KeptFrameFolder> {
        self.folder(frame, lab).map_err(ledger_failure)
    }

    fn answer_diagnostics(
        &mut self,
        objects: &[ArtifactId],
        now_unix_ms: u64,
        max_age_ms: u64,
    ) -> RuntimeHostResult<FrameQueryOutcome<Vec<DiagnosticAnswer>>> {
        self.diagnostics(objects, now_unix_ms, max_age_ms)
            .map_err(ledger_failure)
    }

    fn verified_diagnostic(
        &mut self,
        artifact: ArtifactId,
    ) -> RuntimeHostResult<Option<ProjectedArtifactReference>> {
        self.diagnostic(artifact).map_err(ledger_failure)
    }

    fn span_of_run(&mut self, run: RunId) -> RuntimeHostResult<Option<LedgerRunSpan>> {
        self.run_span(run).map_err(ledger_failure)
    }
}

/// Workflow #375 R5d, #422 LN-7c Q: the frame cleaner (`contracts/ledger-store.md`, "Frame
/// cleaner"). Each pass, at most every `SWEEP_INTERVAL_MS`, lists the live frame store and
/// `kept\`, asks the ledger (statements W, L and K on the query's own read-only connection,
/// chunked and paced) for the action of every live frame and every kept frame due for
/// examination, and queues the frames to remove or move. Each round re-checks at most 16 queued
/// frames on a fresh snapshot and acts on that answer: it removes and moves live frames at their
/// object keys, and removes kept evidence frames that were confirmed or reached
/// `frame_retention_evidence_max_age_days`. It records nothing in the ledger and takes no lease
/// or queue position. No retention state is kept: the examination schedule below is this
/// process's only memory, and it never decides a class. Workflow #503 FR-1: a pass costs what is
/// due. A frame is asked about again only when its answer can have changed: a kept frame at its
/// maximum age or when statement C names a read confirmation of it or of its run; a running frame
/// when the open runs that held it ended (statement W) or statement C names a close of its own
/// run, lease or capture; a frame with no answer once more, then not until a restart.
///
/// While `frame_retention_diagnostic_max_age_days` is set, it also removes the diagnostic JSON
/// objects of ended runs with their use locks ([`Diagnostics`]): frames first, a backlog of
/// objects never holds a pass open, and a failure of that work never ends or voids a pass.
///
/// Workflow #285 (`contracts/ledger-store.md`, "Ledger holds"): before each of its three removals, a
/// live frame's, a kept frame's and a diagnostic JSON object's, it asks the ledger holds, and leaves
/// what one of them keeps; a move into `kept\` goes on. A file it left is not asked about again until
/// a hold is let go, and then goes by the rules above; one of a run a hold was found to keep whole is
/// left as it is examined, in no place of the queue.
pub(super) struct FrameRetention {
    /// The dedup switches the last pass start took; the start's before the first.
    switches: FrameRetentionSwitches,
    moves: KeptMoves,
    /// Live frames this process removed, moved or found absent: never touched again.
    handled: BTreeSet<ArtifactId>,
    /// Live frames whose removal or move failed: warned once and left until a restart.
    failed: BTreeSet<ArtifactId>,
    /// Kept frames whose removal failed: warned once and left until a restart.
    kept_failed: BTreeSet<ArtifactId>,
    /// One Warning for a move counter that could not be written, per process.
    counter_warned: bool,
    /// #422 LN-7c Q (§1.4): when a live frame is examined again, by its last answer: `keep` at 1
    /// day and `keep_resource` at 7 days after its ingestion time; a frame without an entry, in
    /// `waiting`, `unanswered` or `unknown` is examined as they say, any other at every pass
    /// (busy, or new to this process).
    schedule: BTreeMap<ArtifactId, u64>,
    /// Workflow #503 FR-1: the live frames answered `running`, and what can end their wait.
    waiting: BTreeMap<ArtifactId, Waiting>,
    /// Workflow #503 FR-1: the live frames statement L gave no row, with the pass start's time
    /// of the first such answer; and those it gave none again at a pass start at least
    /// `SWEEP_INTERVAL_MS` later, which this process does not examine again.
    unanswered: BTreeMap<ArtifactId, u64>,
    unknown: BTreeSet<ArtifactId>,
    /// Workflow #503 FR-1: the kept frames statement K answered, with their ingestion time and
    /// run, and the kept files it gave no row, which this process looks at once.
    kept_known: BTreeMap<ArtifactId, KeptKnown>,
    kept_unknown_files: BTreeSet<ArtifactId>,
    /// Workflow #503 FR-1: the head statement W of the last completed pass read at; statement C
    /// reads after it. None until a pass completed: then every waiting and kept frame is due.
    seen_through: Option<u64>,
    pass: Option<Pass>,
    /// The Runtime's own frame query while a pass runs.
    query: Option<FrameQuery>,
    last_pass_start_ms: Option<u64>,
    completed_passes: u64,
    origin: Instant,
    /// The diagnostic JSON objects' work, kept across passes.
    diagnostics: Diagnostics,
    /// A failure that is not fatal of that work during a pass's round: its work was dropped, the
    /// frames' pass went on, and the round reports it as its error
    /// ([`Self::take_diagnostic_failure`]). Workflow #285: or one of reading a run's records, or a kept
    /// frame's own, for the ledger holds, which left that one file to the next pass.
    diagnostic_failure: Option<RuntimeHostError>,
    /// Since 0.12.205: what the last pass start's walks counted; `None` before the first.
    materials: Option<MaterialsCount>,
    /// Workflow #285: the ledger holds in effect, as the host's round took them from their fact, and
    /// when the record it read last was observed.
    holds: LedgerHolds,
    holds_read_at: Option<u64>,
    /// The live and the kept frames whose removal was due and that a hold keeps (the diagnostic JSON
    /// objects' are [`Diagnostics`]' own), until a hold is let go; and how many of all three were found
    /// so since the last completed pass.
    held: BTreeSet<ArtifactId>,
    held_found: u64,
    /// The runs a hold in effect keeps whole by where their records lie, as those were read for a file
    /// of theirs. A run can only have more records since, so the hold keeps it still.
    held_runs: BTreeMap<RunId, LedgerRunSpan>,
}

/// The frame cleaner's reclamation of the diagnostic JSON objects of ended runs
/// (`contracts/ledger-store.md`, "Frame cleaner"). Each pass start takes
/// `frame_retention_diagnostic_max_age_days` before anything else; while it is not set nothing
/// here is listed, asked about or removed. Otherwise the pass start's one walk of the live store
/// lists its JSON objects with its frames, and once W answered those due join the objects to
/// examine. Statement D examines them only between passes, and the objects it answers `remove` are
/// removed between passes and, during a pass, in the room a round's frames leave of its 16 objects
/// and 1 s; each is re-checked by D at the round's clock first. So frames go first, and a backlog
/// never holds a pass open. A failed statement or read of this work (not fatal) drops the work
/// until the next pass start lists again; it never ends or voids the frames' pass. The work stays
/// across passes; this process's memory alone, as the frames' schedule is.
#[derive(Debug, Default)]
struct Diagnostics {
    /// The age taken at the last pass start, in milliseconds; `None` while the key is not set.
    max_age_ms: Option<u64>,
    /// The pass start's clock of the last listing: statement D examines at it.
    listed_unix_ms: u64,
    /// Objects removed or found absent by this process, kept for good (a Lab run's, or one an index
    /// row names), or given no row at two pass starts at least `SWEEP_INTERVAL_MS` apart: never
    /// asked about again by this process.
    done: BTreeSet<ArtifactId>,
    /// Objects whose removal failed: warned once and left until a restart, the key cleared and set
    /// again included.
    failed: BTreeSet<ArtifactId>,
    /// Workflow #285: objects whose removal was due and that a ledger hold keeps, until a hold is let
    /// go.
    held: BTreeSet<ArtifactId>,
    /// Objects D gave no row, with the pass start's time of the first such answer.
    unanswered: BTreeMap<ArtifactId, u64>,
    /// Objects D kept: younger than the age, or of a run that had not ended.
    known: BTreeMap<ArtifactId, DiagnosticKnown>,
    /// Objects to examine, and objects queued to remove; `pending` holds both.
    examine: VecDeque<ArtifactId>,
    queue: VecDeque<ArtifactId>,
    pending: BTreeSet<ArtifactId>,
    /// The monotonic time the next statement between passes may start at (§1.5).
    due_ms: u64,
    /// The counts since the last completed pass, which its line reports.
    examined: u64,
    removed: u64,
    removed_bytes: u64,
}

/// A diagnostic JSON object statement D kept: its ingestion time, its run, and whether its run had
/// not ended (`running`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiagnosticKnown {
    at: u64,
    run: RunId,
    running: bool,
}

impl DiagnosticKnown {
    /// Whether statement C's answer `changes` names what the object waits for: one of a run that had
    /// not ended, the end of its run (a terminal of the run, a start or a takeover); a young one,
    /// beside its age, a read confirmation of its run.
    fn ended_by(&self, changes: &FrameChanges) -> bool {
        if self.running {
            changes.started || changes.runs.contains(&self.run)
        } else {
            changes.confirmed_runs.contains(&self.run)
        }
    }
}

impl Diagnostics {
    /// Whether objects wait to be examined or removed.
    fn has_work(&self) -> bool {
        self.max_age_ms.is_some() && (!self.examine.is_empty() || !self.queue.is_empty())
    }

    /// The key is not set at a pass start: the work and the memory are dropped; the counts stay
    /// for the pass's line, and the objects whose removal failed stay too (warned once per
    /// process, so not tried again when the key is set again).
    fn stop(&mut self) {
        *self = Self {
            failed: std::mem::take(&mut self.failed),
            examined: self.examined,
            removed: self.removed,
            removed_bytes: self.removed_bytes,
            ..Self::default()
        };
    }

    /// The key as a pass start takes it, before the pass lists anything or anything can fail:
    /// not set, everything is dropped ([`Self::stop`]); set, its age is in effect from now on, so
    /// a queued object is never removed by an earlier, shorter age.
    fn take_age(&mut self, days: Option<u64>) {
        match days {
            None => self.stop(),
            Some(days) => self.max_age_ms = Some(days.saturating_mul(DAY_MS)),
        }
    }

    /// Drops the objects waiting to be examined or removed; the next pass start lists again.
    fn drop_work(&mut self) {
        self.examine.clear();
        self.queue.clear();
        self.pending.clear();
    }

    /// At a pass start at `now` with the age `max_age_ms`, over the listing `listed`: objects that
    /// left the store are forgotten, and those due join the objects to examine: one new to this
    /// process or given no row once; one kept young whose age has come; and one kept young or of a
    /// run that had not ended at every pass until a pass of this process completed
    /// (`changes_known`), then when statement C names what it waits for ([`Self::wake`]). An object
    /// a failed statement took out of the work is in neither list: `pending` is made of the two
    /// lists again, so it is due again here.
    fn begin(
        &mut self,
        listed: &BTreeSet<ArtifactId>,
        now: u64,
        max_age_ms: u64,
        changes_known: bool,
    ) {
        self.max_age_ms = Some(max_age_ms);
        self.listed_unix_ms = now;
        self.done.retain(|id| listed.contains(id));
        self.failed.retain(|id| listed.contains(id));
        self.held.retain(|id| listed.contains(id));
        self.unanswered.retain(|id, _| listed.contains(id));
        self.known.retain(|id, _| listed.contains(id));
        self.examine.retain(|id| listed.contains(id));
        self.queue.retain(|id| listed.contains(id));
        self.pending = self.examine.iter().chain(&self.queue).copied().collect();
        for id in listed {
            if self.done.contains(id)
                || self.failed.contains(id)
                || self.held.contains(id)
                || self.pending.contains(id)
            {
                continue;
            }
            let due = self.known.get(id).is_none_or(|known| {
                !changes_known || (!known.running && known.at.saturating_add(max_age_ms) <= now)
            });
            if due {
                self.examine.push_back(*id);
                self.pending.insert(*id);
            }
        }
    }

    /// Statement C's answer `changes`: the objects it names what they wait for become due
    /// ([`DiagnosticKnown::ended_by`]). Each is then as one new to this process until D answers for
    /// it: C names a record once, so a statement D that fails before that must leave the object due
    /// at the next pass start.
    fn wake(&mut self, changes: &FrameChanges) {
        if self.max_age_ms.is_none() {
            return;
        }
        let due = self
            .known
            .iter()
            .filter(|(_, known)| known.ended_by(changes))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in due {
            self.known.remove(&id);
            if self.pending.insert(id) {
                self.examine.push_back(id);
            }
        }
    }

    /// At most `room` queued objects, oldest first.
    fn take_queued(&mut self, room: usize) -> Vec<ArtifactId> {
        if self.max_age_ms.is_none() {
            return Vec::new();
        }
        self.queue.drain(..room.min(self.queue.len())).collect()
    }

    /// Queued objects a round did not reach go back to the front of the queue.
    fn put_back(&mut self, objects: impl DoubleEndedIterator<Item = ArtifactId>) {
        for id in objects.rev() {
            self.queue.push_front(id);
        }
    }

    /// The next statement starts no earlier than `started_ms` plus `steps` at `steps_per_second`.
    fn paced(&mut self, started_ms: u64, steps: u64, steps_per_second: u64) {
        self.due_ms = started_ms.saturating_add(paced_ms(steps, steps_per_second));
    }

    /// An object statement D gave no row at the examination of the pass start's time: examined at
    /// the next pass start, and given no row again at one at least `SWEEP_INTERVAL_MS` after the
    /// first, never again by this process.
    fn unanswered_at(&mut self, id: ArtifactId) {
        self.pending.remove(&id);
        self.known.remove(&id);
        let first = *self.unanswered.entry(id).or_insert(self.listed_unix_ms);
        if self.listed_unix_ms.saturating_sub(first) >= SWEEP_INTERVAL_MS {
            self.unanswered.remove(&id);
            self.done.insert(id);
        }
    }

    /// Statement D's answer for an object it does not remove now: a young one is examined again at
    /// its age or when a read confirmation names its run, one of a run that had not ended when its
    /// run can have ended, one a Lab scope or an index row keeps never again; one answered `remove`
    /// is queued.
    fn decide(&mut self, answer: &DiagnosticAnswer) {
        let id = answer.artifact_id;
        self.unanswered.remove(&id);
        match answer.action {
            DiagnosticQueryAction::Remove => {
                // From the objects to examine, which never hold a queued one (`pending`).
                self.known.remove(&id);
                self.pending.insert(id);
                self.queue.push_back(id);
                return;
            }
            DiagnosticQueryAction::Keep | DiagnosticQueryAction::Running => {
                self.known.insert(
                    id,
                    DiagnosticKnown {
                        at: answer.created_at_unix_ms,
                        run: answer.run_id,
                        running: answer.action == DiagnosticQueryAction::Running,
                    },
                );
            }
            DiagnosticQueryAction::KeepLab | DiagnosticQueryAction::KeepReferenced => {
                self.known.remove(&id);
                self.done.insert(id);
            }
        }
        self.pending.remove(&id);
    }
}

/// Workflow #503 FR-1: a live frame answered `running` at its last examination, with its links
/// and whether an open run of that pass's W held it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waiting {
    at: u64,
    instance: Option<InstanceId>,
    run: Option<RunId>,
    lease: Option<LeaseId>,
    frame: Option<FrameId>,
    held: bool,
}

impl Waiting {
    /// Whether this pass's W still holds the frame: its answer is `running` while it does.
    fn still_held(&self, waits: &FrameWaits) -> bool {
        waits.holds(self.instance.as_ref(), self.at)
    }

    /// Whether the open runs that held the frame at its last examination have ended by this
    /// pass's W.
    fn released(&self, waits: &FrameWaits) -> bool {
        self.held && !self.still_held(waits)
    }

    /// Whether statement C's answer names a close that can end the wait of a frame W does not
    /// hold: of its run, its lease or its capture, or a start or a takeover.
    fn closed_by(&self, changes: &FrameChanges) -> bool {
        changes.started
            || self.run.is_some_and(|run| changes.runs.contains(&run))
            || self
                .lease
                .is_some_and(|lease| changes.leases.contains(&lease))
            || self
                .frame
                .is_some_and(|frame| changes.frames.contains(&frame))
    }
}

/// Workflow #503 FR-1: a kept frame statement K answered: its ingestion time and its run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeptKnown {
    at: u64,
    run: Option<RunId>,
}

/// One pass: what it still examines, what it queued, its pace and its counts.
struct Pass {
    started_ms: u64,
    /// The Runtime's clock at the pass start, when W answered: statement L examines every chunk
    /// at it (review F1: a frame settled at a later round's clock could be held back by a run
    /// that started after W).
    started_unix_ms: u64,
    waits: FrameWaits,
    /// Workflow #503 FR-1: the head statement C reads after, until it ran in this pass.
    changes_after: Option<u64>,
    /// Workflow #503 FR-1: every frame this pass examines, live and kept, each once.
    listed: BTreeSet<ArtifactId>,
    /// The round's clock (a re-check runs at it), the switches and the evidence age.
    settings: FrameQuerySettings,
    /// Live frames due for examination, not yet asked about.
    live: VecDeque<ArtifactId>,
    /// Kept frames not yet asked about, and every kept file of the listing.
    kept: VecDeque<ArtifactId>,
    kept_files: BTreeMap<ArtifactId, KeptFile>,
    queue: VecDeque<Queued>,
    /// The monotonic time the next statement may start at (§1.5).
    due_ms: u64,
    report: SweepReport,
}

/// A kept frame file as the kept listing found it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct KeptFile {
    date: String,
    leaf: String,
    file_name: String,
    byte_count: u64,
}

/// Workflow #285: what the ledger holds say of a file whose removal is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoldAnswer {
    /// None keeps it: it is removed.
    Free,
    /// One keeps it: it stays until a hold is let go.
    Kept,
    /// The records of its run, which a range asks for, or of a kept frame of no run its own one, could
    /// not be read: it stays until the next pass.
    Unread,
}

/// A frame the pass's answer acts on, re-checked by the round that takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Queued {
    Live(ArtifactId),
    Kept(ArtifactId),
}

/// How a pass began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PassStart {
    Started,
    /// `ledger_frame_refs` does not cover the ledger: nothing is decided this pass.
    Skipped,
    /// The stop was raised.
    Stopped,
}

// One report is built at the end of a pass and read once for its line; boxing it gains nothing
// (the report outgrew the lint's bound with the members of Workflow #503 FR-1).
/// How a pass ended, when its line is printed.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PassEnd {
    /// `actingd frame_retention pass <report>`.
    Completed(SweepReport),
    /// `actingd frame_retention pass skipped=frame_refs_incomplete`: nothing was decided.
    Skipped,
}

/// What one statement of a round gave.
enum Step {
    Continue,
    Incomplete,
    Stopped,
}

/// The counts of one pass, printed as one developer line when the pass completes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct SweepReport {
    /// Frames the pass queued to remove or move (live and kept).
    pub(super) frames: u64,
    /// Files removed (live and kept) and their bytes.
    pub(super) deleted: u64,
    pub(super) deleted_bytes: u64,
    pub(super) moved: u64,
    pub(super) moved_bytes: u64,
    /// No file at the object key (or in `kept\`), new since this process started.
    pub(super) absent: u64,
    /// No file at the object key, found by the first pass after a start.
    pub(super) rescanned_absent: u64,
    pub(super) busy: u64,
    pub(super) failed: u64,
    /// Live error and Lab frames the pass's answers move.
    pub(super) kept_error: u64,
    pub(super) kept_lab: u64,
    /// Live frames answered `running`.
    pub(super) running: u64,
    pub(super) rounds: u64,
    pub(super) pass_ms: u64,
    /// Workflow #503 FR-1: live frames answered `running` by an earlier pass that this pass did
    /// not examine: nothing that can end their wait happened.
    pub(super) waiting: u64,
    /// Workflow #503 FR-1: the open runs of the current owner epoch (statement W), the oldest of
    /// them, and how long before the pass start its first frame was captured.
    pub(super) open_runs: u64,
    pub(super) oldest_open_run: Option<RunId>,
    pub(super) oldest_open_age_ms: u64,
    /// Workflow #503 FR-1: live frames statement L gave no row at two pass starts ten minutes
    /// apart, which this process examines no more.
    pub(super) live_unknown: u64,
    /// Workflow #285: files (live and kept frames, diagnostic JSON objects) whose removal came due
    /// since the last completed pass and that a ledger hold kept, and all of them the holds keep so
    /// now.
    pub(super) held: u64,
    pub(super) held_now: u64,
    /// #422 LN-7c Q: kept frames statement K examined.
    pub(super) kept_examined: u64,
    /// Evidence frames removed because an agent or a person confirmed reading them (live and
    /// kept).
    pub(super) removed_confirmed: u64,
    /// Kept evidence frames removed at `frame_retention_evidence_max_age_days`.
    pub(super) removed_expired: u64,
    /// Kept frame files whose artifact this ledger has no record of: left alone (Workflow #503
    /// FR-1: each counted at the one look this process gives it).
    pub(super) kept_unknown: u64,
    /// The SQLite virtual-machine steps of the pass's statements.
    pub(super) query_steps: u64,
    /// The diagnostic JSON objects statement D examined, and those removed with their bytes,
    /// since the last completed pass (between passes and in this pass's rounds); 0 while
    /// `frame_retention_diagnostic_max_age_days` is not set.
    pub(super) diagnostic_examined: u64,
    pub(super) diagnostic_removed: u64,
    pub(super) diagnostic_removed_bytes: u64,
}

impl std::fmt::Display for SweepReport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let oldest_open_run = match &self.oldest_open_run {
            Some(run) => crate::failure_identity::identifier_text(run),
            None => "none".to_owned(),
        };
        write!(
            formatter,
            "frames={} deleted={} deleted_bytes={} moved={} moved_bytes={} absent={} \
             rescanned_absent={} busy={} failed={} kept_error={} kept_lab={} running={} \
             rounds={} pass_ms={} waiting={} open_runs={} oldest_open_run={} \
             oldest_open_age_ms={} live_unknown={} kept_examined={} removed_confirmed={} \
             removed_expired={} kept_unknown={} query_steps={} diagnostic_examined={} \
             diagnostic_removed={} diagnostic_removed_bytes={}",
            self.frames,
            self.deleted,
            self.deleted_bytes,
            self.moved,
            self.moved_bytes,
            self.absent,
            self.rescanned_absent,
            self.busy,
            self.failed,
            self.kept_error,
            self.kept_lab,
            self.running,
            self.rounds,
            self.pass_ms,
            self.waiting,
            self.open_runs,
            oldest_open_run,
            self.oldest_open_age_ms,
            self.live_unknown,
            self.kept_examined,
            self.removed_confirmed,
            self.removed_expired,
            self.kept_unknown,
            self.query_steps,
            self.diagnostic_examined,
            self.diagnostic_removed,
            self.diagnostic_removed_bytes
        )?;
        // Workflow #285: a line that no ledger hold has to do with is as it was.
        if self.held > 0 || self.held_now > 0 {
            write!(formatter, " held={} held_now={}", self.held, self.held_now)?;
        }
        Ok(())
    }
}

/// One failed removal or move: a Warning `runtime.failed` once per object per process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FrameRetentionWarning {
    pub(super) code: HostCode,
    /// The frame that could not be removed or moved; none for the move counter.
    pub(super) artifact_id: Option<ArtifactId>,
    /// The kept folder of a failed move or removal, relative to the state root.
    pub(super) entry: Option<String>,
    pub(super) io_kind: Option<std::io::ErrorKind>,
    pub(super) os_error: Option<i32>,
}

impl FrameRetentionWarning {
    fn new(
        code: HostCode,
        artifact_id: Option<ArtifactId>,
        entry: Option<String>,
        io_kind: Option<std::io::ErrorKind>,
        os_error: Option<i32>,
    ) -> Self {
        Self {
            code,
            artifact_id,
            entry,
            io_kind,
            os_error,
        }
    }

    fn stage(&self) -> actingcommand_contract::outcome::Location {
        match self.code {
            HostCode::FrameRetentionMoveFailed => HostLocation::FrameRetentionMove,
            HostCode::FrameRetentionCounterFailed => HostLocation::FrameRetentionCounter,
            HostCode::FrameRetentionLockRemoveFailed => HostLocation::FrameRetentionLockRemove,
            _ => HostLocation::FrameRetentionRemove,
        }
        .location()
    }

    /// The warning as its record's outcome (ledger revision 3; was a message of `key=value`
    /// tokens): its code with the frame, the kept folder and the OS error as values.
    fn outcome(&self) -> actingcommand_contract::outcome::Outcome {
        let mut outcome = actingcommand_contract::outcome::Outcome::new(self.code)
            .operation(HostLocation::MaintainFrameRetention);
        if let Some(artifact_id) = &self.artifact_id {
            outcome = outcome.artifact_id(crate::failure_identity::identifier_text(artifact_id));
        }
        if let Some(entry) = &self.entry {
            outcome = outcome.entry(entry);
        }
        if let Some(kind) = self.io_kind {
            outcome = outcome.io_kind(actingcommand_contract::outcome::IoKind::from_error_kind(
                kind,
            ));
        }
        if let Some(code) = self.os_error {
            outcome = outcome.os_error(code);
        }
        outcome
    }
}

/// `kept/<date>/<leaf>`, relative to the state root.
fn kept_entry(date: &str, leaf: &str) -> String {
    format!("{KEPT_DIRECTORY}/{date}/{leaf}")
}

/// The artifact id of a kept file's object file `artifact_<hex>.png`.
fn kept_artifact(object_file: &str) -> Option<ArtifactId> {
    let id = object_file.strip_suffix(".png")?;
    serde_json::from_value(serde_json::Value::String(id.to_owned())).ok()
}

/// The artifact ids of the object file names of a listing; a name that is no artifact id is not
/// an object of the store and is skipped (as `live_frame_ids` skips it).
fn artifact_ids(names: BTreeSet<String>) -> BTreeSet<ArtifactId> {
    names
        .into_iter()
        .filter_map(|id| serde_json::from_value(serde_json::Value::String(id)).ok())
        .collect()
}

/// The milliseconds `steps` take at `steps_per_second` (§1.5).
fn paced_ms(steps: u64, steps_per_second: u64) -> u64 {
    steps
        .saturating_mul(1_000)
        .div_ceil(steps_per_second.max(1))
}

impl Pass {
    /// Whether the next statement may start at `now_ms`.
    fn ready(&self, now_ms: u64) -> bool {
        now_ms >= self.due_ms
    }

    /// A statement that started at `started_ms` took `steps`: the next starts no earlier than
    /// that plus `steps` at the rate in effect (read after each statement).
    fn paced(&mut self, started_ms: u64, steps: u64, steps_per_second: u64) {
        self.report.query_steps = self.report.query_steps.saturating_add(steps);
        self.due_ms = started_ms.saturating_add(paced_ms(steps, steps_per_second));
    }

    /// A statement that ran right after the one [`Self::paced`] paced took `steps` more: the next
    /// starts that much later still.
    fn paced_more(&mut self, steps: u64, steps_per_second: u64) {
        self.report.query_steps = self.report.query_steps.saturating_add(steps);
        self.due_ms = self
            .due_ms
            .saturating_add(paced_ms(steps, steps_per_second));
    }

    fn examining(&self) -> bool {
        self.changes_after.is_some() || !self.live.is_empty() || !self.kept.is_empty()
    }
}

impl FrameRetention {
    pub(super) fn new(started_unix_ms: u64, switches: FrameRetentionSwitches) -> Self {
        Self {
            switches,
            moves: KeptMoves::new(started_unix_ms),
            handled: BTreeSet::new(),
            failed: BTreeSet::new(),
            kept_failed: BTreeSet::new(),
            counter_warned: false,
            schedule: BTreeMap::new(),
            waiting: BTreeMap::new(),
            unanswered: BTreeMap::new(),
            unknown: BTreeSet::new(),
            kept_known: BTreeMap::new(),
            kept_unknown_files: BTreeSet::new(),
            seen_through: None,
            pass: None,
            query: None,
            last_pass_start_ms: None,
            completed_passes: 0,
            origin: Instant::now(),
            diagnostics: Diagnostics::default(),
            diagnostic_failure: None,
            materials: None,
            holds: LedgerHolds::default(),
            holds_read_at: None,
            held: BTreeSet::new(),
            held_found: 0,
            held_runs: BTreeMap::new(),
        }
    }

    /// Workflow #285: when the record of the holds the cleaner read last was observed; `None` while it
    /// read none.
    pub(super) const fn holds_read_at(&self) -> Option<u64> {
        self.holds_read_at
    }

    /// Workflow #285: takes `holds`, read from a record observed at `read_at_unix_ms`, for the ones in
    /// effect. When one of before is not among them, every file left for a hold is examined again at the
    /// next pass start, as one new to this process; holds that were only added to keep what they kept.
    pub(super) fn take_holds(&mut self, read_at_unix_ms: Option<u64>, holds: LedgerHolds) {
        self.holds_read_at = read_at_unix_ms;
        let keep_all = holds.keep_all_of(&self.holds);
        self.holds = holds;
        if keep_all {
            return;
        }
        self.held.clear();
        self.diagnostics.held.clear();
        let holds = &self.holds;
        self.held_runs.retain(|run_id, span| {
            holds.touches_run(
                run_id,
                span.first_sequence,
                span.last_sequence,
                span.instance_id.as_ref(),
            )
        });
    }

    /// Workflow #285: how many files past their age, of all three kinds, the holds keep now.
    pub(super) fn held_files(&self) -> u64 {
        (self.held.len() + self.diagnostics.held.len()) as u64
    }

    /// Workflow #285: whether a hold is known to keep the run `run_id` whole, by where its records lay
    /// when they were read for another file of it.
    fn held_by_its_run(&self, run_id: Option<RunId>) -> bool {
        run_id.is_some_and(|run_id| self.held_runs.contains_key(&run_id))
    }

    /// Workflow #285, tests: the holds in effect.
    #[cfg(test)]
    pub(super) const fn holds(&self) -> &LedgerHolds {
        &self.holds
    }

    /// Workflow #285: a record observed at `read_at_unix_ms` that does not read at all: the holds of
    /// before stay in effect.
    pub(super) fn keep_holds(&mut self, read_at_unix_ms: Option<u64>) {
        self.holds_read_at = read_at_unix_ms;
    }

    /// Workflow #285: what the ledger holds say of a file ingested at `at_unix_ms`, of the run `run_id`
    /// and of the application `instance_id` when that is known: a hold keeps it by its run, or by its
    /// time and its application; and by its run's records where a range is among them, which keeps every
    /// run it touches whole. The run's records also name the application of a file that does not. A file whose
    /// application stays unknown counts as any range's. A run found to be kept so is remembered, and no
    /// other file of it reads its records again.
    ///
    /// A read of the run's records that fails (not fatal) settles nothing: that one file stays until
    /// the next pass asks again, the others go on, and the failure is held for the round to report.
    fn ask_holds(
        &mut self,
        answers: &mut dyn FrameAnswers,
        at_unix_ms: u64,
        instance_id: Option<InstanceId>,
        run_id: Option<RunId>,
    ) -> RuntimeHostResult<HoldAnswer> {
        if self.holds.is_empty() {
            return Ok(HoldAnswer::Free);
        }
        if self.held_by_its_run(run_id) {
            return Ok(HoldAnswer::Kept);
        }
        let span = match run_id {
            Some(run_id) if self.holds.has_range() => match answers.span_of_run(run_id) {
                Ok(span) => span,
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => {
                    self.diagnostic_failure.get_or_insert(error);
                    return Ok(HoldAnswer::Unread);
                }
            },
            _ => None,
        };
        let instance_id = instance_id.or_else(|| span.and_then(|span| span.instance_id));
        let of_itself = self.holds.covers(
            None,
            Some(at_unix_ms),
            instance_id.as_ref(),
            run_id.as_ref(),
        );
        let of_its_run = run_id.zip(span).filter(|(run_id, span)| {
            self.holds.touches_run(
                run_id,
                span.first_sequence,
                span.last_sequence,
                instance_id.as_ref(),
            )
        });
        self.held_runs.extend(of_its_run);
        Ok(if of_itself || of_its_run.is_some() {
            HoldAnswer::Kept
        } else {
            HoldAnswer::Free
        })
    }

    /// Workflow #285: whether a live or a kept frame whose removal is due is left where it is, by what
    /// the holds `answer`: one they keep is not asked about again until one is let go, one they could not
    /// be asked of is at the next pass; both then as one new to this process.
    fn leaves(&mut self, id: ArtifactId, answer: HoldAnswer) -> bool {
        if answer == HoldAnswer::Free {
            return false;
        }
        self.schedule.remove(&id);
        self.waiting.remove(&id);
        self.kept_known.remove(&id);
        if answer == HoldAnswer::Kept && self.held.insert(id) {
            self.held_found = self.held_found.saturating_add(1);
        }
        true
    }

    /// Workflow #285: [`Self::leaves`] for a diagnostic JSON object.
    fn leaves_diagnostic(&mut self, id: ArtifactId, answer: HoldAnswer) -> bool {
        if answer == HoldAnswer::Free {
            return false;
        }
        self.diagnostics.pending.remove(&id);
        self.diagnostics.known.remove(&id);
        self.diagnostics.unanswered.remove(&id);
        if answer == HoldAnswer::Kept && self.diagnostics.held.insert(id) {
            self.held_found = self.held_found.saturating_add(1);
        }
        true
    }

    /// Since 0.12.205: how large the materials were at the last pass start, and when that was.
    pub(super) const fn materials(&self) -> Option<MaterialsCount> {
        self.materials
    }

    /// The failure of the diagnostic JSON objects' work that a pass's round held for the round to
    /// report, once.
    pub(super) fn take_diagnostic_failure(&mut self) -> Option<RuntimeHostError> {
        self.diagnostic_failure.take()
    }

    /// Workflow #513: the dedup switches the last pass start took (the start's before the first).
    pub(super) const fn switches(&self) -> FrameRetentionSwitches {
        self.switches
    }

    /// The process's monotonic milliseconds since the cleaner was made.
    pub(super) fn monotonic_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Called by the performance loop after its sampling locks are released. Starts a pass when
    /// none runs and the last one started at least `SWEEP_INTERVAL_MS` ago: it takes the
    /// diagnostic JSON objects' key and walks the live store once ([`Self::list_store`]), hands
    /// the frames' listing to the writer (which keeps the objects of those frames only, §2), lists
    /// `kept\`, opens the pass's frame query on its own connection, whose statements `stop`
    /// interrupts, and asks statement W; once W answered, the diagnostic JSON objects' work of the
    /// pass begins ([`Self::begin_diagnostics`]). Then it runs one round. Between passes a round
    /// is the diagnostic JSON objects' ([`Self::diagnostic_round`]), on the last pass's query while
    /// that work lasts.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn maintain(
        &mut self,
        ledger: &GlobalLedger,
        root: &Path,
        clock: CleanerClock,
        settings: CleanerSettings,
        stop: FrameQueryStop,
        stopping: &dyn Fn() -> bool,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<Option<PassEnd>> {
        ledger.check_writer_health().map_err(ledger_failure)?;
        if self.pass.is_none() {
            if self.last_pass_start_ms.is_some_and(|started| {
                clock.monotonic_ms.saturating_sub(started) < SWEEP_INTERVAL_MS
            }) {
                if let Some(mut query) = self.query.take() {
                    let worked =
                        self.diagnostic_round(&mut query, root, clock, settings, stopping, warn);
                    if self.diagnostics.has_work() {
                        self.query = Some(query);
                    }
                    worked?;
                }
                return Ok(None);
            }
            self.last_pass_start_ms = Some(clock.monotonic_ms);
            self.query = None;
            let LiveStore {
                frames: live,
                json,
                size,
            } = self.list_store(root, settings)?;
            // #422 QR-1: the writer trims its objects to the listing in bounded chunks, so event
            // writes and reads never wait behind the whole trim.
            let live = Arc::new(live);
            if !retain_live_frames_in_chunks(ledger, &live, settings.chunk_frames, stopping)? {
                return Ok(None);
            }
            let live = Arc::unwrap_or_clone(live);
            let kept = list_kept_folders(root).map_err(RuntimeHostError::artifact_read)?;
            self.materials = Some(MaterialsCount {
                size: size.plus(MaterialSize::of_kept(&kept)),
                counted_at_unix_ms: clock.unix_ms,
            });
            let mut query = ledger.frame_query(stop).map_err(ledger_failure)?;
            match self.begin_pass(&mut query, live, kept, clock, settings)? {
                PassStart::Started => {
                    self.query = Some(query);
                    self.begin_diagnostics(&json, clock, settings);
                }
                PassStart::Skipped => return Ok(Some(PassEnd::Skipped)),
                PassStart::Stopped => return Ok(None),
            }
        }
        let Some(mut query) = self.query.take() else {
            return Ok(None);
        };
        let ended = self.round(&mut query, root, clock, settings, stopping, warn);
        // The diagnostic JSON objects' work goes on between passes on the pass's query.
        if self.pass.is_some() || self.diagnostics.has_work() {
            self.query = Some(query);
        }
        ended
    }

    /// A pass start's listing of the live store under `root`, in one walk: first it takes
    /// `frame_retention_diagnostic_max_age_days` from `settings` ([`Diagnostics::take_age`]), so
    /// no failure below leaves an earlier age in effect; then it lists the frames, as
    /// `live_frame_ids` lists them, and the JSON objects only while the key is set. A listing
    /// failure (`ledger_io`) is the round's error, the same with or without the key.
    pub(super) fn list_store(
        &mut self,
        root: &Path,
        settings: CleanerSettings,
    ) -> RuntimeHostResult<LiveStore> {
        self.diagnostics.take_age(settings.diagnostic_max_age_days);
        let json = settings.diagnostic_max_age_days.is_some();
        let listing = list_live_objects(root, json).map_err(|error| {
            RuntimeHostError::relayed_request(
                actingcommand_ledger::LedgerCode::LedgerIo.as_str(),
                actingcommand_ledger::LedgerLocation::QueryFrameRetention
                    .location()
                    .as_str(),
                RuntimeErrorCode::RuntimeUnavailable,
            )
            .with_native_detail(error.to_string())
        })?;
        Ok(LiveStore {
            frames: artifact_ids(listing.frames),
            json: artifact_ids(listing.json),
            size: listing.size,
        })
    }

    /// The diagnostic JSON objects' work of a pass that began at `clock` (statement W answered),
    /// over the JSON objects `listed` by its walk, by `frame_retention_diagnostic_max_age_days` in
    /// `settings`: not set, the work and its memory are dropped (nothing was listed); set, those
    /// due join the objects to examine ([`Diagnostics::begin`]).
    pub(super) fn begin_diagnostics(
        &mut self,
        listed: &BTreeSet<ArtifactId>,
        clock: CleanerClock,
        settings: CleanerSettings,
    ) {
        let Some(days) = settings.diagnostic_max_age_days else {
            self.diagnostics.stop();
            return;
        };
        let changes_known = self.seen_through.is_some();
        self.diagnostics.begin(
            listed,
            clock.unix_ms,
            days.saturating_mul(DAY_MS),
            changes_known,
        );
    }

    /// Between passes, one round of the diagnostic JSON objects' work, as its pace allows: the
    /// removal of at most 16 queued objects within 1 s, each re-checked by statement D at the
    /// round's clock first; else statement D for the next chunk of the objects to examine, at the
    /// clock of the pass start that listed them. A statement that is not answered because the
    /// frame index does not cover the ledger drops the work (the next pass start lists again); so
    /// does a failed statement or read, which is the round's error.
    pub(super) fn diagnostic_round(
        &mut self,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        clock: CleanerClock,
        settings: CleanerSettings,
        stopping: &dyn Fn() -> bool,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        let worked = self.diagnostic_step(answers, root, clock, settings, stopping, warn);
        if worked.is_err() {
            self.diagnostics.drop_work();
        }
        worked
    }

    /// The work of [`Self::diagnostic_round`]; an error leaves objects it took out of the work.
    fn diagnostic_step(
        &mut self,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        clock: CleanerClock,
        settings: CleanerSettings,
        stopping: &dyn Fn() -> bool,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        let Some(max_age_ms) = self.diagnostics.max_age_ms else {
            return Ok(());
        };
        if self.pass.is_some()
            || !self.diagnostics.has_work()
            || stopping()
            || clock.monotonic_ms < self.diagnostics.due_ms
        {
            return Ok(());
        }
        if !self.diagnostics.queue.is_empty() {
            let taken = self.diagnostics.take_queued(RETENTION_ROUND_OBJECTS);
            let answered = match answers.answer_diagnostics(&taken, clock.unix_ms, max_age_ms)? {
                FrameQueryOutcome::Answered { value, steps } => {
                    self.diagnostics
                        .paced(clock.monotonic_ms, steps, settings.steps_per_second);
                    value
                        .into_iter()
                        .map(|answer| (answer.artifact_id, answer))
                        .collect::<BTreeMap<_, _>>()
                }
                FrameQueryOutcome::Incomplete => {
                    self.diagnostics.drop_work();
                    return Ok(());
                }
                FrameQueryOutcome::Stopped => {
                    self.diagnostics.put_back(taken.into_iter());
                    return Ok(());
                }
            };
            let started = Instant::now();
            let budget = Duration::from_millis(RETENTION_ROUND_START_BUDGET_MS);
            let mut left = taken.into_iter();
            for id in left.by_ref() {
                self.act_diagnostic(answers, root, id, answered.get(&id), warn)?;
                if stopping() || started.elapsed() >= budget {
                    break;
                }
            }
            self.diagnostics.put_back(left);
            return Ok(());
        }
        let chunk = settings.chunk_frames.max(1);
        let objects = self
            .diagnostics
            .examine
            .drain(..chunk.min(self.diagnostics.examine.len()))
            .collect::<Vec<_>>();
        let listed_at = self.diagnostics.listed_unix_ms;
        let (answered, steps) = match answers.answer_diagnostics(&objects, listed_at, max_age_ms)? {
            FrameQueryOutcome::Answered { value, steps } => (value, steps),
            FrameQueryOutcome::Incomplete => {
                self.diagnostics.drop_work();
                return Ok(());
            }
            FrameQueryOutcome::Stopped => {
                for id in objects.into_iter().rev() {
                    self.diagnostics.examine.push_front(id);
                }
                return Ok(());
            }
        };
        self.diagnostics
            .paced(clock.monotonic_ms, steps, settings.steps_per_second);
        self.diagnostics.examined = self
            .diagnostics
            .examined
            .saturating_add(objects.len() as u64);
        let rows = answered
            .iter()
            .map(|answer| answer.artifact_id)
            .collect::<BTreeSet<_>>();
        for id in objects.iter().filter(|id| !rows.contains(*id)) {
            self.diagnostics.unanswered_at(*id);
        }
        for answer in &answered {
            // Workflow #285: one of a run a hold is known to keep whole takes no place in the queue.
            let held = answer.action == DiagnosticQueryAction::Remove
                && self.held_by_its_run(Some(answer.run_id));
            if held {
                self.leaves_diagnostic(answer.artifact_id, HoldAnswer::Kept);
            } else {
                self.diagnostics.decide(answer);
            }
        }
        Ok(())
    }

    /// Acts on the queued diagnostic JSON object `id` by the round's answer `answer` of statement
    /// D: removes it, with its use lock, at its object key only when D still answers `remove`,
    /// after reading and authenticating its own `artifact.verified` record, which names its object;
    /// an object D now keeps is scheduled by that answer, and one D no longer answers, or whose
    /// record is not found, is examined at the next pass start. Busy is retried at the next pass
    /// start; absent is done. A removal that fails, or a lock that could not be deleted after its
    /// object, is one Warning, once per object per process, as for a frame; a file that cannot be
    /// deleted keeps its lock. Workflow #285: an object a ledger hold keeps is not removed.
    fn act_diagnostic(
        &mut self,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        id: ArtifactId,
        answer: Option<&DiagnosticAnswer>,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        let Some(answer) = answer else {
            self.diagnostics.pending.remove(&id);
            self.diagnostics.known.remove(&id);
            return Ok(());
        };
        if answer.action != DiagnosticQueryAction::Remove {
            self.diagnostics.decide(answer);
            return Ok(());
        }
        // Workflow #285: what a ledger hold keeps stays until a hold is let go; what they could not be
        // asked of is examined at the next pass start. Its application is its run's.
        let held = self.ask_holds(
            answers,
            answer.created_at_unix_ms,
            None,
            Some(answer.run_id),
        )?;
        if self.leaves_diagnostic(id, held) {
            return Ok(());
        }
        let reference = answers.verified_diagnostic(id)?;
        let diagnostics = &mut self.diagnostics;
        diagnostics.pending.remove(&id);
        diagnostics.known.remove(&id);
        let Some(reference) = reference else {
            return Ok(());
        };
        let bytes = reference.byte_count;
        let result = remove_diagnostic_file(root, &reference);
        let lock_left = result.as_ref().ok().and_then(|outcome| outcome.lock_left());
        match result {
            Ok(FrameFileOutcome::Removed | FrameFileOutcome::RemovedLockLeft(_)) => {
                diagnostics.removed = diagnostics.removed.saturating_add(1);
                diagnostics.removed_bytes = diagnostics.removed_bytes.saturating_add(bytes);
                diagnostics.done.insert(id);
            }
            // A removal moves nothing; absent is done.
            Ok(
                FrameFileOutcome::Absent
                | FrameFileOutcome::Moved
                | FrameFileOutcome::MovedLockLeft(_),
            ) => {
                diagnostics.done.insert(id);
            }
            // Retried by the next pass start, as an object new to this process.
            Ok(FrameFileOutcome::Busy) => {}
            Err(error) => {
                diagnostics.failed.insert(id);
                return warn(&FrameRetentionWarning::new(
                    HostCode::FrameRetentionRemoveFailed,
                    Some(id),
                    None,
                    error.io_error_kind(),
                    error.raw_os_error(),
                ));
            }
        }
        if let Some(left) = lock_left {
            warn(&FrameRetentionWarning::new(
                HostCode::FrameRetentionLockRemoveFailed,
                Some(id),
                None,
                Some(left.io_kind),
                left.os_error,
            ))?;
        }
        Ok(())
    }

    /// Begins a pass over the live frames `live` (the store's listing) and the kept listing
    /// `kept`: statement W, then the frames due for examination (§1.4). Workflow #503 FR-1: a
    /// frame W held and no longer holds is due now; the frames statement C makes due are added
    /// by the pass's first step. Workflow #513: the pass takes the dedup switches of `settings` and
    /// keeps them to its end, its re-checks included; switches other than the last pass's make every
    /// live frame waiting for its decision age due now, as a start with them does, since its class
    /// can be another one.
    pub(super) fn begin_pass(
        &mut self,
        answers: &mut dyn FrameAnswers,
        live: BTreeSet<ArtifactId>,
        kept: Vec<KeptLeafListing>,
        clock: CleanerClock,
        settings: CleanerSettings,
    ) -> RuntimeHostResult<PassStart> {
        self.pass = None;
        let (waits, steps) = match answers.answer_waits()? {
            FrameQueryOutcome::Answered { value, steps } => (value, steps),
            FrameQueryOutcome::Incomplete => return Ok(PassStart::Skipped),
            FrameQueryOutcome::Stopped => return Ok(PassStart::Stopped),
        };
        if self.switches != settings.switches {
            self.switches = settings.switches;
            self.schedule.clear();
            // Workflow #285: a frame left for a ledger hold can be of another class now too.
            self.held.clear();
        }
        // A frame that left the store is forgotten.
        self.handled.retain(|id| live.contains(id));
        self.failed.retain(|id| live.contains(id));
        self.schedule.retain(|id, _| live.contains(id));
        self.waiting.retain(|id, _| live.contains(id));
        self.unanswered.retain(|id, _| live.contains(id));
        self.unknown.retain(|id| live.contains(id));
        let now = clock.unix_ms;
        // Until a pass completed, statement C has no head to read after: every waiting frame and
        // every kept frame is due.
        let changes_known = self.seen_through.is_some();
        let examined = live
            .iter()
            .filter(|id| {
                !self.handled.contains(*id)
                    && !self.failed.contains(*id)
                    && !self.unknown.contains(*id)
                    && !self.held.contains(*id)
                    && self.schedule.get(*id).is_none_or(|due| *due <= now)
                    && self
                        .waiting
                        .get(*id)
                        .is_none_or(|waiting| !changes_known || waiting.released(&waits))
            })
            .copied()
            .collect::<VecDeque<_>>();
        let waiting = self
            .waiting
            .values()
            .filter(|waiting| changes_known && !waiting.released(&waits))
            .count() as u64;
        let mut kept_files = BTreeMap::new();
        for leaf in kept {
            for file in leaf.files {
                if let Some(id) = kept_artifact(&file.object_file) {
                    kept_files.entry(id).or_insert(KeptFile {
                        date: leaf.date.clone(),
                        leaf: leaf.leaf.clone(),
                        file_name: file.file_name,
                        byte_count: file.byte_count,
                    });
                }
            }
        }
        // A kept file a person removed is not in the listing: it is forgotten at this pass start.
        self.kept_failed.retain(|id| kept_files.contains_key(id));
        self.held
            .retain(|id| live.contains(id) || kept_files.contains_key(id));
        self.kept_known.retain(|id, _| kept_files.contains_key(id));
        self.kept_unknown_files
            .retain(|id| kept_files.contains_key(id));
        let evidence_max_age_ms = settings.evidence_max_age_days.saturating_mul(DAY_MS);
        // A kept frame is due when new to this process and at its maximum age (the one in effect
        // at this pass start); a kept file K gave no row is not looked at again.
        let kept = kept_files
            .keys()
            .filter(|id| {
                !self.kept_failed.contains(*id)
                    && !self.kept_unknown_files.contains(*id)
                    && !self.held.contains(*id)
                    && self.kept_known.get(*id).is_none_or(|known| {
                        !changes_known || known.at.saturating_add(evidence_max_age_ms) <= now
                    })
            })
            .copied()
            .collect::<VecDeque<_>>();
        let listed = examined.iter().chain(kept.iter()).copied().collect();
        let mut report = SweepReport {
            waiting,
            open_runs: waits.open_runs().len() as u64,
            ..SweepReport::default()
        };
        if let Some(oldest) = waits
            .open_runs()
            .iter()
            .min_by_key(|run| run.first_at_unix_ms)
        {
            report.oldest_open_run = Some(oldest.run_id);
            report.oldest_open_age_ms = now.saturating_sub(oldest.first_at_unix_ms);
        }
        let mut pass = Pass {
            started_ms: clock.monotonic_ms,
            started_unix_ms: now,
            waits,
            changes_after: self.seen_through,
            listed,
            settings: FrameQuerySettings {
                now_unix_ms: now,
                switches: self.switches,
                evidence_max_age_ms,
            },
            live: examined,
            kept,
            kept_files,
            queue: VecDeque::new(),
            due_ms: clock.monotonic_ms,
            report,
        };
        pass.paced(clock.monotonic_ms, steps, settings.steps_per_second);
        self.pass = Some(pass);
        Ok(PassStart::Started)
    }

    /// One round: while the pace lets a statement start, at most one re-check of up to 16 queued
    /// frames, acted on by its answer, and the examination of the next chunks. Returns how the
    /// pass ended, when it did and its line is printed (an idle pass after the first prints
    /// nothing). A failed statement ends the pass: the next one starts after the interval.
    pub(super) fn round(
        &mut self,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        clock: CleanerClock,
        settings: CleanerSettings,
        stopping: &dyn Fn() -> bool,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<Option<PassEnd>> {
        let Some(mut pass) = self.pass.take() else {
            return Ok(None);
        };
        pass.report.rounds += 1;
        pass.settings.now_unix_ms = clock.unix_ms;
        let mut acted = false;
        loop {
            if stopping() || !pass.ready(clock.monotonic_ms) {
                break;
            }
            let step = if !pass.queue.is_empty() {
                if acted {
                    break;
                }
                acted = true;
                self.act(&mut pass, answers, root, clock, settings, stopping, warn)?
            } else if pass.examining() {
                self.examine(&mut pass, answers, clock, settings)?
            } else {
                break;
            };
            match step {
                Step::Continue => {}
                Step::Incomplete => return Ok(Some(PassEnd::Skipped)),
                Step::Stopped => return Ok(None),
            }
        }
        if !pass.queue.is_empty() || pass.examining() {
            self.pass = Some(pass);
            return Ok(None);
        }
        // Workflow #503 FR-1: the next pass's statement C reads after this pass's W; a pass that
        // did not complete leaves the bound where it was, so nothing it did not examine is lost.
        self.seen_through = Some(pass.waits.head());
        let mut report = pass.report;
        report.pass_ms = clock.monotonic_ms.saturating_sub(pass.started_ms);
        // The diagnostic JSON objects' counts since the last completed pass.
        report.diagnostic_examined = std::mem::take(&mut self.diagnostics.examined);
        report.diagnostic_removed = std::mem::take(&mut self.diagnostics.removed);
        report.diagnostic_removed_bytes = std::mem::take(&mut self.diagnostics.removed_bytes);
        report.held = std::mem::take(&mut self.held_found);
        report.held_now = self.held_files();
        self.completed_passes += 1;
        Ok((self.completed_passes == 1
            || report.frames > 0
            || report.diagnostic_removed > 0
            || report.held > 0)
            .then_some(PassEnd::Completed(report)))
    }

    /// The next chunk of live frames (statement L), else of kept frames (statement K); queues the
    /// frames to act on and schedules the others (§1.4). Statement L examines at the pass
    /// start's clock, the one W answered at (review F1): W lists the runs open then, so a frame
    /// is settled only if every run that can hold it back had begun by then. A later round's
    /// clock would settle a frame captured in the 30 s before the pass start while a run that
    /// started after it, which W does not hold, still waits for it.
    fn examine(
        &mut self,
        pass: &mut Pass,
        answers: &mut dyn FrameAnswers,
        clock: CleanerClock,
        settings: CleanerSettings,
    ) -> RuntimeHostResult<Step> {
        // Workflow #503 FR-1: statement C first, once the process completed a pass.
        if let Some(after) = pass.changes_after.take() {
            let (changes, steps) = match answers.answer_changes(after)? {
                FrameQueryOutcome::Answered { value, steps } => (value, steps),
                FrameQueryOutcome::Incomplete => return Ok(Step::Incomplete),
                FrameQueryOutcome::Stopped => return Ok(Step::Stopped),
            };
            pass.paced(clock.monotonic_ms, steps, settings.steps_per_second);
            self.add_changed(pass, &changes);
            self.diagnostics.wake(&changes);
            return Ok(Step::Continue);
        }
        let chunk = settings.chunk_frames.max(1);
        if !pass.live.is_empty() {
            let frames = pass
                .live
                .drain(..chunk.min(pass.live.len()))
                .collect::<Vec<_>>();
            let examined_at = FrameQuerySettings {
                now_unix_ms: pass.started_unix_ms,
                ..pass.settings
            };
            let (answered, steps) = match answers.answer_live(&frames, &pass.waits, &examined_at)? {
                FrameQueryOutcome::Answered { value, steps } => (value, steps),
                FrameQueryOutcome::Incomplete => return Ok(Step::Incomplete),
                FrameQueryOutcome::Stopped => return Ok(Step::Stopped),
            };
            pass.paced(clock.monotonic_ms, steps, settings.steps_per_second);
            let rows = answered
                .iter()
                .map(|answer| answer.artifact_id)
                .collect::<BTreeSet<_>>();
            for id in frames.iter().filter(|id| !rows.contains(*id)) {
                self.unanswered_at(pass, *id);
            }
            for answer in answered {
                self.decide_live(pass, &answer);
            }
            return Ok(Step::Continue);
        }
        let frames = pass
            .kept
            .drain(..chunk.min(pass.kept.len()))
            .collect::<Vec<_>>();
        let (answered, steps) = match answers.answer_kept(&frames, &pass.settings)? {
            FrameQueryOutcome::Answered { value, steps } => (value, steps),
            FrameQueryOutcome::Incomplete => return Ok(Step::Incomplete),
            FrameQueryOutcome::Stopped => return Ok(Step::Stopped),
        };
        pass.paced(clock.monotonic_ms, steps, settings.steps_per_second);
        pass.report.kept_examined += frames.len() as u64;
        let known = answered
            .iter()
            .map(|answer| answer.artifact_id)
            .collect::<BTreeSet<_>>();
        for id in frames.iter().filter(|id| !known.contains(*id)) {
            pass.report.kept_unknown += 1;
            self.kept_unknown_files.insert(*id);
        }
        for answer in answered {
            self.kept_known.insert(
                answer.artifact_id,
                KeptKnown {
                    at: answer.created_at_unix_ms,
                    run: answer.run_id,
                },
            );
            if matches!(
                answer.action,
                FrameQueryAction::RemoveConfirmed | FrameQueryAction::RemoveExpired
            ) {
                // Workflow #285: as a live frame ([`Self::decide_live`]).
                if self.held_by_its_run(answer.run_id) {
                    self.leaves(answer.artifact_id, HoldAnswer::Kept);
                    continue;
                }
                pass.report.frames += 1;
                pass.queue.push_back(Queued::Kept(answer.artifact_id));
            }
        }
        Ok(Step::Continue)
    }

    /// Workflow #503 FR-1: the frames statement C's answer `changes` makes due in this pass: a
    /// waiting frame W does not hold whose run, lease or capture closed (any such frame, after a
    /// start or a takeover), and a kept frame a read confirmation names, by itself or by its run.
    fn add_changed(&self, pass: &mut Pass, changes: &FrameChanges) {
        for (id, waiting) in &self.waiting {
            if !waiting.still_held(&pass.waits)
                && waiting.closed_by(changes)
                && pass.listed.insert(*id)
            {
                pass.live.push_back(*id);
                pass.report.waiting = pass.report.waiting.saturating_sub(1);
            }
        }
        for (id, known) in &self.kept_known {
            let confirmed = changes.confirmed_artifacts.contains(id)
                || known
                    .run
                    .is_some_and(|run| changes.confirmed_runs.contains(&run));
            if confirmed && !self.kept_failed.contains(id) && pass.listed.insert(*id) {
                pass.kept.push_back(*id);
            }
        }
    }

    /// Workflow #503 FR-1: a live frame statement L gave no row at this pass start: not settled
    /// then, or not known to the ledger by its verified record and its pin, or with an eviction
    /// intent. It is examined at the next pass; given no row again at a pass start at least
    /// `SWEEP_INTERVAL_MS` (past any frame's settle age) after the first, it is unknown to this
    /// process: counted `live_unknown` once and not examined again until a restart.
    fn unanswered_at(&mut self, pass: &mut Pass, id: ArtifactId) {
        let first = *self.unanswered.entry(id).or_insert(pass.started_unix_ms);
        // Review of #1896: a frame that waited and is given no row now waits for nothing; left
        // among the waiting frames it would not be listed at the next pass.
        self.waiting.remove(&id);
        if pass.started_unix_ms.saturating_sub(first) >= SWEEP_INTERVAL_MS {
            self.unanswered.remove(&id);
            self.schedule.remove(&id);
            self.unknown.insert(id);
            pass.report.live_unknown += 1;
        }
    }

    /// Workflow #503 FR-1: a frame answered `running` waits for what can end it: the end of the
    /// open runs of `waits` that hold it, else a close of its own run, lease or capture.
    fn wait(&mut self, waits: &FrameWaits, answer: &LiveFrameAnswer) {
        self.waiting.insert(
            answer.artifact_id,
            Waiting {
                at: answer.created_at_unix_ms,
                instance: answer.instance_id,
                run: answer.run_id,
                lease: answer.lease_id,
                frame: answer.frame_id,
                held: waits.holds(answer.instance_id.as_ref(), answer.created_at_unix_ms),
            },
        );
    }

    /// A live frame's answer at its examination: queued when it is acted on, else examined again
    /// at its next decision age (`keep` at 1 day, `keep_resource` at 7 days) or, running, when
    /// what holds it can have ended (Workflow #503 FR-1).
    fn decide_live(&mut self, pass: &mut Pass, answer: &LiveFrameAnswer) {
        let id = answer.artifact_id;
        let at = answer.created_at_unix_ms;
        self.unanswered.remove(&id);
        self.waiting.remove(&id);
        match answer.action {
            FrameQueryAction::Running => {
                pass.report.running += 1;
                self.schedule.remove(&id);
                self.wait(&pass.waits, answer);
            }
            FrameQueryAction::Keep => {
                self.schedule.insert(id, at.saturating_add(DAY_MS));
            }
            FrameQueryAction::KeepResource => {
                self.schedule
                    .insert(id, at.saturating_add(READING_DAYS * DAY_MS));
            }
            FrameQueryAction::RemoveExpired => {
                self.schedule.remove(&id);
            }
            // Workflow #285: due, and a ledger hold surely keeps it by what the answer says, or its run
            // by what was read of it for another file: it does not take a place in the queue. What only
            // its run's records tell is asked as it is acted on.
            action
                if action.removes()
                    && (self.held_by_its_run(answer.run_id)
                        || self.holds.covers(
                            None,
                            Some(at),
                            answer.instance_id.as_ref(),
                            answer.run_id.as_ref(),
                        )) =>
            {
                self.leaves(id, HoldAnswer::Kept);
            }
            action => {
                match action {
                    FrameQueryAction::MoveLab => pass.report.kept_lab += 1,
                    FrameQueryAction::MoveError => pass.report.kept_error += 1,
                    _ => {}
                }
                self.schedule.remove(&id);
                pass.report.frames += 1;
                pass.queue.push_back(Queued::Live(id));
            }
        }
    }

    /// At most 16 queued frames within 1 s, each re-checked on a fresh snapshot (statements L
    /// and K for those frames only, with the pass's W) and acted on by that answer (§1.2, "Never
    /// a stale class"). The re-check runs at the round's clock: a queued live frame was settled
    /// at the pass start, so a run that began after W is more than its window after it. A frame
    /// that is absent costs a stat and no action. The room the frames leave of the 16 objects goes
    /// to queued diagnostic JSON objects (frames first), re-checked by statement D at the round's
    /// clock and removed in the time the frames leave of the 1 s ([`Self::act_diagnostics`]).
    #[allow(clippy::too_many_arguments)]
    fn act(
        &mut self,
        pass: &mut Pass,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        clock: CleanerClock,
        settings: CleanerSettings,
        stopping: &dyn Fn() -> bool,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<Step> {
        let taken = pass
            .queue
            .drain(..RETENTION_ROUND_OBJECTS.min(pass.queue.len()))
            .collect::<Vec<_>>();
        // The room the frames leave for the diagnostic JSON objects, taken once they are done.
        let room = RETENTION_ROUND_OBJECTS.saturating_sub(taken.len());
        let live = taken
            .iter()
            .filter_map(|queued| match queued {
                Queued::Live(id) => Some(*id),
                Queued::Kept(_) => None,
            })
            .collect::<Vec<_>>();
        let kept = taken
            .iter()
            .filter_map(|queued| match queued {
                Queued::Kept(id) => Some(*id),
                Queued::Live(_) => None,
            })
            .collect::<Vec<_>>();
        let mut steps = 0_u64;
        let mut live_answers = BTreeMap::new();
        if !live.is_empty() {
            match answers.answer_live(&live, &pass.waits, &pass.settings)? {
                FrameQueryOutcome::Answered { value, steps: used } => {
                    steps = steps.saturating_add(used);
                    live_answers
                        .extend(value.into_iter().map(|answer| (answer.artifact_id, answer)));
                }
                FrameQueryOutcome::Incomplete => return Ok(Step::Incomplete),
                FrameQueryOutcome::Stopped => return Ok(Step::Stopped),
            }
        }
        let mut kept_answers = BTreeMap::new();
        if !kept.is_empty() {
            match answers.answer_kept(&kept, &pass.settings)? {
                FrameQueryOutcome::Answered { value, steps: used } => {
                    steps = steps.saturating_add(used);
                    kept_answers
                        .extend(value.into_iter().map(|answer| (answer.artifact_id, answer)));
                }
                FrameQueryOutcome::Incomplete => return Ok(Step::Incomplete),
                FrameQueryOutcome::Stopped => return Ok(Step::Stopped),
            }
        }
        pass.paced(clock.monotonic_ms, steps, settings.steps_per_second);
        let started = Instant::now();
        let budget = Duration::from_millis(RETENTION_ROUND_START_BUDGET_MS);
        let mut left = taken.into_iter();
        for queued in left.by_ref() {
            // A frame not answered now (its pin or record changed) is examined at the next pass.
            match queued {
                Queued::Live(id) => {
                    if let Some(answer) = live_answers.get(&id) {
                        self.act_live(pass, answers, root, answer, warn)?;
                    }
                }
                Queued::Kept(id) => {
                    if let Some(answer) = kept_answers.get(&id) {
                        self.act_kept(pass, answers, root, answer, warn)?;
                    }
                }
            }
            if stopping() || started.elapsed() >= budget {
                break;
            }
        }
        // What the round did not reach goes back to the front of the queue, re-checked again.
        for queued in left.rev() {
            pass.queue.push_front(queued);
        }
        // Then the diagnostic JSON objects, in the room and the time the frames left. Their
        // failure ends or voids nothing of the frames' pass: a fatal one stops the Runtime as the
        // frames' does; any other drops their work until the next pass start lists again and is
        // held for the round to report.
        if let Err(error) =
            self.act_diagnostics(pass, answers, root, room, started, settings, stopping, warn)
        {
            if error.is_fatal() {
                return Err(error);
            }
            self.diagnostics.drop_work();
            self.diagnostic_failure = Some(error);
        }
        Ok(Step::Continue)
    }

    /// At most `room` queued diagnostic JSON objects (none while the key is not set), while the
    /// round's 1 s that began at `started` lasts: re-checked by statement D at the round's clock,
    /// whose steps join the round's pace, then acted on by that answer ([`Self::act_diagnostic`]);
    /// the objects the time did not reach go back to the front of the queue. A statement D that is
    /// not answered because the frame index does not cover the ledger drops the work (the next
    /// pass start lists again); a stopped one puts its objects back.
    #[allow(clippy::too_many_arguments)]
    fn act_diagnostics(
        &mut self,
        pass: &mut Pass,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        room: usize,
        started: Instant,
        settings: CleanerSettings,
        stopping: &dyn Fn() -> bool,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        let budget = Duration::from_millis(RETENTION_ROUND_START_BUDGET_MS);
        let Some(max_age_ms) = self.diagnostics.max_age_ms else {
            return Ok(());
        };
        if room == 0 || stopping() || started.elapsed() >= budget {
            return Ok(());
        }
        let objects = self.diagnostics.take_queued(room);
        if objects.is_empty() {
            return Ok(());
        }
        let answered =
            match answers.answer_diagnostics(&objects, pass.settings.now_unix_ms, max_age_ms)? {
                FrameQueryOutcome::Answered { value, steps } => {
                    pass.paced_more(steps, settings.steps_per_second);
                    value
                        .into_iter()
                        .map(|answer| (answer.artifact_id, answer))
                        .collect::<BTreeMap<_, _>>()
                }
                FrameQueryOutcome::Incomplete => {
                    self.diagnostics.drop_work();
                    return Ok(());
                }
                FrameQueryOutcome::Stopped => {
                    self.diagnostics.put_back(objects.into_iter());
                    return Ok(());
                }
            };
        let mut left = objects.into_iter();
        for id in left.by_ref() {
            self.act_diagnostic(answers, root, id, answered.get(&id), warn)?;
            if stopping() || started.elapsed() >= budget {
                break;
            }
        }
        self.diagnostics.put_back(left);
        Ok(())
    }

    /// Acts on a live frame by the round's answer: removes it or moves it into its kept folder,
    /// at its object key only; a frame now running or kept is examined again by its schedule.
    fn act_live(
        &mut self,
        pass: &mut Pass,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        answer: &LiveFrameAnswer,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        let id = answer.artifact_id;
        let action = answer.action;
        if !action.removes() && !action.moves() {
            self.decide_live_again(&pass.waits, answer);
            return Ok(());
        }
        // The frame's own verified record, authenticated, names its object.
        let Some(frame) = answers.verified_frame(id)? else {
            return Ok(());
        };
        // Workflow #285: a frame a ledger hold keeps is not removed. Its move into `kept\` goes on, and
        // the hold keeps it there.
        if action.removes() {
            let held = self.ask_holds(
                answers,
                answer.created_at_unix_ms,
                Some(frame.instance_id),
                frame.run_id,
            )?;
            if self.leaves(id, held) {
                return Ok(());
            }
        }
        let folder = match action {
            FrameQueryAction::MoveLab => Some(answers.kept_folder(&frame, true)?),
            FrameQueryAction::MoveError => Some(answers.kept_folder(&frame, false)?),
            _ => None,
        };
        let reference = &frame.reference;
        let bytes = reference.byte_count;
        let result = match &folder {
            None => remove_frame_file(root, reference),
            Some(folder) => move_frame_file(
                root,
                reference,
                &folder.date,
                &folder.leaf,
                &folder.file_name,
            ),
        };
        // Workflow #411 A29: a removed or moved frame whose use lock could not be deleted.
        let lock_left = result.as_ref().ok().and_then(|outcome| outcome.lock_left());
        let report = &mut pass.report;
        match result {
            Ok(FrameFileOutcome::Absent) => {
                if self.completed_passes == 0 {
                    report.rescanned_absent += 1;
                } else {
                    report.absent += 1;
                }
                self.handled.insert(id);
            }
            Ok(FrameFileOutcome::Removed | FrameFileOutcome::RemovedLockLeft(_)) => {
                report.deleted += 1;
                report.deleted_bytes = report.deleted_bytes.saturating_add(bytes);
                if action == FrameQueryAction::RemoveConfirmed {
                    report.removed_confirmed += 1;
                }
                self.handled.insert(id);
            }
            Ok(FrameFileOutcome::Moved | FrameFileOutcome::MovedLockLeft(_)) => {
                report.moved += 1;
                report.moved_bytes = report.moved_bytes.saturating_add(bytes);
                self.handled.insert(id);
                if let Err(error) = self.moves.record_move(root)
                    && !self.counter_warned
                {
                    // The frame moved; only the counter that tells other processes to look
                    // again is behind, until the next move writes it.
                    self.counter_warned = true;
                    warn(&FrameRetentionWarning::new(
                        HostCode::FrameRetentionCounterFailed,
                        None,
                        Some(format!("{KEPT_DIRECTORY}/.moves")),
                        Some(error.kind()),
                        error.raw_os_error(),
                    ))?;
                }
            }
            Ok(FrameFileOutcome::Busy) => {
                report.busy += 1;
            }
            Err(error) => {
                report.failed += 1;
                self.failed.insert(id);
                let (code, entry) = match &folder {
                    None => (HostCode::FrameRetentionRemoveFailed, None),
                    Some(folder) => (
                        HostCode::FrameRetentionMoveFailed,
                        Some(kept_entry(&folder.date, &folder.leaf)),
                    ),
                };
                warn(&FrameRetentionWarning::new(
                    code,
                    Some(id),
                    entry,
                    error.io_error_kind(),
                    error.raw_os_error(),
                ))?;
            }
        }
        // The frame counts as removed or moved; only its lock stays, reported once (the frame
        // is handled, so it is never visited again by this process).
        if let Some(left) = lock_left {
            warn(&FrameRetentionWarning::new(
                HostCode::FrameRetentionLockRemoveFailed,
                Some(id),
                None,
                Some(left.io_kind),
                left.os_error,
            ))?;
        }
        if self.handled.contains(&id) || self.failed.contains(&id) {
            self.schedule.remove(&id);
            self.waiting.remove(&id);
        }
        Ok(())
    }

    /// A queued live frame the round's answer no longer acts on: scheduled by that answer; one
    /// now running waits for what holds it (Workflow #503 FR-1).
    fn decide_live_again(&mut self, waits: &FrameWaits, answer: &LiveFrameAnswer) {
        let id = answer.artifact_id;
        self.waiting.remove(&id);
        match answer.action {
            FrameQueryAction::Running => {
                self.schedule.remove(&id);
                self.wait(waits, answer);
            }
            FrameQueryAction::Keep => {
                self.schedule
                    .insert(id, answer.created_at_unix_ms.saturating_add(DAY_MS));
            }
            FrameQueryAction::KeepResource => {
                self.schedule.insert(
                    id,
                    answer
                        .created_at_unix_ms
                        .saturating_add(READING_DAYS * DAY_MS),
                );
            }
            _ => {
                self.schedule.remove(&id);
            }
        }
    }

    /// Removes a kept evidence frame the round's answer still removes (confirmed or expired),
    /// with its empty leaf and date folder; a kept frame now kept stays, and so does (Workflow #285)
    /// one a ledger hold keeps.
    fn act_kept(
        &mut self,
        pass: &mut Pass,
        answers: &mut dyn FrameAnswers,
        root: &Path,
        answer: &KeptFrameAnswer,
        warn: &mut dyn FnMut(&FrameRetentionWarning) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        let id = answer.artifact_id;
        if !matches!(
            answer.action,
            FrameQueryAction::RemoveConfirmed | FrameQueryAction::RemoveExpired
        ) {
            return Ok(());
        }
        let Some(file) = pass.kept_files.get(&id).cloned() else {
            return Ok(());
        };
        // Workflow #285: statement K does not say whose the frame is, and only a range that names its
        // application asks: the records of the frame's run say it, and of a frame of no run its own
        // record. One that cannot be read now (not fatal) leaves this frame alone to the next pass, as a
        // run's do.
        let instance_id = if answer.run_id.is_none() && self.holds.names_instance() {
            match answers.verified_frame(id) {
                Ok(frame) => frame.map(|frame| frame.instance_id),
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => {
                    self.diagnostic_failure.get_or_insert(error);
                    self.leaves(id, HoldAnswer::Unread);
                    return Ok(());
                }
            }
        } else {
            None
        };
        let held = self.ask_holds(
            answers,
            answer.created_at_unix_ms,
            instance_id,
            answer.run_id,
        )?;
        if self.leaves(id, held) {
            return Ok(());
        }
        let entry = kept_entry(&file.date, &file.leaf);
        let report = &mut pass.report;
        let removal = match remove_kept_frame_file(root, &file.date, &file.leaf, &file.file_name) {
            Ok(removal) => removal,
            Err(error) => {
                report.failed += 1;
                self.kept_failed.insert(id);
                return warn(&FrameRetentionWarning::new(
                    HostCode::FrameRetentionRemoveFailed,
                    Some(id),
                    Some(entry),
                    error.io_error_kind(),
                    error.raw_os_error(),
                ));
            }
        };
        match removal.outcome {
            FrameFileOutcome::Removed | FrameFileOutcome::RemovedLockLeft(_) => {
                report.deleted += 1;
                report.deleted_bytes = report.deleted_bytes.saturating_add(file.byte_count);
                if answer.action == FrameQueryAction::RemoveConfirmed {
                    report.removed_confirmed += 1;
                } else {
                    report.removed_expired += 1;
                }
            }
            FrameFileOutcome::Absent => report.absent += 1,
            FrameFileOutcome::Busy => {
                // Retried by the next pass (Workflow #503 FR-1: as a frame new to this process).
                report.busy += 1;
                self.kept_known.remove(&id);
            }
            FrameFileOutcome::Moved | FrameFileOutcome::MovedLockLeft(_) => {}
        }
        if let Some(left) = removal.outcome.lock_left() {
            warn(&FrameRetentionWarning::new(
                HostCode::FrameRetentionLockRemoveFailed,
                Some(id),
                Some(entry),
                Some(left.io_kind),
                left.os_error,
            ))?;
        }
        if let Some((folder, left)) = removal.folder_left {
            warn(&FrameRetentionWarning::new(
                HostCode::FrameRetentionRemoveFailed,
                Some(id),
                Some(folder),
                Some(left.io_kind),
                left.os_error,
            ))?;
        }
        Ok(())
    }

    /// Startup recovery of eviction intents left without their outcome (a v0.11.4 Runtime's
    /// hard stop between an intent and its unlink). It completes before provider assembly or
    /// normal work admission, and admits no new intent.
    pub(super) fn recover(
        ledger: &GlobalLedger,
        artifacts: &ArtifactStore,
        deadline: Instant,
    ) -> RuntimeHostResult<()> {
        let mut recovery = EvictionRecovery::default();
        loop {
            if Instant::now() >= deadline {
                return Err(failure(HostCode::ArtifactEvictionRecoveryDeadline));
            }
            // Each round starts from the remaining original intents.
            recovery.after = None;
            let round = recovery.round(ledger, artifacts, &|| Instant::now() >= deadline)?;
            if !round.recovering {
                return Ok(());
            }
            if round.completed == 0 {
                return Err(failure(HostCode::ArtifactEvictionRecoveryDeferred));
            }
        }
    }
}

/// The scan cursor of startup recovery; eligibility belongs to the GlobalLedger.
#[derive(Default)]
struct EvictionRecovery {
    after: Option<ArtifactId>,
}

struct RecoveryRound {
    recovering: bool,
    completed: usize,
}

impl EvictionRecovery {
    fn round(
        &mut self,
        ledger: &GlobalLedger,
        artifacts: &ArtifactStore,
        stopping: &impl Fn() -> bool,
    ) -> RuntimeHostResult<RecoveryRound> {
        ledger.check_writer_health().map_err(ledger_failure)?;
        let started = Instant::now();
        let candidates = ledger
            .retention_candidates(self.after)
            .map_err(ledger_failure)?;
        if candidates.references.len() > RETENTION_ROUND_OBJECTS {
            return Err(failure(HostCode::ArtifactRetentionCandidateBoundExceeded));
        }
        let mut round = RecoveryRound {
            recovering: candidates.recovery_pending,
            completed: 0,
        };
        if !round.recovering {
            return Ok(round);
        }
        let mut removed_bytes = 0_u64;
        for reference in &candidates.references {
            if stopping()
                || started.elapsed() >= Duration::from_millis(RETENTION_ROUND_START_BUDGET_MS)
            {
                return Ok(round);
            }
            self.after = Some(reference.artifact_id);
            if candidates.ineligible.contains(&reference.artifact_id) {
                continue;
            }
            if reference.byte_count > RETENTION_ROUND_BYTES.saturating_sub(removed_bytes) {
                continue;
            }
            // The writer never waits for this cross-process, try-only material guard.
            let Some(guard) = try_artifact_delete_guard(artifacts.root(), reference)
                .map_err(RuntimeHostError::artifact)?
            else {
                continue;
            };
            if stopping() {
                return Ok(round);
            }
            match ledger
                .admit_artifact_eviction(guard)
                .map_err(ledger_failure)?
            {
                ArtifactEvictionAdmission::Deferred => {}
                ArtifactEvictionAdmission::Committed(permit) => {
                    // Once intent is durable, shutdown waits for this outcome or its explicit error.
                    ledger
                        .finish_artifact_eviction(permit)
                        .map_err(ledger_failure)?;
                    removed_bytes = removed_bytes
                        .checked_add(reference.byte_count)
                        .ok_or_else(|| failure(HostCode::ArtifactRetentionByteCountOverflow))?;
                    round.completed += 1;
                }
            }
        }
        self.after = candidates.next_after;
        Ok(round)
    }
}

/// #422 QR-1: hands the writer the live frame store's listing `live` in bounded chunks: each chunk
/// is one writer command that looks at no more than `chunk_objects` of the writer's objects
/// (`ledger_observer.frame_query_chunk_frames`, the cleaner's chunk), and the writer handles every
/// command queued meanwhile, appends and reads among them, between two chunks. `false` when
/// `stopping` ended it first: the pass does not start, and the objects not yet looked at stay
/// resident (a dropped object is loaded again when a record names it, so a trim left unfinished
/// costs memory, never a fact). A chunk's ledger failure is the round's, as the listing's was.
fn retain_live_frames_in_chunks(
    ledger: &GlobalLedger,
    live: &Arc<BTreeSet<ArtifactId>>,
    chunk_objects: usize,
    stopping: &dyn Fn() -> bool,
) -> RuntimeHostResult<bool> {
    let mut cursor = None;
    loop {
        let chunk = ledger
            .retain_live_frames_chunk(live, cursor, chunk_objects.max(1))
            .map_err(ledger_failure)?;
        match chunk.next {
            None => return Ok(true),
            Some(next) => cursor = Some(next),
        }
        if stopping() {
            return Ok(false);
        }
    }
}

fn failure(code: impl Into<Code>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        code,
        HostLocation::MaintainFrameRetention,
        RuntimeErrorCode::LedgerFailure,
    )
}

/// A ledger failure of the cleaner. Workflow #383 AO-1 (§9.5): a read the writer did not answer
/// in time is an error of the round (recorded, not fatal); every other ledger failure stays
/// fatal.
pub(super) fn ledger_failure(error: GlobalLedgerError) -> RuntimeHostError {
    let detail = format!("{error}; detail={:?}", error.detail());
    let relayed = if error.is_fatal() {
        RuntimeHostError::relayed_fatal(
            error.code(),
            error.operation(),
            RuntimeErrorCode::LedgerFailure,
        )
    } else {
        RuntimeHostError::relayed_request(
            error.code(),
            error.operation(),
            RuntimeErrorCode::RuntimeUnavailable,
        )
    };
    relayed.with_native_detail(detail)
}
