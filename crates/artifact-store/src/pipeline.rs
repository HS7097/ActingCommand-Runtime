// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::{StoreCode, StoreLocation};
use crate::{
    ArtifactEventSink, ArtifactStore, ArtifactStoreError, ArtifactStoreResult,
    ArtifactWriteContext, ArtifactWriteRequest, FramePersistenceCandidate, FrameStore,
    FrameStoreConfig, FrameStoreEvent, FrameStoreFrameInput, FrameStoreOutcome, StoredArtifact,
};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::{
    ArtifactIssuePolicy, ArtifactKind, ArtifactPayloadDraft, ArtifactProducer,
    ArtifactRedactionState, ArtifactReference, AuditInput, CapturePayloadDraft,
    CapturePersistedEvidence, CapturePinnedEvidence, CapturePolicyReason, CaptureSummaryRecord,
    DiagnosticCode, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity,
    EventSource, EvidenceCompleteness, IdentifierIssuer, OriginModule, PinnedFrameReason,
    RetentionClass,
};
use actingcommand_device::{
    CaptureBackendName, CaptureGeometryObservation, CaptureGeometrySource, Frame,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

pub const DEFAULT_CAPTURE_CADENCE_MS: u64 = 300;

#[derive(Debug, Clone)]
pub struct CapturePipelineConfig {
    pub frame_store: FrameStoreConfig,
    pub cadence_ms: u64,
    pub retention_class: RetentionClass,
    pub policy_reason: CapturePolicyReason,
    pub redaction_state: ArtifactRedactionState,
}

impl Default for CapturePipelineConfig {
    fn default() -> Self {
        Self {
            frame_store: FrameStoreConfig::default(),
            cadence_ms: DEFAULT_CAPTURE_CADENCE_MS,
            retention_class: RetentionClass::Adaptive,
            policy_reason: CapturePolicyReason::Default,
            redaction_state: ArtifactRedactionState::Pending,
        }
    }
}

impl CapturePipelineConfig {
    fn validate(&self) -> ArtifactStoreResult<()> {
        if self.cadence_ms == 0 {
            return Err(ArtifactStoreError::new(
                SharedCode::InvalidCapturePolicy.code(),
                ContractLocation::OpenCapturePipeline.location(),
                "capture cadence must be positive",
            ));
        }
        self.frame_store.validate().map_err(|error| {
            ArtifactStoreError::new(
                StoreCode::InvalidFrameStoreConfig.code(),
                ContractLocation::OpenCapturePipeline.location(),
                error.to_string(),
            )
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct CapturePipelineCounts {
    pub captured: u64,
    pub deduplicated: u64,
    pub dropped: u64,
    pub persisted: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedFrameEvidence {
    pub frame_index: Option<usize>,
    pub reason: PinnedFrameReason,
    pub artifact: Option<ArtifactReference>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedFrameEvidence {
    pub frame_index: usize,
    pub pinned_reason: Option<PinnedFrameReason>,
    pub artifact: ArtifactReference,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturePipelineSummary {
    pub counts: CapturePipelineCounts,
    pub evidence_completeness: EvidenceCompleteness,
    pub pinned: Vec<PinnedFrameEvidence>,
    pub frames: Vec<PersistedFrameEvidence>,
}

pub fn build_capture_pipeline_summary(
    counts: CapturePipelineCounts,
    mut pinned: Vec<PinnedFrameEvidence>,
    mut frames: Vec<PersistedFrameEvidence>,
) -> ArtifactStoreResult<CapturePipelineSummary> {
    frames.sort_by_key(|frame| frame.frame_index);
    pinned.sort_by_key(|pin| (pin.frame_index, pin.reason));
    for frame in &mut frames {
        frame.pinned_reason = pinned
            .iter()
            .find(|pin| pin.frame_index == Some(frame.frame_index) && pin.artifact.is_some())
            .map(|pin| pin.reason);
    }
    let accounted = counts
        .deduplicated
        .checked_add(counts.dropped)
        .and_then(|count| count.checked_add(counts.persisted))
        .ok_or_else(|| {
            ArtifactStoreError::new(
                SharedCode::CaptureSummaryCountOverflow.code(),
                StoreLocation::BuildCaptureSummary.location(),
                "capture accounting exceeds u64",
            )
        })?;
    let evidence_completeness =
        if pinned.iter().any(|pin| pin.artifact.is_none()) || accounted != counts.captured {
            EvidenceCompleteness::Failed
        } else if counts.dropped > 0 {
            EvidenceCompleteness::Partial
        } else {
            EvidenceCompleteness::Complete
        };
    let summary = CapturePipelineSummary {
        counts,
        evidence_completeness,
        pinned,
        frames,
    };
    validate_capture_pipeline_summary(&summary)?;
    Ok(summary)
}

pub fn capture_summary_record(
    summary: &CapturePipelineSummary,
) -> ArtifactStoreResult<CaptureSummaryRecord> {
    let frames = summary
        .frames
        .iter()
        .map(|frame| {
            let frame_index = u64::try_from(frame.frame_index).map_err(|_| {
                ArtifactStoreError::new(
                    SharedCode::CaptureSummaryBoundExceeded.code(),
                    StoreLocation::BuildCaptureSummaryRecord.location(),
                    "capture frame index exceeds u64",
                )
            })?;
            CapturePersistedEvidence::new(frame_index, frame.artifact.project(true)).map_err(
                |error| {
                    ArtifactStoreError::new(
                        error.code(),
                        StoreLocation::BuildCaptureSummaryRecord.location(),
                        error.to_string(),
                    )
                },
            )
        })
        .collect::<ArtifactStoreResult<Vec<_>>>()?;
    let pinned = summary
        .pinned
        .iter()
        .map(|pin| {
            let frame_index = pin
                .frame_index
                .map(u64::try_from)
                .transpose()
                .map_err(|_| {
                    ArtifactStoreError::new(
                        SharedCode::CaptureSummaryBoundExceeded.code(),
                        StoreLocation::BuildCaptureSummaryRecord.location(),
                        "pinned frame index exceeds u64",
                    )
                })?;
            CapturePinnedEvidence::new(
                frame_index,
                pin.reason,
                pin.artifact.as_ref().map(|artifact| artifact.project(true)),
            )
            .map_err(|error| {
                ArtifactStoreError::new(
                    error.code(),
                    StoreLocation::BuildCaptureSummaryRecord.location(),
                    error.to_string(),
                )
            })
        })
        .collect::<ArtifactStoreResult<Vec<_>>>()?;
    CaptureSummaryRecord::new(
        summary.counts.captured,
        summary.counts.deduplicated,
        summary.counts.dropped,
        summary.counts.persisted,
        summary.evidence_completeness,
        frames,
        pinned,
    )
    .map_err(|error| {
        ArtifactStoreError::new(
            error.code(),
            StoreLocation::BuildCaptureSummaryRecord.location(),
            error.to_string(),
        )
    })
}

pub fn validate_capture_pipeline_summary(
    summary: &CapturePipelineSummary,
) -> ArtifactStoreResult<()> {
    capture_summary_record(summary).map(|_| ())
}

#[derive(Debug)]
pub struct CapturePipelineOutcome {
    pub frame: FrameStoreOutcome,
    pub persisted: Vec<ArtifactReference>,
    pub evidence_completeness: EvidenceCompleteness,
}

/// Borrowed synchronous publication under each frame's original context.
/// Hosts use a fresh single-frame Ledger sink for each invocation.
pub type FrameArtifactPublisher<'a> =
    dyn FnMut(&ArtifactStore, ArtifactWriteRequest<'_>) -> ArtifactStoreResult<StoredArtifact> + 'a;

pub struct CapturePipeline {
    frame_store: FrameStore,
    artifact_store: Arc<ArtifactStore>,
    event_ids: IdentifierIssuer,
    run_context: ArtifactWriteContext,
    contexts: BTreeMap<usize, ArtifactWriteContext>,
    persisted: BTreeMap<usize, ArtifactReference>,
    pinned: BTreeMap<usize, PinnedFrameReason>,
    missing_pinned: BTreeSet<usize>,
    counts: CapturePipelineCounts,
    retention_class: RetentionClass,
    artifact_producer: ArtifactProducer,
    redaction_state: ArtifactRedactionState,
    paused: bool,
    pressure_refusal: Option<crate::FramePersistenceFailure>,
}

impl CapturePipeline {
    /// Retains the supplied store with the standalone capture provenance and retention profile.
    pub fn open(
        artifact_store: Arc<ArtifactStore>,
        frame_temp_root: impl AsRef<Path>,
        config: CapturePipelineConfig,
        run_context: ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<Self> {
        let frame_store = FrameStore::new(
            frame_temp_root.as_ref().to_path_buf(),
            config.frame_store.clone(),
        )?;
        Self::open_shared_inner(artifact_store, frame_store, config, run_context, sink, 0)
    }

    /// Host capture shares its existing material owner and protects its severity backtrace.
    pub fn open_with_store(
        artifact_store: Arc<ArtifactStore>,
        frame_temp_root: impl AsRef<Path>,
        config: CapturePipelineConfig,
        run_context: ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<Self> {
        let frame_store = FrameStore::new(
            frame_temp_root.as_ref().to_path_buf(),
            config.frame_store.clone(),
        )?;
        Self::open_with_frame_store(artifact_store, frame_store, config, run_context, sink)
    }

    /// Takes the same pure-memory owner that admitted capture probe frames.
    pub fn open_with_frame_store(
        artifact_store: Arc<ArtifactStore>,
        frame_store: FrameStore,
        config: CapturePipelineConfig,
        run_context: ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<Self> {
        Self::open_shared_inner(artifact_store, frame_store, config, run_context, sink, 8)
    }

    fn open_shared_inner(
        artifact_store: Arc<ArtifactStore>,
        frame_store: FrameStore,
        config: CapturePipelineConfig,
        run_context: ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
        protected_history: usize,
    ) -> ArtifactStoreResult<Self> {
        config.validate()?;
        let mut pipeline = Self {
            frame_store,
            artifact_store,
            event_ids: IdentifierIssuer::new().map_err(|error| {
                ArtifactStoreError::new(
                    SharedCode::EventIssuerFailed.code(),
                    ContractLocation::OpenCapturePipeline.location(),
                    error.to_string(),
                )
            })?,
            run_context,
            contexts: BTreeMap::new(),
            persisted: BTreeMap::new(),
            pinned: BTreeMap::new(),
            missing_pinned: BTreeSet::new(),
            counts: CapturePipelineCounts::default(),
            retention_class: config.retention_class,
            artifact_producer: if protected_history > 0 {
                ArtifactProducer::CaptureStore
            } else {
                ArtifactProducer::CapturePipeline
            },
            redaction_state: config.redaction_state,
            paused: false,
            pressure_refusal: None,
        };
        pipeline
            .frame_store
            .protect_recent_frames(protected_history)?;
        pipeline.append_event(
            sink,
            pipeline.run_context.event_links().clone(),
            pipeline.run_context.created_at_unix_ms(),
            EventSeverity::Info,
            CapturePayloadDraft::policy_changed(
                config.cadence_ms,
                config.retention_class,
                config.policy_reason,
                AuditInput::new(),
            )
            .into(),
        )?;
        Ok(pipeline)
    }

    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    pub const fn counts(&self) -> CapturePipelineCounts {
        self.counts
    }

    pub fn memory_budget(&self) -> actingcommand_device::FrameMemoryBudget {
        self.frame_store.memory_budget()
    }

    /// The caller retains the original throughout this synchronous material operation.
    /// Sample before cloning and keep that original charged through every publication.
    pub fn with_frame_copy<T>(
        &mut self,
        frame: &actingcommand_device::Frame,
        operation: impl FnOnce(&mut Self, actingcommand_device::Frame) -> T,
    ) -> ArtifactStoreResult<T> {
        let original = self.frame_store.admit_frame_copy(frame)?;
        let copy = frame
            .try_clone_with_budget(Some(&self.frame_store.memory_budget()))
            .map_err(ArtifactStoreError::incoming_frame)?;
        let result = operation(self, copy);
        drop(original);
        Ok(result)
    }

    /// Moves `frame` into `operation` for callers that read only metadata afterwards.
    /// Admission is exactly `with_frame_copy`'s (owner and budget headroom, then the
    /// layout check the copy would have run); only the copy is gone.
    pub fn with_frame_by_value<T>(
        &mut self,
        frame: actingcommand_device::Frame,
        operation: impl FnOnce(&mut Self, actingcommand_device::Frame) -> T,
    ) -> ArtifactStoreResult<T> {
        let original = self.frame_store.admit_frame_copy(&frame)?;
        frame
            .validate_layout()
            .map_err(ArtifactStoreError::incoming_frame)?;
        let result = operation(self, frame);
        drop(original);
        Ok(result)
    }

    /// A contained task publishes synchronously before recognizing the original frame.
    /// Pending frames cannot be deduplicated or spilled, and only a pin can cause early
    /// publication at record time. Decide before admission; never retry a failed publication.
    pub fn persist_task_frame(
        &mut self,
        input: FrameStoreFrameInput,
        context: &ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
        publisher: &mut FrameArtifactPublisher<'_>,
    ) -> ArtifactStoreResult<(
        Frame,
        ArtifactReference,
        Vec<crate::FramePersistenceFailure>,
    )> {
        if !self.can_return_task_frame(&input) {
            let FrameStoreFrameInput {
                frame_index,
                file_name,
                label,
                recognition_state,
                pinned_reason,
                frame: original,
            } = input;
            let (reference, failures) = self.with_frame_copy(&original, |pipeline, frame| {
                pipeline.publish_task_frame(
                    FrameStoreFrameInput {
                        frame_index,
                        file_name,
                        label,
                        recognition_state,
                        pinned_reason,
                        frame,
                    },
                    context,
                    sink,
                    publisher,
                    drop,
                )
            })??;
            return Ok((original, reference, failures));
        }

        // Match with_frame_copy and Frame::try_clone_with_budget, including every budget
        // sample. With exact capacities the clone would never adjust its reservation.
        let _original = self.frame_store.admit_frame_copy(&input.frame)?;
        input
            .frame
            .validate_layout()
            .map_err(ArtifactStoreError::incoming_frame)?;
        let bytes = input
            .frame
            .payload_capacity()
            .map_err(ArtifactStoreError::incoming_frame)?;
        let copy = self
            .memory_budget()
            .reserve(bytes)
            .map_err(ArtifactStoreError::incoming_frame)?;
        let mut returned = None;
        let (reference, failures) =
            self.publish_task_frame(input, context, sink, publisher, |frame| {
                // The store has replaced this resident with its verified artifact. Free only
                // the copy's allowance, before the pressure poll; the frame stays charged.
                drop(copy);
                returned = Some(frame);
            })?;
        let frame = returned.ok_or_else(|| {
            ArtifactStoreError::new(
                StoreCode::FrameMaterialUnavailable.code(),
                StoreLocation::ReleasePersistedFrameMemory.location(),
                "synchronous publication did not return its resident frame",
            )
        })?;
        Ok((frame, reference, failures))
    }

    fn can_return_task_frame(&self, input: &FrameStoreFrameInput) -> bool {
        let frame = &input.frame;
        frame.backend_name == CaptureBackendName::Acipb
            && frame.stream.is_some()
            && matches!(&frame.geometry, CaptureGeometryObservation::Observed(geometry)
                if geometry.backend == CaptureBackendName::Acipb
                    && geometry.source == CaptureGeometrySource::AcipbFrameHeader)
            && input.recognition_state == crate::RecognitionState::Pending
            && input.pinned_reason.is_none()
            && !self.paused
            && self.pressure_refusal.is_none()
            && !self.contexts.contains_key(&input.frame_index)
            && frame.pixels.capacity() == frame.pixels.len()
            && frame
                .original_png
                .as_ref()
                .is_some_and(|png| !png.is_empty() && png.capacity() == png.len())
            && frame.memory_charge().is_some_and(|charge| {
                charge.owner().same_owner(&self.memory_budget())
                    && frame
                        .payload_capacity()
                        .is_ok_and(|bytes| bytes == charge.bytes())
            })
    }

    fn publish_task_frame(
        &mut self,
        input: FrameStoreFrameInput,
        context: &ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
        publisher: &mut FrameArtifactPublisher<'_>,
        release: impl FnOnce(Frame),
    ) -> ArtifactStoreResult<(ArtifactReference, Vec<crate::FramePersistenceFailure>)> {
        let index = input.frame_index;
        let recorded =
            self.record_frame_with_publisher(input, context.clone(), sink, Some(&mut *publisher))?;
        let reference =
            self.persist_frame_releasing(index, sink, Some(&mut *publisher), release)?;
        self.poll_pressure_with_publisher(context, sink, Some(publisher))?;
        Ok((reference, recorded.frame.frame_failures))
    }

    pub fn record_frame(
        &mut self,
        input: FrameStoreFrameInput,
        context: ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<CapturePipelineOutcome> {
        self.record_frame_with_publisher(input, context, sink, None)
    }

    pub fn record_frame_with_publisher(
        &mut self,
        input: FrameStoreFrameInput,
        context: ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
        mut publisher: Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<CapturePipelineOutcome> {
        let frame_index = input.frame_index;
        if let Some(failure) = &self.pressure_refusal {
            return Err(failure.error.clone());
        }
        if self.contexts.contains_key(&frame_index) {
            return Err(ArtifactStoreError::new(
                StoreCode::DuplicateFrameIndex.code(),
                StoreLocation::RecordCaptureFrame.location(),
                format!("frame index {frame_index} already exists"),
            ));
        }
        if self.paused && input.pinned_reason.is_none() {
            return Err(ArtifactStoreError::new(
                StoreCode::CapturePipelinePaused.code(),
                StoreLocation::RecordCaptureFrame.location(),
                "ordinary capture is paused at Tier3; poll pressure before recording another frame",
            ));
        }
        if let Some(reason) = input.pinned_reason {
            self.pinned.insert(frame_index, reason);
        }
        self.contexts.insert(frame_index, context.clone());
        self.counts.captured = self.counts.captured.checked_add(1).ok_or_else(|| {
            ArtifactStoreError::new(
                SharedCode::CaptureSummaryCountOverflow.code(),
                StoreLocation::RecordCaptureFrame.location(),
                "captured frame count exceeds u64",
            )
        })?;

        let mut pressure_persisted = Vec::new();
        let frame_result = self.frame_store.add_frame(input, &mut |candidate| {
            let artifact = Self::publish_candidate(
                &self.artifact_store,
                &self.contexts,
                ArtifactIssuePolicy::new(
                    self.artifact_producer,
                    self.retention_class,
                    self.redaction_state,
                ),
                candidate,
                sink,
                &mut publisher,
            )?;
            let reference = artifact.reference().clone();
            pressure_persisted.push((candidate.frame_index, reference.clone()));
            Ok((Arc::clone(&self.artifact_store), reference))
        });
        let mut persisted = Vec::new();
        for (index, reference) in pressure_persisted {
            if self.frame_store.persisted_reference(index) != Some(&reference) {
                // The material owner returns its original commit/identity failure below.
                continue;
            }
            persisted.push(reference.clone());
            if self.persisted.insert(index, reference).is_none() {
                self.counts.persisted = self.counts.persisted.checked_add(1).ok_or_else(|| {
                    ArtifactStoreError::new(
                        SharedCode::CaptureSummaryCountOverflow.code(),
                        StoreLocation::PersistCaptureFrame.location(),
                        "persisted count exceeds u64",
                    )
                })?;
            }
        }
        let frame = match frame_result {
            Ok(frame) => frame,
            Err(error) => {
                if !error.is_fatal() {
                    self.paused = true;
                    self.pressure_refusal = Some(crate::FramePersistenceFailure {
                        frame_index,
                        error: error.clone(),
                    });
                }
                if let Err(recording) = self.emit_frame_store_events(&context, sink) {
                    return Err(error.with_secondary(&recording));
                }
                return Err(error);
            }
        };
        self.paused = frame.pause_required;
        if let Some(failure) = frame.frame_failures.first() {
            self.pressure_refusal = Some(failure.clone());
        }
        if let Err(recording) = self.emit_frame_store_events(&context, sink) {
            return Err(match frame.frame_failures.first() {
                Some(failure) => failure.error.clone().with_secondary(&recording),
                None => recording,
            });
        }
        if self.pressure_refusal.is_none() {
            persisted.extend(self.persist_candidates(false, sink, &mut publisher)?);
        }
        Ok(CapturePipelineOutcome {
            frame,
            persisted,
            evidence_completeness: self.evidence_completeness(),
        })
    }

    /// Preserve an exact newly referenced/backtrace frame before publishing its pin.
    pub fn pin_frame(
        &mut self,
        frame_index: usize,
        reason: PinnedFrameReason,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<ArtifactReference> {
        self.pin_frame_with_publisher(frame_index, reason, sink, None)
    }

    pub fn pin_frame_with_publisher(
        &mut self,
        frame_index: usize,
        reason: PinnedFrameReason,
        sink: &mut dyn ArtifactEventSink,
        publisher: Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<ArtifactReference> {
        self.frame_store.pin_frame(frame_index, reason)?;
        self.pinned.entry(frame_index).or_insert(reason);
        let reference = self.persist_frame_with_publisher(frame_index, sink, publisher)?;
        self.frame_store.persistence_candidate(frame_index)?;
        Ok(reference)
    }

    /// Existing capture/receipt consumers require the exact frame synchronously.
    pub fn persist_frame(
        &mut self,
        frame_index: usize,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<ArtifactReference> {
        self.persist_frame_with_publisher(frame_index, sink, None)
    }

    pub fn persist_frame_with_publisher(
        &mut self,
        frame_index: usize,
        sink: &mut dyn ArtifactEventSink,
        publisher: Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<ArtifactReference> {
        self.persist_frame_releasing(frame_index, sink, publisher, drop)
    }

    fn persist_frame_releasing(
        &mut self,
        frame_index: usize,
        sink: &mut dyn ArtifactEventSink,
        mut publisher: Option<&mut FrameArtifactPublisher<'_>>,
        release: impl FnOnce(Frame),
    ) -> ArtifactStoreResult<ArtifactReference> {
        if let Some(reference) = self.persisted.get(&frame_index) {
            return Ok(reference.clone());
        }
        if let Some(failure) = &self.pressure_refusal {
            return Err(failure.error.clone());
        }
        let candidate = self.frame_store.persistence_candidate(frame_index)?;
        let pinned = candidate.pinned_reason.is_some();
        let result = Self::publish_candidate(
            &self.artifact_store,
            &self.contexts,
            ArtifactIssuePolicy::new(
                self.artifact_producer,
                self.retention_class,
                self.redaction_state,
            ),
            &candidate,
            sink,
            &mut publisher,
        );
        drop(candidate);
        let artifact = match result {
            Ok(artifact) => artifact,
            Err(mut error) => {
                if !error.is_fatal() {
                    self.pressure_refusal = Some(crate::FramePersistenceFailure {
                        frame_index,
                        error: error.clone(),
                    });
                    self.paused = true;
                }
                if pinned {
                    self.missing_pinned.insert(frame_index);
                    if let Err(event_error) = self.record_pinned_failure(frame_index, sink) {
                        error = error.with_secondary(&event_error);
                    }
                }
                return Err(error);
            }
        };
        let reference = artifact.reference().clone();
        self.frame_store.mark_artifact_persisted(
            frame_index,
            Arc::clone(&self.artifact_store),
            reference.clone(),
            release,
        )?;
        self.counts.persisted = self.counts.persisted.checked_add(1).ok_or_else(|| {
            ArtifactStoreError::new(
                SharedCode::CaptureSummaryCountOverflow.code(),
                StoreLocation::PersistCaptureFrame.location(),
                "persisted frame count exceeds u64",
            )
        })?;
        self.missing_pinned.remove(&frame_index);
        self.persisted.insert(frame_index, reference.clone());
        Ok(reference)
    }

    pub fn record_pressure_skip(&mut self, skipped_intervals: u64) -> ArtifactStoreResult<()> {
        if !self.paused {
            return Err(ArtifactStoreError::new(
                StoreCode::CapturePipelineNotPaused.code(),
                StoreLocation::RecordPressureSkip.location(),
                "pressure skips are valid only while Tier3 is paused",
            ));
        }
        if skipped_intervals == 0 {
            return Err(ArtifactStoreError::new(
                StoreCode::InvalidPressureSkip.code(),
                StoreLocation::RecordPressureSkip.location(),
                "skipped interval count must be positive",
            ));
        }
        self.counts.captured = self
            .counts
            .captured
            .checked_add(skipped_intervals)
            .ok_or_else(|| {
                ArtifactStoreError::new(
                    SharedCode::CaptureSummaryCountOverflow.code(),
                    StoreLocation::RecordPressureSkip.location(),
                    "captured frame count exceeds u64",
                )
            })?;
        self.counts.dropped = self
            .counts
            .dropped
            .checked_add(skipped_intervals)
            .ok_or_else(|| {
                ArtifactStoreError::new(
                    SharedCode::CaptureSummaryCountOverflow.code(),
                    StoreLocation::RecordPressureSkip.location(),
                    "dropped frame count exceeds u64",
                )
            })?;
        Ok(())
    }

    pub fn poll_pressure(
        &mut self,
        context: &ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<bool> {
        self.poll_pressure_with_publisher(context, sink, None)
    }

    pub fn poll_pressure_with_publisher(
        &mut self,
        context: &ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
        mut publisher: Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<bool> {
        let was_paused = self.paused;
        self.frame_store.refresh_pressure()?;
        self.emit_frame_store_events(context, sink)?;
        if let Some(failure) = &self.pressure_refusal {
            let error = &failure.error;
            if error.code() == SharedCode::CapacityAdmissionRefused.as_str() {
                let mut recovered = self
                    .contexts
                    .get(&failure.frame_index)
                    .cloned()
                    .ok_or_else(|| {
                        ArtifactStoreError::new(
                            StoreCode::MissingFrameContext.code(),
                            StoreLocation::RecoverFrameCapacity.location(),
                            "original refused frame context is missing",
                        )
                    })?;
                let bytes = error
                    .capacity()
                    .map_or(0, |decision| decision.requested_bytes);
                match self.artifact_store.admit_new_bytes(
                    &mut recovered,
                    &self.artifact_store.root().join("artifacts"),
                    bytes,
                ) {
                    Ok(()) => self.pressure_refusal = None,
                    Err(error) if !error.is_fatal() => return Ok(false),
                    Err(error) => return Err(error),
                }
            } else if error.code() == SharedCode::FrameWorkspaceUnavailable.as_str()
                && self
                    .frame_store
                    .publication_workspace_available(failure.frame_index)
            {
                self.pressure_refusal = None;
            } else {
                return Ok(false);
            }
        }
        let mut persisted = Vec::new();
        let result = self.frame_store.flush_pressure(&mut |candidate| {
            let artifact = Self::publish_candidate(
                &self.artifact_store,
                &self.contexts,
                ArtifactIssuePolicy::new(
                    self.artifact_producer,
                    self.retention_class,
                    self.redaction_state,
                ),
                candidate,
                sink,
                &mut publisher,
            )?;
            let reference = artifact.reference().clone();
            persisted.push((candidate.frame_index, reference.clone()));
            Ok((Arc::clone(&self.artifact_store), reference))
        });
        for (index, reference) in persisted {
            if self.frame_store.persisted_reference(index) != Some(&reference) {
                continue;
            }
            if self.persisted.insert(index, reference).is_none() {
                self.counts.persisted = self.counts.persisted.checked_add(1).ok_or_else(|| {
                    ArtifactStoreError::new(
                        SharedCode::CaptureSummaryCountOverflow.code(),
                        StoreLocation::PersistCaptureFrame.location(),
                        "persisted count exceeds u64",
                    )
                })?;
            }
        }
        if let Some(failure) = result?.into_iter().next() {
            self.paused = true;
            let error = failure.error.clone();
            self.pressure_refusal = Some(failure);
            return Err(error);
        }
        self.paused = self.frame_store.is_pressure_paused();
        self.emit_frame_store_events(context, sink)?;
        Ok(was_paused && !self.paused)
    }

    pub fn record_recognition(
        &mut self,
        frame_index: usize,
        state: crate::RecognitionState,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<()> {
        self.record_recognition_with_publisher(frame_index, state, sink, None)
    }

    pub fn record_recognition_with_publisher(
        &mut self,
        frame_index: usize,
        state: crate::RecognitionState,
        sink: &mut dyn ArtifactEventSink,
        publisher: Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<()> {
        self.frame_store.record_recognition(frame_index, state)?;
        let context = self.contexts.get(&frame_index).cloned().ok_or_else(|| {
            ArtifactStoreError::new(
                StoreCode::MissingFrameContext.code(),
                ContractLocation::RecordCaptureRecognition.location(),
                "original frame context is missing",
            )
        })?;
        self.poll_pressure_with_publisher(&context, sink, publisher)?;
        Ok(())
    }

    pub fn finish(
        &mut self,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<CapturePipelineSummary> {
        self.finish_with_publisher(sink, None)
    }

    pub fn finish_with_publisher(
        &mut self,
        sink: &mut dyn ArtifactEventSink,
        mut publisher: Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<CapturePipelineSummary> {
        self.persist_candidates(true, sink, &mut publisher)?;
        self.summary()
    }

    /// Releases resident ownership only after required material publication is complete.
    pub fn cleanup_spills(&mut self) -> ArtifactStoreResult<()> {
        if !self
            .frame_store
            .persistence_candidate_indexes(true)
            .is_empty()
        {
            return Err(ArtifactStoreError::new(
                StoreCode::FrameSpillMaterialPending.code(),
                StoreLocation::CleanupFrameSpills.location(),
                "original frame publication is incomplete",
            ));
        }
        self.frame_store.cleanup_temp()
    }

    pub fn summary(&self) -> ArtifactStoreResult<CapturePipelineSummary> {
        let pinned = self
            .pinned
            .iter()
            .map(|(frame_index, reason)| PinnedFrameEvidence {
                frame_index: Some(*frame_index),
                reason: *reason,
                artifact: self.persisted.get(frame_index).cloned(),
            })
            .collect();
        build_capture_pipeline_summary(
            self.counts,
            pinned,
            self.persisted
                .iter()
                .map(|(frame_index, artifact)| PersistedFrameEvidence {
                    frame_index: *frame_index,
                    pinned_reason: self.pinned.get(frame_index).copied(),
                    artifact: artifact.clone(),
                })
                .collect(),
        )
    }

    pub fn frame_store(&self) -> &FrameStore {
        &self.frame_store
    }

    /// Workflow #375 R5c: a retained frame's thumbnail, for the host's observe marking.
    pub fn frame_thumbnail(
        &self,
        frame_index: usize,
    ) -> ArtifactStoreResult<&crate::FrameThumbnail> {
        self.frame_store
            .frame_thumbnail(frame_index)
            .ok_or_else(|| {
                ArtifactStoreError::new(
                    StoreCode::FrameMaterialUnavailable.code(),
                    StoreLocation::ReadFrameThumbnail.location(),
                    "the frame is not retained",
                )
            })
    }

    pub fn frame_context(&self, index: usize) -> Option<&ArtifactWriteContext> {
        self.contexts.get(&index)
    }

    pub fn failure_context(&self, error: &ArtifactStoreError) -> Option<&ArtifactWriteContext> {
        self.pressure_refusal
            .as_ref()
            .filter(|failure| failure.error == *error)
            .and_then(|failure| self.contexts.get(&failure.frame_index))
            .or_else(|| {
                self.frame_store
                    .failure_frame_index(error)
                    .and_then(|index| self.contexts.get(&index))
            })
    }

    fn persist_candidates(
        &mut self,
        include_all_retained: bool,
        sink: &mut dyn ArtifactEventSink,
        publisher: &mut Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<Vec<ArtifactReference>> {
        let candidates = self
            .frame_store
            .persistence_candidate_indexes(include_all_retained);
        let mut stored = Vec::new();
        for frame_index in candidates {
            let reference = match publisher {
                Some(publisher) => {
                    self.persist_frame_with_publisher(frame_index, sink, Some(&mut **publisher))?
                }
                None => self.persist_frame(frame_index, sink)?,
            };
            stored.push(reference);
        }
        Ok(stored)
    }

    fn publish_candidate(
        artifact_store: &ArtifactStore,
        contexts: &BTreeMap<usize, ArtifactWriteContext>,
        policy: ArtifactIssuePolicy,
        candidate: &FramePersistenceCandidate<'_>,
        sink: &mut dyn ArtifactEventSink,
        publisher: &mut Option<&mut FrameArtifactPublisher<'_>>,
    ) -> ArtifactStoreResult<StoredArtifact> {
        let context = contexts.get(&candidate.frame_index).ok_or_else(|| {
            ArtifactStoreError::new(
                StoreCode::MissingFrameContext.code(),
                StoreLocation::PersistCaptureFrame.location(),
                format!("frame index {} has no typed context", candidate.frame_index),
            )
        })?;
        let request = ArtifactWriteRequest::new(
            ArtifactKind::CaptureFrame,
            &candidate.png,
            context.clone(),
            policy,
        );
        match publisher {
            Some(publish) => publish(artifact_store, request),
            None => artifact_store.put(request, sink),
        }
    }

    fn record_pinned_failure(
        &mut self,
        frame_index: usize,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<()> {
        let context = self.contexts.get(&frame_index).cloned().ok_or_else(|| {
            ArtifactStoreError::new(
                StoreCode::MissingFrameContext.code(),
                StoreLocation::RecordPinnedPersistenceFailure.location(),
                format!("pinned frame index {frame_index} has no typed context"),
            )
        })?;
        self.append_event(
            sink,
            context.event_links().clone(),
            context.created_at_unix_ms(),
            EventSeverity::Error,
            ArtifactPayloadDraft::store_failed(
                DiagnosticCode::PinnedFrameMissing,
                AuditInput::new(),
            )
            .into(),
        )
    }

    fn emit_frame_store_events(
        &mut self,
        context: &ArtifactWriteContext,
        sink: &mut dyn ArtifactEventSink,
    ) -> ArtifactStoreResult<()> {
        for event in self.frame_store.drain_events() {
            let (links, payload) = match event {
                FrameStoreEvent::PressureChanged {
                    state,
                    memory_budget_bytes,
                    resident_bytes,
                } => (
                    context.event_links().clone(),
                    CapturePayloadDraft::pressure_changed(
                        state,
                        memory_budget_bytes,
                        resident_bytes,
                        AuditInput::new(),
                    ),
                ),
                FrameStoreEvent::DedupWindow {
                    representative_frame_index,
                    preserved_frame_index,
                    duplicate_count,
                    duration_ms,
                } => {
                    if preserved_frame_index.is_none() {
                        self.counts.deduplicated = self
                            .counts
                            .deduplicated
                            .checked_add(duplicate_count)
                            .ok_or_else(|| {
                                ArtifactStoreError::new(
                                    SharedCode::CaptureSummaryCountOverflow.code(),
                                    StoreLocation::EmitCaptureDedupWindow.location(),
                                    "deduplicated frame count exceeds u64",
                                )
                            })?;
                    }
                    let representative = self.contexts.get(&representative_frame_index).ok_or_else(
                        || {
                            ArtifactStoreError::new(
                                StoreCode::MissingFrameContext.code(),
                                StoreLocation::EmitCaptureDedupWindow.location(),
                                format!(
                                    "representative frame index {representative_frame_index} has no typed context"
                                ),
                            )
                        },
                    )?;
                    let payload = match preserved_frame_index {
                        Some(frame_index) => {
                            let frame_context =
                                self.contexts.get(&frame_index).ok_or_else(|| {
                                    ArtifactStoreError::new(
                                        StoreCode::MissingFrameContext.code(),
                                        StoreLocation::EmitCaptureSimilarity.location(),
                                        "preserved original frame has no typed identity",
                                    )
                                })?;
                            CapturePayloadDraft::dedup_window_preserving_material(
                                frame_context.event_links(),
                                duration_ms,
                                AuditInput::new(),
                            )
                        }
                        None => CapturePayloadDraft::dedup_window(
                            duplicate_count,
                            duration_ms,
                            AuditInput::new(),
                        ),
                    };
                    (representative.event_links().clone(), payload)
                }
            };
            self.append_event(
                sink,
                links,
                context.created_at_unix_ms(),
                EventSeverity::Info,
                payload.into(),
            )?;
        }
        Ok(())
    }

    fn append_event(
        &mut self,
        sink: &mut dyn ArtifactEventSink,
        links: EventLinksDraft,
        timestamp_unix_ms: u64,
        severity: EventSeverity,
        payload: actingcommand_contract::EventPayloadDraft,
    ) -> ArtifactStoreResult<()> {
        let draft = EventDraft::new(
            self.event_ids.mint_event_id().map_err(|error| {
                ArtifactStoreError::new(
                    SharedCode::EventIssuerFailed.code(),
                    StoreLocation::AppendCapturePipelineEvent.location(),
                    error.to_string(),
                )
            })?,
            timestamp_unix_ms,
            severity,
            EventOrigin::new(
                EventSource::System,
                OriginModule::CapturePipeline,
                EventActor::System,
            ),
            links,
            payload,
        );
        sink.append(draft)
    }

    fn evidence_completeness(&self) -> EvidenceCompleteness {
        if !self.missing_pinned.is_empty()
            || self
                .pinned
                .keys()
                .any(|frame_index| !self.persisted.contains_key(frame_index))
        {
            EvidenceCompleteness::Failed
        } else if self.counts.dropped > 0 {
            EvidenceCompleteness::Partial
        } else {
            EvidenceCompleteness::Complete
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::RecordingSink;
    use actingcommand_contract::{
        ArtifactLinksDraft, EventType, IssuedCorrelationId, IssuedFrameId, IssuedRunId,
    };
    use actingcommand_device::{
        CaptureBackendChoice, CaptureExtent, CaptureSelectionContext, FrameStreamStamp,
        PixelFormat, acipb_frame_geometry,
    };

    #[test]
    fn default_policy_is_300_ms_and_ledger_visible() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut sink = RecordingSink::default();
        let artifact_store =
            Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
        artifact_store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(artifact_store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let pipeline = CapturePipeline::open(
            artifact_store,
            temp.path().join("frames"),
            config(1_000_000),
            context(1),
            &mut sink,
        )
        .expect("pipeline");

        assert!(!pipeline.is_paused());
        assert_eq!(sink.event_types, [EventType::CapturePolicyChanged]);
    }

    #[test]
    fn explicit_pinned_frame_bypasses_same_page_dedup_and_persists_immediately() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut sink = RecordingSink::default();
        let artifact_store =
            Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
        artifact_store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(artifact_store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut pipeline = CapturePipeline::open(
            artifact_store,
            temp.path().join("frames"),
            config(7_000),
            context(1),
            &mut sink,
        )
        .expect("pipeline");

        pipeline
            .record_frame(frame_input(1, None), context(2), &mut sink)
            .expect("ordinary frame");
        let outcome = pipeline
            .record_frame(
                frame_input(2, Some(PinnedFrameReason::RecognitionEvidence)),
                context(3),
                &mut sink,
            )
            .expect("pinned frame");

        assert!(outcome.frame.retained);
        assert_eq!(outcome.persisted.len(), 1);
        assert_eq!(pipeline.counts().deduplicated, 0);
        let summary = pipeline.summary().expect("capture summary");
        assert_eq!(
            summary.evidence_completeness,
            EvidenceCompleteness::Complete
        );
        assert_eq!(summary.pinned.len(), 1);
        assert!(summary.pinned[0].artifact.is_some());
    }

    #[test]
    fn summary_builder_is_deterministic_and_fail_closed_for_counts_and_pin_pairs() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut sink = RecordingSink::default();
        let artifact_store =
            Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
        artifact_store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(artifact_store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut pipeline = CapturePipeline::open(
            artifact_store,
            temp.path().join("frames"),
            config(7_000),
            context(1),
            &mut sink,
        )
        .expect("pipeline");
        let artifact = pipeline
            .record_frame(
                frame_input(2, Some(PinnedFrameReason::RecognitionEvidence)),
                context(2),
                &mut sink,
            )
            .expect("persist source frame")
            .persisted
            .into_iter()
            .next()
            .expect("persisted artifact");
        let counts = CapturePipelineCounts {
            captured: 1,
            deduplicated: 0,
            dropped: 0,
            persisted: 1,
        };
        let frames = vec![PersistedFrameEvidence {
            frame_index: 2,
            pinned_reason: None,
            artifact: artifact.clone(),
        }];
        let pins = vec![
            PinnedFrameEvidence {
                frame_index: Some(2),
                reason: PinnedFrameReason::Terminal,
                artifact: Some(artifact.clone()),
            },
            PinnedFrameEvidence {
                frame_index: Some(2),
                reason: PinnedFrameReason::RecognitionEvidence,
                artifact: Some(artifact.clone()),
            },
        ];

        let first =
            build_capture_pipeline_summary(counts, pins.clone(), frames.clone()).expect("summary");
        let mut reversed = pins.clone();
        reversed.reverse();
        let second =
            build_capture_pipeline_summary(counts, reversed, frames.clone()).expect("summary");
        assert_eq!(first, second);
        assert_eq!(
            capture_summary_record(&first).expect("first record"),
            capture_summary_record(&second).expect("second record")
        );
        assert_eq!(first.evidence_completeness, EvidenceCompleteness::Complete);
        assert_eq!(first.pinned.len(), 2);

        let partial = build_capture_pipeline_summary(
            CapturePipelineCounts {
                captured: 2,
                deduplicated: 0,
                dropped: 1,
                persisted: 1,
            },
            pins.clone(),
            frames.clone(),
        )
        .expect("partial summary");
        assert_eq!(partial.evidence_completeness, EvidenceCompleteness::Partial);

        let failed = build_capture_pipeline_summary(
            counts,
            vec![PinnedFrameEvidence {
                frame_index: None,
                reason: PinnedFrameReason::Failure,
                artifact: None,
            }],
            frames.clone(),
        )
        .expect("failed summary");
        assert_eq!(failed.evidence_completeness, EvidenceCompleteness::Failed);

        let mut duplicate_pins = pins;
        duplicate_pins.push(duplicate_pins[0].clone());
        let duplicate = build_capture_pipeline_summary(counts, duplicate_pins, frames.clone())
            .expect_err("duplicate pin pair");
        assert_eq!(duplicate.code(), "capture_summary_pin_conflict");

        let count_conflict = build_capture_pipeline_summary(
            CapturePipelineCounts {
                persisted: 0,
                ..counts
            },
            Vec::new(),
            frames,
        )
        .expect_err("persisted count mismatch");
        assert_eq!(count_conflict.code(), "capture_summary_count_mismatch");
    }

    #[test]
    fn ordinary_same_page_frame_is_deduplicated_but_not_pressure_dropped() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut sink = RecordingSink::default();
        let artifact_store =
            Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
        artifact_store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(artifact_store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut pipeline = CapturePipeline::open(
            artifact_store,
            temp.path().join("frames"),
            config(7_000),
            context(1),
            &mut sink,
        )
        .expect("pipeline");

        pipeline
            .record_frame(frame_input(1, None), context(2), &mut sink)
            .expect("first frame");
        let second = pipeline
            .record_frame(frame_input(2, None), context(3), &mut sink)
            .expect("second frame");

        assert!(!second.frame.retained);
        assert_eq!(pipeline.counts().deduplicated, 1);
        assert_eq!(pipeline.counts().dropped, 0);
        assert!(sink.event_types.contains(&EventType::CaptureDedupWindow));
    }

    #[test]
    fn tier3_pause_is_ledger_visible_and_pressure_skip_is_partial() {
        // The unpinned task still needs the old copy's allowance. Leave room for
        // metadata and the writer, but not a second 16x16 RGBA frame.
        let mut task = Marking::new();
        let memory = task.pipeline.memory_budget();
        let mut input = acipb_task_input();
        input.frame.admit_memory(&memory).expect("producer");
        let held = memory
            .reserve(10_000_000 - memory.live_bytes() - (64 * 1024 + 1536))
            .expect("other workspace");
        let error = task
            .pipeline
            .persist_task_frame(input, &context(2), &mut task.sink, &mut |_, _| {
                panic!("no publication on refusal")
            })
            .expect_err("copy headroom still required");
        assert_eq!(error.code(), SharedCode::FrameWorkspaceUnavailable.as_str());
        assert_eq!(task.pipeline.counts().captured, 0);
        assert_eq!(memory.live_bytes(), held.bytes());

        let temp = tempfile::tempdir().expect("tempdir");
        let mut sink = RecordingSink::default();
        let artifact_store =
            Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
        artifact_store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(artifact_store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut pipeline = CapturePipeline::open(
            artifact_store,
            temp.path().join("frames"),
            config(1_200),
            context(1),
            &mut sink,
        )
        .expect("pipeline");
        let mut pressure_frame = frame_input(1, None);
        pressure_frame.recognition_state = crate::RecognitionState::Pending;
        pipeline
            .record_frame(pressure_frame, context(2), &mut sink)
            .expect("pressure frame");

        assert!(pipeline.is_paused());
        assert!(
            sink.event_types
                .contains(&EventType::CapturePressureChanged)
        );
        pipeline.record_pressure_skip(2).expect("pressure skip");
        assert_eq!(pipeline.counts().dropped, 2);
        let summary = pipeline.finish(&mut sink).expect("finish pipeline");
        assert_eq!(summary.evidence_completeness, EvidenceCompleteness::Partial);
    }

    #[test]
    fn pinned_frame_persists_immediately_while_tier3_is_paused() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut sink = RecordingSink::default();
        let artifact_store =
            Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
        artifact_store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(artifact_store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut pipeline = CapturePipeline::open(
            artifact_store,
            temp.path().join("frames"),
            config(1_200),
            context(1),
            &mut sink,
        )
        .expect("pipeline");
        let mut pressure_frame = frame_input(1, None);
        pressure_frame.recognition_state = crate::RecognitionState::Pending;
        pipeline
            .record_frame(pressure_frame, context(2), &mut sink)
            .expect("pressure frame");
        assert!(pipeline.is_paused());

        let outcome = pipeline
            .record_frame(
                frame_input(2, Some(PinnedFrameReason::Terminal)),
                context(3),
                &mut sink,
            )
            .expect("pinned frame during pause");

        assert!(outcome.frame.retained);
        assert_eq!(outcome.persisted.len(), 1);
        assert_eq!(pipeline.counts().deduplicated, 0);
        assert!(
            pipeline.summary().expect("capture summary").pinned[0]
                .artifact
                .is_some()
        );
    }

    #[test]
    fn pinned_persistence_failure_is_ledger_visible_and_evidence_failed() {
        let temp = tempfile::tempdir().expect("tempdir");
        let mut sink = RecordingSink::default();
        let artifact_store =
            Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
        artifact_store
            .install_capacity_admission(Arc::new(RecordingSink {
                capacity_root: Some(artifact_store.root().to_path_buf()),
                ..RecordingSink::default()
            }))
            .expect("fixture capacity owner");
        let mut pipeline = CapturePipeline::open(
            artifact_store,
            temp.path().join("frames"),
            config(7_000),
            context(1),
            &mut sink,
        )
        .expect("pipeline");

        let mut failing_sink = RecordingSink {
            fail_artifact_created: true,
            ..RecordingSink::default()
        };
        let error = pipeline
            .record_frame(
                frame_input(2, Some(PinnedFrameReason::Terminal)),
                context(3),
                &mut failing_sink,
            )
            .expect_err("pinned persistence failure");
        assert_eq!(error.code(), "injected_event_failure");
        assert_eq!(
            pipeline
                .summary()
                .expect("capture summary")
                .evidence_completeness,
            EvidenceCompleteness::Failed
        );
        assert!(
            failing_sink
                .event_types
                .contains(&EventType::ArtifactStoreFailed)
        );

        // An unpinned task's failed publication keeps its one resident, not a
        // returned frame or a second attempt through the copy path.
        let mut task = Marking::new();
        let memory = task.pipeline.memory_budget();
        let mut input = acipb_task_input();
        input.frame.admit_memory(&memory).expect("producer");
        let original = input
            .frame
            .original_png
            .as_ref()
            .expect("PNG")
            .as_ptr()
            .addr();
        let mut attempts = 0;
        let error = task
            .pipeline
            .persist_task_frame(input, &context(4), &mut task.sink, &mut |store, request| {
                attempts += 1;
                store.put(request, &mut failing_sink)
            })
            .expect_err("failed publication must not return a frame");
        assert_eq!(error.code(), "injected_event_failure");
        assert_eq!(attempts, 1);
        assert_eq!(task.pipeline.counts().persisted, 0);
        let store = &mut task.pipeline.frame_store;
        assert!(store.persisted_reference(0).is_none());
        assert_eq!(
            memory.live_bytes(),
            store.diagnostics_json()["resident_bytes"]
                .as_u64()
                .expect("resident")
        );
        let held = store.persistence_candidate(0).expect("original retained");
        assert_eq!(held.png.as_ptr().addr(), original);
    }

    /// Workflow #375 R5c: frames recorded, persisted and recognized as a contained task does,
    /// on a pipeline without memory pressure.
    struct Marking {
        _temp: tempfile::TempDir,
        sink: RecordingSink,
        pipeline: CapturePipeline,
        frames: Vec<actingcommand_contract::FrameId>,
    }

    impl Marking {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("tempdir");
            let mut sink = RecordingSink::default();
            let artifact_store =
                Arc::new(ArtifactStore::open(temp.path().join("artifacts")).expect("store"));
            artifact_store
                .install_capacity_admission(Arc::new(RecordingSink {
                    capacity_root: Some(artifact_store.root().to_path_buf()),
                    ..RecordingSink::default()
                }))
                .expect("fixture capacity owner");
            let pipeline = CapturePipeline::open(
                artifact_store,
                temp.path().join("frames"),
                config(10_000_000),
                context(1),
                &mut sink,
            )
            .expect("pipeline");
            Self {
                _temp: temp,
                sink,
                pipeline,
                frames: Vec::new(),
            }
        }

        /// A 16x9 frame whose thumbnail sample `cell` is `value(cell)`.
        fn capture(
            &mut self,
            value: impl Fn(usize) -> u8,
            label: &str,
            pinned_reason: Option<PinnedFrameReason>,
            captured_at_unix_ms: u64,
        ) {
            let frame_index = self.frames.len();
            let mut pixels = Vec::with_capacity(16 * 9 * 3);
            for cell in 0..16 * 9 {
                let sample = value(cell);
                pixels.extend_from_slice(&[sample, sample, sample]);
            }
            let mut frame = Frame::from_pixels(
                16,
                9,
                pixels,
                PixelFormat::Rgb8,
                CaptureBackendName::AdbScreencap,
            )
            .expect("frame");
            frame.captured_at =
                std::time::UNIX_EPOCH + std::time::Duration::from_millis(captured_at_unix_ms);
            let context = context(10 + frame_index as u64);
            self.frames
                .push(*context.event_links().frame_id().expect("frame id"));
            self.pipeline
                .record_frame(
                    FrameStoreFrameInput {
                        frame_index,
                        file_name: format!("frame-{frame_index}.png"),
                        label: label.to_string(),
                        recognition_state: crate::RecognitionState::Pending,
                        pinned_reason,
                        frame,
                    },
                    context,
                    &mut self.sink,
                )
                .expect("record frame");
            self.pipeline
                .persist_frame(frame_index, &mut self.sink)
                .expect("persist frame");
        }

        fn recognize(&mut self, frame_index: usize, state: crate::RecognitionState) {
            self.pipeline
                .record_recognition(frame_index, state, &mut self.sink)
                .expect("record recognition");
        }

        /// `(preserved frame, duration_ms)` of every dedup record, in append order.
        fn markers(&self) -> Vec<(actingcommand_contract::FrameId, u64)> {
            self.sink
                .payloads
                .iter()
                .filter_map(|payload| match payload {
                    actingcommand_contract::EventPayload::Capture(
                        actingcommand_contract::CapturePayload::DedupWindow(window),
                    ) => Some((
                        *window
                            .preserved_frame_id()
                            .expect("a marker preserves material"),
                        window.duration_ms(),
                    )),
                    _ => None,
                })
                .collect()
        }
    }

    fn page(page_id: &str) -> crate::RecognitionState {
        crate::RecognitionState::Matched {
            page_id: page_id.to_string(),
        }
    }

    const MARKING_AT: u64 = 1_752_147_200_000;

    fn acipb_task_input() -> FrameStoreFrameInput {
        let mut input = frame_input(0, None);
        let png = input.frame.encode_png_fast().expect("fixture PNG");
        let mut frame =
            Frame::from_png(png.into_boxed_slice().into_vec(), CaptureBackendName::Acipb)
                .expect("decoded stream picture");
        frame.pixels = frame.pixels.into_boxed_slice().into_vec();
        frame.stream = Some(FrameStreamStamp {
            sequence: 7,
            device_pts_us: 123,
            received_at: std::time::Instant::now(),
        });
        frame.geometry = CaptureGeometryObservation::Observed(acipb_frame_geometry(
            CaptureExtent::new(frame.width, frame.height).expect("extent"),
            1,
            frame.captured_at,
        ));
        frame.selection = Some(Arc::new(CaptureSelectionContext {
            requested: CaptureBackendChoice::Acipb,
            configured_adb: String::new(),
            configured_serial: None,
            resolved_adb: String::new(),
            selected_serial: String::new(),
            mumu: None,
            nemu_frame: None,
        }));
        input.frame = frame;
        input.recognition_state = crate::RecognitionState::Pending;
        input
    }

    #[test]
    fn persisted_near_duplicates_are_marked_at_recognition_and_keep_their_material() {
        // Workflow #375 R5c: two "no page matched" frames above 0.95 are one verdict; each is
        // marked against its predecessor with the existing record, and nothing is dropped.
        let mut marking = Marking::new();
        marking.capture(|_| 100, "initial", None, MARKING_AT);
        marking.capture(|_| 112, "capture", None, MARKING_AT + 250);
        marking.capture(|_| 112, "capture", None, MARKING_AT + 250);
        for frame_index in 0..3 {
            marking.recognize(frame_index, crate::RecognitionState::CompletedNoMatch);
        }

        // 1 - 12 * 144 / (144 * 255) = 0.953; the same capture millisecond records 1 ms.
        assert_eq!(
            marking.markers(),
            vec![(marking.frames[1], 250), (marking.frames[2], 1)]
        );
        assert!(
            !marking
                .sink
                .event_types
                .contains(&EventType::CapturePressureChanged)
        );
        assert_eq!(marking.pipeline.counts().deduplicated, 0);
        assert_eq!(marking.pipeline.counts().persisted, 3);

        // The selection belongs to the frame. A clone would hold a second strong
        // reference while the publisher sees the PNG, even if the caller got its
        // own frame back afterwards. The live budget then must be identical.
        let mut at_publication = None;
        for (stamp, pin, spare) in [
            (true, false, false),
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            let mut task = Marking::new();
            let memory = task.pipeline.memory_budget();
            let mut input = acipb_task_input();
            if !stamp {
                input.frame.stream = None;
            }
            if pin {
                input.pinned_reason = Some(PinnedFrameReason::Terminal);
            }
            if spare {
                input.frame.pixels.reserve_exact(1);
            }
            input.frame.admit_memory(&memory).expect("producer");
            let selection = Arc::downgrade(input.frame.selection.as_ref().expect("selection"));
            let pixels = input.frame.pixels.as_ptr().addr();
            let png = input
                .frame
                .original_png
                .as_ref()
                .expect("PNG")
                .as_ptr()
                .addr();
            let stamp_before = input.frame.stream;
            let geometry = input.frame.geometry.clone();
            let captured = input.frame.captured_at;
            let payload = memory.live_bytes();
            let mut published = RecordingSink::default();
            let (frame, reference, failures) = task
                .pipeline
                .persist_task_frame(input, &context(2), &mut task.sink, &mut |store, request| {
                    assert_eq!(
                        selection.strong_count(),
                        if stamp && !pin && !spare { 1 } else { 2 }
                    );
                    if !spare {
                        assert_eq!(
                            *at_publication.get_or_insert(memory.live_bytes()),
                            memory.live_bytes()
                        );
                    }
                    store.put(request, &mut published)
                })
                .expect("published once");
            assert!(failures.is_empty());
            assert_eq!(
                published.event_types,
                [EventType::ArtifactCreated, EventType::ArtifactVerified]
            );
            assert_eq!(
                task.pipeline.frame_store.persisted_reference(0),
                Some(&reference)
            );
            assert_eq!(frame.pixels.as_ptr().addr(), pixels);
            let bytes = frame.original_png.as_ref().expect("returned PNG");
            assert_eq!(bytes.as_ptr().addr(), png);
            assert_eq!(
                bytes,
                &task
                    .pipeline
                    .artifact_store
                    .read_verified(&reference)
                    .expect("material")
            );
            assert_eq!(
                (frame.stream, frame.geometry.clone(), frame.captured_at),
                (stamp_before, geometry, captured)
            );
            let charge = frame.memory_charge().expect("producer charge");
            assert!(charge.owner().same_owner(&memory));
            assert_eq!(charge.bytes(), payload);
            let resident = task.pipeline.frame_store.diagnostics_json()["resident_bytes"]
                .as_u64()
                .expect("metadata");
            assert_eq!(memory.live_bytes(), resident + payload);
            drop(frame);
            assert_eq!(memory.live_bytes(), resident);
        }
    }

    #[test]
    fn marking_needs_more_than_the_threshold_and_one_verdict() {
        let mut marking = Marking::new();
        let threshold = |cell: usize| -> u8 { if cell < 108 { 113 } else { 112 } };
        marking.capture(|_| 100, "capture", None, MARKING_AT);
        // 108 samples 13 apart and 36 samples 12 apart: exactly 1 - 1836 / (144 * 255) = 0.95.
        marking.capture(threshold, "capture", None, MARKING_AT + 1);
        marking.capture(threshold, "capture", None, MARKING_AT + 2);
        marking.capture(threshold, "capture", None, MARKING_AT + 3);
        marking.recognize(0, crate::RecognitionState::CompletedNoMatch);
        marking.recognize(1, crate::RecognitionState::CompletedNoMatch);
        // Identical frames: no match against a matched page, then two different pages.
        marking.recognize(2, page("test/a"));
        marking.recognize(3, page("test/b"));

        assert!(marking.markers().is_empty());
    }

    #[test]
    fn key_frames_and_pending_frames_are_never_marked() {
        let mut marking = Marking::new();
        marking.capture(|_| 100, "capture", None, MARKING_AT);
        marking.capture(|_| 100, "after-input", None, MARKING_AT + 1);
        marking.capture(|_| 100, "initial", None, MARKING_AT + 2);
        marking.capture(
            |_| 100,
            "capture",
            Some(PinnedFrameReason::Terminal),
            MARKING_AT + 3,
        );
        // Frame 4 is never recognized; it stays Pending and breaks the similar run.
        marking.capture(|_| 100, "capture", None, MARKING_AT + 4);
        marking.capture(|_| 100, "capture", None, MARKING_AT + 5);
        for frame_index in [0, 1, 2, 3, 5] {
            marking.recognize(frame_index, crate::RecognitionState::CompletedNoMatch);
        }

        assert!(marking.markers().is_empty());
    }

    fn config(max_mem_bytes: u64) -> CapturePipelineConfig {
        let mut frame_store = FrameStoreConfig::default();
        frame_store.similarity_threshold = 0.95;
        frame_store.tier1_ratio = 0.50;
        frame_store.tier2_ratio = 0.70;
        frame_store.tier3_ratio = 0.90;
        frame_store.hysteresis_ratio = 0.10;
        let hard = max_mem_bytes.max(64 * 1024 + 32 * 1024);
        let ratio = max_mem_bytes as f64 / hard as f64;
        frame_store.tier1_ratio *= ratio;
        frame_store.tier2_ratio *= ratio;
        frame_store.tier3_ratio *= ratio;
        frame_store.max_mem_bytes = Some(hard);
        frame_store.os_reserve_bytes = 0;
        frame_store.flush_workspace_reserve_bytes = 1;
        let frame_store =
            frame_store.with_memory_source(crate::MemorySampleSource::fixed(crate::MemorySample {
                total_bytes: hard,
                available_bytes: hard,
            }));
        CapturePipelineConfig {
            frame_store,
            cadence_ms: DEFAULT_CAPTURE_CADENCE_MS,
            retention_class: RetentionClass::DebugFull,
            policy_reason: CapturePolicyReason::Default,
            redaction_state: ArtifactRedactionState::NotRequired,
        }
    }

    fn frame_input(
        frame_index: usize,
        pinned_reason: Option<PinnedFrameReason>,
    ) -> FrameStoreFrameInput {
        let frame = Frame::from_pixels(
            16,
            16,
            vec![17; 16 * 16 * 3],
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )
        .expect("frame");
        FrameStoreFrameInput {
            frame_index,
            file_name: format!("frame-{frame_index}.png"),
            label: "steady".to_string(),
            recognition_state: crate::RecognitionState::Matched {
                page_id: "test/home".to_string(),
            },
            pinned_reason,
            frame,
        }
    }

    fn context(sequence: u64) -> ArtifactWriteContext {
        let identifiers = IdentifierIssuer::new().expect("identifiers");
        let run: IssuedRunId = identifiers.mint_run_id().expect("run");
        let frame: IssuedFrameId = identifiers.mint_frame_id().expect("frame");
        let correlation: IssuedCorrelationId =
            identifiers.mint_correlation_id().expect("correlation");
        ArtifactWriteContext::new(
            ArtifactLinksDraft::default()
                .with_run_id(run)
                .with_frame_id(frame)
                .with_correlation_id(correlation),
            EventLinksDraft::default()
                .with_run_id(run)
                .with_frame_id(frame)
                .with_correlation_id(correlation),
            1_752_147_200_000 + sequence,
        )
    }
}
