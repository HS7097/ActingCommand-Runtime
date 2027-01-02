// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::error::spelled;
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::{
    CaptureExtent, CaptureGeometryObservation, CaptureRotationObservation,
};
use actingcommand_execution_kernel::{
    CaptureDelivery, CaptureGeometrySessionRef, CaptureLinks, FrameOwner,
};
// #411 A35 (A35-S2): the Runtime's one frame-change measure (#411 B12), through the kernel.
use actingcommand_execution_kernel::{
    ColorDigest, ScenePixelFormat, frame_change_digest_from_pixels,
};

/// The device read before any recognition or material publication. A control window
/// takes the frame and the producer, never the artifact path of an observation.
pub(super) struct SessionCapture {
    pub(super) frame: Frame,
    pub(super) producer: CaptureGeometrySessionRef,
    frame_store: actingcommand_artifact_store::FrameStore,
    requested_sequence: u64,
}

/// Workflow #375 R5c: an observe frame is compared only with the previous observe frame of
/// its instance and origin, and only when that one was captured less than 50 s earlier, so
/// every marker that links a frame exists before the frame settles (60 s).
const OBSERVE_CHAIN_BOUND_MS: u64 = 50_000;

/// Workflow #375 R5c: the latest persisted observe frame per instance and origin (whether the
/// frame's retention pin reason is `Lab`), in memory for the life of the process; the first
/// observe capture after a start is never marked. Since 0.12.198 (`runtime-client` 45;
/// `contracts/display-adapter.md` section 11): also the rotation of the latest observed frames of
/// each instance, by which a `DisplayRuleView` that names its frame is answered.
#[derive(Default)]
pub(super) struct ObserveMarks {
    latest: BTreeMap<(InstanceId, bool), ObserveMark>,
    rotations: BTreeMap<InstanceId, VecDeque<FrameRotation>>,
}

/// The latest observed frames of an instance whose rotation is held: no fewer than one request
/// answers, so a caller can ask about any frame of the answer it just got.
const HELD_FRAME_ROTATIONS: usize = 64;
const _: () = assert!(
    HELD_FRAME_ROTATIONS >= actingcommand_contract::MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES as usize
);

/// One observed frame, by the identity and the size its answer gave, and the display's rotation its
/// producer recorded with it.
struct FrameRotation {
    frame_id: FrameId,
    size: (u32, u32),
    rotation: CaptureRotationObservation,
}

/// The rotation a frame of `size` recorded: `not_provided_by_source` when its producer recorded
/// none or no geometry; `None` for a frame that is not its whole display (cropped or turned), whose
/// size does not say which display a run's frame would take its safe area from.
fn frame_rotation(
    size: (u32, u32),
    geometry: &CaptureGeometryObservation,
) -> Option<CaptureRotationObservation> {
    match geometry {
        CaptureGeometryObservation::Observed(geometry) => (CaptureExtent::new(size.0, size.1)
            == Some(geometry.logical_display_extent))
        .then_some(geometry.rotation),
        CaptureGeometryObservation::Unknown(_) | CaptureGeometryObservation::NotApplicable(_) => {
            Some(CaptureRotationObservation::NotProvidedBySource)
        }
    }
}

/// One persisted observe frame: its capture links, thumbnail and capture time.
struct ObserveMark {
    links: EventLinksDraft,
    thumbnail: actingcommand_artifact_store::FrameThumbnail,
    captured_at_unix_ms: u64,
}

/// The marker a new observe frame gets: the representative's links and the gap.
struct ObserveMarker {
    representative: EventLinksDraft,
    duration_ms: u64,
}

impl ObserveMarks {
    /// Workflow #513 B1-3a: the latest observe frames of `instance_id`, an instance removed while
    /// the Runtime runs, as a start (with none) holds none.
    pub(super) fn forget_instance(&mut self, instance_id: InstanceId) {
        self.latest
            .retain(|(instance, _), _| *instance != instance_id);
        self.rotations.remove(&instance_id);
    }

    /// Holds `frame` as the newest of `instance_id`, the oldest past the bound let go.
    fn hold_rotation(&mut self, instance_id: InstanceId, frame: FrameRotation) {
        let held = self.rotations.entry(instance_id).or_default();
        if held.len() == HELD_FRAME_ROTATIONS {
            held.pop_front();
        }
        held.push_back(frame);
    }

    /// The rotation held of the frame `frame_id` of `instance_id`, where it is of `size`.
    fn rotation_of(
        &self,
        instance_id: InstanceId,
        frame_id: FrameId,
        size: (u32, u32),
    ) -> Option<CaptureRotationObservation> {
        self.rotations
            .get(&instance_id)?
            .iter()
            .find(|frame| frame.frame_id == frame_id && frame.size == size)
            .map(|frame| frame.rotation)
    }

    fn marker(&self, key: (InstanceId, bool), current: &ObserveMark) -> Option<ObserveMarker> {
        let previous = self.latest.get(&key)?;
        let gap = current
            .captured_at_unix_ms
            .checked_sub(previous.captured_at_unix_ms)?;
        (gap < OBSERVE_CHAIN_BOUND_MS
            && actingcommand_artifact_store::thumb_similarity(
                &previous.thumbnail,
                &current.thumbnail,
            ) > actingcommand_artifact_store::DEFAULT_SIMILARITY_THRESHOLD)
            .then(|| ObserveMarker {
                representative: previous.links.clone(),
                // The sanitizer refuses a zero duration.
                duration_ms: gap.max(1),
            })
    }

    fn record(&mut self, key: (InstanceId, bool), current: ObserveMark) {
        self.latest.insert(key, current);
    }
}

pub(super) struct CompletedReadonlyObservation {
    pub(super) observation: ReadonlyObservation,
    /// #411 Lab L5: the sequence of the capture's `CaptureRequested` record, where an
    /// observation transaction that starts with this frame begins.
    pub(super) requested_sequence: u64,
    pub(super) terminal: PersistedEvent,
    pub(super) verified: TerminalEvent,
    pub(super) links: EventLinksDraft,
    pub(super) artifact_links: ArtifactLinksDraft,
    /// #411 A35 (A35-S2): the frame's digest by the Runtime's one frame-change measure (#411
    /// B12; the whole frame), in memory only: the recovery ladder's settle probe compares
    /// consecutive frames by it.
    pub(super) change_digest: ColorDigest,
    /// Workflow #522 S5 (`contracts/display-adapter.md` sections 9.3 and 11): the geometry the
    /// frame's producer recorded with it (its logical display and rotation), in memory only: a Lab
    /// request of an instance that declares a device model takes the insets of this frame by it,
    /// as a run's frame takes them by its own.
    pub(super) producer_geometry: actingcommand_contract::CaptureGeometryObservation,
}

/// #411 A35 (A35-S2): the frame-change digest of a captured frame (`frame_change_digest` of
/// #411 B12, the whole frame). A frame that is no image, or that the measure refuses, is not a
/// usable capture: `capture_frame_invalid`, caused by the measure's refusal when it gave one.
fn frame_change_digest_of(
    frame: &actingcommand_device::Frame,
) -> Result<ColorDigest, RuntimeHostError> {
    let invalid = || {
        RuntimeHostError::request(
            SharedCode::CaptureFrameInvalid,
            ContractLocation::ObserveReadonly,
            RuntimeErrorCode::CaptureFailed,
        )
    };
    let format = match frame.pixel_format {
        actingcommand_device::PixelFormat::Rgb8 => ScenePixelFormat::Rgb8,
        actingcommand_device::PixelFormat::Rgba8 => ScenePixelFormat::Rgba8,
    };
    frame_change_digest_from_pixels(frame.width, frame.height, &frame.pixels, format)
        .map_err(|_| invalid())?
        .map_err(|refused| invalid().with_caused_by(Outcome::new(refused.code().code())))
}

fn runtime_capture_backend(
    backend: CaptureBackendName,
) -> RuntimeHostResult<RuntimeCaptureBackend> {
    match backend {
        CaptureBackendName::FixtureSimulation => Err(RuntimeHostError::fatal(
            HostCode::FixtureCaptureOutsideSimulationScope,
            HostLocation::MapRuntimeCaptureBackend,
            RuntimeErrorCode::RuntimeHalted,
        )),
        CaptureBackendName::AdbScreencap => Ok(RuntimeCaptureBackend::AdbScreencap),
        CaptureBackendName::AdbScreencapEncode => Ok(RuntimeCaptureBackend::AdbScreencapEncode),
        CaptureBackendName::AdbScreencapRawGzip => Ok(RuntimeCaptureBackend::AdbScreencapRawGzip),
        CaptureBackendName::DroidcastRaw => Ok(RuntimeCaptureBackend::DroidcastRaw),
        CaptureBackendName::NemuIpc => Ok(RuntimeCaptureBackend::NemuIpc),
        CaptureBackendName::Scrcpy => Ok(RuntimeCaptureBackend::Scrcpy),
        // Workflow #479 F-3a: an iOS handset's frame (`runtime-client` 13).
        CaptureBackendName::AcibScreenCapture => Ok(RuntimeCaptureBackend::AcibScreenCapture),
        // Workflow #515 ACIPB-WIRE: an Android handset's frame through ACIPB (`runtime-client`
        // 30).
        CaptureBackendName::Acipb => Ok(RuntimeCaptureBackend::Acipb),
    }
}

/// ISO-2b (#419, ISO-M row E48): a capture sequence whose own result cannot be formed (`code`)
/// fails only its request, non-fatal; its frames' observations were each recorded.
fn capture_sequence_failure(code: HostCode) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            ContractLocation::CaptureSequence,
            RuntimeErrorCode::CaptureFailed,
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

impl HostShared {
    pub(super) fn observe_readonly(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        self.append_request_lifecycle(
            original,
            request,
            resolved.instance_id(),
            EventAction::RuntimeReadonlyObserve,
            None,
        )?;
        self.require_bound_endpoint(
            &resolved,
            self.events
                .request_links(request, Some(resolved.instance_id()), None, None),
            EventAction::RuntimeReadonlyObserve,
        )?;
        // Workflow #479 F-2 fix round 1: before the admission, as at every capture.
        self.refuse_device_system_without_backend(
            instance_alias,
            super::lease::DeviceOperation::Capture,
            ContractLocation::ObserveReadonly,
        )?;
        self.append_scheduler_admitted(request, &resolved, None)?;
        let completed =
            self.capture_readonly_observation(request, instance_alias, resolved.instance_id())?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&completed.terminal)),
            result: RuntimeResult::ReadonlyObservationCompleted {
                observation: completed.observation,
            },
            failure_outcome: None,
        })
    }

    pub(super) fn capture_sequence(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        spec: CaptureSequenceSpec,
    ) -> Result<OperationSuccess, RequestFailure> {
        spec.validate().map_err(|_| {
            RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::CaptureSequenceSpecInvalid,
                    ContractLocation::CaptureSequence,
                    RuntimeErrorCode::InvalidRequest,
                ),
                RuntimeReceiptState::Denied,
                None,
            )
        })?;
        let resolved = self.resolve_instance(instance_alias)?;
        self.append_request_lifecycle(
            original,
            request,
            resolved.instance_id(),
            EventAction::RuntimeCaptureSequence,
            None,
        )?;
        self.require_bound_endpoint(
            &resolved,
            self.events
                .request_links(request, Some(resolved.instance_id()), None, None),
            EventAction::RuntimeCaptureSequence,
        )?;
        // Workflow #479 F-2 fix round 1: before the admission, as at every capture.
        self.refuse_device_system_without_backend(
            instance_alias,
            super::lease::DeviceOperation::Capture,
            ContractLocation::CaptureSequence,
        )?;
        self.append_scheduler_admitted(request, &resolved, None)?;
        let mut observations = Vec::with_capacity(usize::from(spec.frame_count()));
        let mut last_terminal = None;
        for index in 0..spec.frame_count() {
            let completed =
                self.capture_readonly_observation(request, instance_alias, resolved.instance_id())?;
            observations.push(completed.observation);
            last_terminal = Some(completed.terminal);
            if index + 1 < spec.frame_count() && spec.interval_ms() > 0 {
                thread::sleep(Duration::from_millis(spec.interval_ms()));
            }
        }
        // ISO-2b (#419, ISO-M row E48): an invariant of this sequence's own result fails only the
        // request, non-fatal, with its own code; the instance and every frame it observed are
        // sound, so nothing is fenced and the Runtime goes on.
        let sequence = CaptureSequence::new(spec, observations)
            .map_err(|_| capture_sequence_failure(HostCode::CaptureSequenceResultInvalid))?;
        let terminal_event = last_terminal
            .ok_or_else(|| capture_sequence_failure(HostCode::CaptureSequenceTerminalMissing))?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&terminal_event)),
            result: RuntimeResult::CaptureSequenceCompleted { sequence },
            failure_outcome: None,
        })
    }

    pub(super) fn capture_readonly_observation(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        instance_id: InstanceId,
    ) -> Result<CompletedReadonlyObservation, RequestFailure> {
        self.require_physical_instance_id(instance_id)?;
        let capability = self.issue_readonly_capability(instance_id)?;
        let debug_run =
            if request.actor() == EventActor::Lab && request.source() == EventSource::Lab {
                lock(&self.debug_runs, HostLocation::ReadRuntimeDebugRun)?
                    .get(&request.correlation_id())
                    .map(|context| (context.task_id, context.run_id))
            } else {
                None
            };
        let mut links = capability.event_links(request);
        if let Some((task_id, run_id)) = debug_run {
            links = links.with_task_id(task_id).with_run_id(run_id);
        }
        let mut artifact_links = capability.artifact_links(request);
        if let Some((_, run_id)) = debug_run {
            artifact_links = artifact_links.with_run_id(run_id);
        }
        let instance_guard = self.instance_guard(instance_id)?;
        #[cfg(test)]
        self.run_observation_guard_hook_for_test()?;
        // Workflow #369 Q-6: a read-only observe stays keyless; its guard pumps when dropped, so a
        // claim queued during the observe is granted right after it.
        let admission = self.lock_admission(&instance_guard, instance_id)?;
        // Workflow #513 B1-3a (the coordinator's ruling 85): under the guard the instance is still
        // registered; one removed while the observation waited for the guard (a removal holds it
        // to its end) is `instance_unknown`, before any record of a capture and before the kernel.
        self.require_physical_instance_id(instance_id)?;
        // Workflow #437 MAPP-1b: under the device's guard, a member of a device group of several
        // is not observed while another member holds the device.
        self.refuse_keyless_observation_of_group(
            instance_alias,
            instance_id,
            links.clone(),
            &admission,
        )?;
        // Workflow #501 S4 (E6): nor is an instance whose device a run lends to an external runner
        // now (`device_lent_external`).
        self.refuse_observation_of_lent_instance(instance_alias, instance_id, links.clone())?;
        // #411 A49: a keyless observe's frame is an observer's; it leaves the frame of a run in
        // flight on the instance in place.
        let observed = self.capture_observation_with_links(
            request,
            instance_alias,
            links.clone(),
            artifact_links,
            FrameOwner::Observer,
            &admission,
        );
        // Workflow #437 MAPP-1b: a member of a device group of several keeps no session from a
        // keyless observation; it is closed before the guard frees the device. The observation's
        // own failure comes first; the close records its own.
        let closed = self.close_keyless_session_of_group(instance_id, links, &admission);
        match (observed, closed) {
            (Ok(completed), Ok(())) => Ok(completed),
            (Err(failure), _) | (Ok(_), Err(failure)) => Err(failure),
        }
    }

    /// #411 Lab L5: one keyless observation transaction: `plan`'s earlier frames, then the
    /// current frame, the plan's interval apart, each a read-only capture of its own (its own
    /// capability and frame ID). The instance's admission lock is held only while each frame is
    /// captured, never across a wait, because input takes the same lock. Answers the earlier
    /// frames, oldest first, and the current frame.
    pub(super) fn capture_readonly_transaction(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        instance_id: InstanceId,
        plan: actingcommand_contract::ObservationFramePlan,
    ) -> Result<
        (
            Vec<CompletedReadonlyObservation>,
            CompletedReadonlyObservation,
        ),
        RequestFailure,
    > {
        let mut samples = Vec::with_capacity(plan.frames() - 1);
        for _ in 1..plan.frames() {
            samples.push(self.capture_readonly_observation(
                request,
                instance_alias,
                instance_id,
            )?);
            self.kernel_pause(Duration::from_millis(plan.interval_ms()));
        }
        let current = self.capture_readonly_observation(request, instance_alias, instance_id)?;
        Ok((samples, current))
    }

    fn readonly_frame_admission_failure(
        &self,
        error: ArtifactStoreError,
        links: EventLinksDraft,
    ) -> RequestFailure {
        if !error.is_unpublished_frame_layout() {
            return self.capture_material_failure(error, links);
        }
        let runtime = RuntimeHostError::request(
            SharedCode::CaptureFrameInvalid,
            ContractLocation::ObserveReadonly,
            RuntimeErrorCode::CaptureFailed,
        )
        .with_native_failure_detail(error.native_detail());
        self.invalid_session_frame(runtime, links, true)
    }

    /// A captured frame the observation cannot use (`runtime`, `capture_frame_invalid`): the
    /// capture's failure, its required failure record and the recognition's failure, then the
    /// request's failure with the last as its terminal. #411 A35 (A35-S2): also a frame without
    /// a frame-change digest.
    fn invalid_session_frame(
        &self,
        runtime: RuntimeHostError,
        links: EventLinksDraft,
        recognizes: bool,
    ) -> RequestFailure {
        let recorded = (|| {
            let failed = self.append_event_raw(
                EventSeverity::Error,
                EventSource::Device,
                OriginModule::Capture,
                EventActor::Runtime,
                links.clone(),
                CapturePayloadDraft::failed(
                    EventAction::CaptureObserve,
                    DiagnosticCode::CaptureFailed,
                    EffectDisposition::Indeterminate,
                    AuditInput::new(),
                ),
            )?;
            self.record_required_failure(&runtime, &failed, links.clone())?;
            if !recognizes {
                return Ok(failed);
            }
            self.append_event_raw(
                EventSeverity::Error,
                EventSource::Runtime,
                OriginModule::Recognition,
                EventActor::Runtime,
                links.clone(),
                RecognitionPayloadDraft::failed(
                    EventAction::RecognitionObserve,
                    DiagnosticCode::CaptureFailed,
                    EffectDisposition::NotPerformed,
                    AuditInput::new(),
                ),
            )
        })();
        match recorded {
            Ok(event) => RequestFailure::request(
                runtime,
                RuntimeReceiptState::Failed,
                Some(terminal(&event)),
            ),
            Err(writer) => RequestFailure::poison_without_terminal(
                runtime.with_related_failure("capture_failure_record", &writer),
            ),
        }
    }

    pub(super) fn capture_session_frame(
        &self,
        instance_alias: &str,
        links: &EventLinksDraft,
        delivery: CaptureDelivery,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<SessionCapture, RequestFailure> {
        // Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): a
        // capture of an instance whose device system has no backend of it in this build is
        // refused here, before it is requested or any backend of its stand-in registration is
        // looked at: `capture_backend_open_failed` caused by `device_system_backend_missing`,
        // denied; nothing is recorded or changed. Workflow #479 F-3a: an iOS handset's read-only
        // capture has its backend (`acib`) and goes on.
        self.refuse_device_system_without_backend(
            instance_alias,
            super::lease::DeviceOperation::Capture,
            HostLocation::ExecuteCaptureBackend,
        )?;
        self.require_business_capacity(links.clone())?;
        let requested_sequence = self
            .append_event(
                EventSeverity::Info,
                EventSource::Device,
                OriginModule::Capture,
                EventActor::Runtime,
                links.clone(),
                CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new()),
            )?
            .sequence();
        let recognizes = matches!(delivery, CaptureDelivery::Shared(_));
        if recognizes {
            self.append_event(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Recognition,
                EventActor::Runtime,
                links.clone(),
                RecognitionPayloadDraft::requested(
                    EventAction::RecognitionObserve,
                    AuditInput::new(),
                ),
            )?;
        }
        let frame_id = links.frame_id().ok_or_else(|| {
            online_observation::observation_integrity_failure(
                HostCode::ObservationFrameIdentityMissing,
            )
        })?;
        let frame_store = actingcommand_artifact_store::FrameStore::new(
            frame_retention::spill_root(self.artifacts.root(), frame_id)
                .map_err(online_observation::observation_artifact_failure)?,
            self.capture_frame_store_config(),
        )
        .map_err(online_observation::observation_artifact_failure)?;
        let memory = frame_store.memory_budget();
        let registration = self
            .mark_resources_in_use()
            .map_err(RequestFailure::poison_without_terminal)?;
        let captured = self.execution()?.capture_for_observation(
            instance_alias,
            // Since 0.12.198 with the run its records name (a Lab debug run's), if any: a live
            // view's slot names what they name.
            CaptureLinks {
                frame_id: links.frame_id().copied(),
                run_id: links.run_id().copied(),
            },
            delivery,
            registration,
            memory,
        );
        let (frame, producer) = match captured {
            Ok((mut frame, producer)) => {
                let opens = std::mem::take(&mut frame.backend_open_observations);
                self.append_session_opens(
                    Ok(&opens),
                    links.clone(),
                    EventSource::Device,
                    OriginModule::Capture,
                    matches!(delivery, CaptureDelivery::Control),
                )
                .map_err(RequestFailure::poison_without_terminal)?;
                // ISO-2b (#419 R1): the instance's session finished a capture.
                if let Some(instance) = links.instance_id() {
                    self.session_alive(*instance, HostLocation::ExecuteCaptureBackend)
                        .map_err(RequestFailure::poison_without_terminal)?;
                }
                (frame, producer)
            }
            Err(error) => {
                self.append_session_opens(
                    Err(&error),
                    links.clone(),
                    EventSource::Device,
                    OriginModule::Capture,
                    matches!(delivery, CaptureDelivery::Control),
                )
                .map_err(RequestFailure::poison_without_terminal)?;
                let error = self
                    .finish_capture_failure_while_guarded(error, links.clone(), admission)
                    .map_err(RequestFailure::poison_without_terminal)?;
                let runtime_error = RuntimeHostError::readonly_capture(&error);
                match self
                    .settle_unconfirmed_resources(
                        &runtime_error,
                        links.instance_id().copied(),
                        links.clone(),
                    )
                    .map_err(RequestFailure::poison_without_terminal)?
                {
                    super::resource_fence::UnconfirmedResources::Confirmed => {}
                    // Workflow #403: the instance is fenced; the observation fails non-fatally.
                    super::resource_fence::UnconfirmedResources::Fenced(fence) => {
                        return Err(RequestFailure::fence_without_terminal(fence));
                    }
                    super::resource_fence::UnconfirmedResources::Retained => {
                        return Err(RequestFailure::poison_without_terminal(runtime_error));
                    }
                }
                // ISO-2b (#419 R1): the observed instance's session died again before any of
                // its captures succeeded; once recorded, the observe holds only that instance.
                let session_died_again = match links.instance_id() {
                    Some(instance) => self
                        .session_died_again(*instance, &error, HostLocation::ExecuteCaptureBackend)
                        .map_err(RequestFailure::poison_without_terminal)?,
                    None => false,
                };
                let payload = CapturePayloadDraft::failed_with_causes(
                    EventAction::CaptureObserve,
                    DiagnosticCode::CaptureFailed,
                    if spelled(
                        runtime_error.code(),
                        &[
                            SharedCode::CaptureFrameInvalid.code(),
                            SharedCode::FrameWorkspaceUnavailable.code(),
                        ],
                    ) {
                        EffectDisposition::Indeterminate
                    } else {
                        EffectDisposition::NotPerformed
                    },
                    runtime_error.record_outcome(),
                    runtime_error.diagnostic_detail().cloned(),
                    runtime_error.cleanup_cause().cloned(),
                    AuditInput::new(),
                );
                let failed = self.append_event(
                    EventSeverity::Error,
                    EventSource::Device,
                    OriginModule::Capture,
                    EventActor::Runtime,
                    links.clone(),
                    payload,
                )?;
                self.record_required_failure(&runtime_error, &failed, links.clone())?;
                let event = if recognizes {
                    self.append_event(
                        EventSeverity::Error,
                        EventSource::Runtime,
                        OriginModule::Recognition,
                        EventActor::Runtime,
                        links.clone(),
                        RecognitionPayloadDraft::failed(
                            EventAction::RecognitionObserve,
                            DiagnosticCode::CaptureFailed,
                            EffectDisposition::NotPerformed,
                            AuditInput::new(),
                        ),
                    )?
                } else {
                    failed
                };
                let failure = RequestFailure::request(
                    runtime_error,
                    RuntimeReceiptState::Failed,
                    Some(terminal(&event)),
                );
                if session_died_again && let Some(instance) = links.instance_id() {
                    return Err(self
                        .contain_session_death(failure, *instance, links.clone())
                        .map_err(RequestFailure::poison_without_terminal)?);
                }
                return Err(failure);
            }
        };
        if !recognizes && let Err(error) = frame.validate_layout() {
            let invalid = RuntimeHostError::request(
                SharedCode::CaptureFrameInvalid,
                ContractLocation::LiveViewControl,
                RuntimeErrorCode::CaptureFailed,
            )
            .with_native_detail(error.to_string());
            return Err(self.invalid_session_frame(invalid, links.clone(), false));
        }
        Ok(SessionCapture {
            frame,
            producer,
            frame_store,
            requested_sequence,
        })
    }

    pub(super) fn capture_observation_with_links(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        links: EventLinksDraft,
        artifact_links: ArtifactLinksDraft,
        owner: FrameOwner,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<CompletedReadonlyObservation, RequestFailure> {
        let SessionCapture {
            frame,
            frame_store,
            requested_sequence,
            ..
        } = self.capture_session_frame(
            instance_alias,
            &links,
            CaptureDelivery::Shared(owner),
            admission,
        )?;
        // #411 A35 (A35-S2): the frame-change digest, taken before the frame moves into the
        // pipeline and kept in memory with the observation.
        let change_digest = match frame_change_digest_of(&frame) {
            Ok(digest) => digest,
            Err(invalid) => return Err(self.invalid_session_frame(invalid, links, true)),
        };
        let write_context = ArtifactWriteContext::new(
            artifact_links.clone(),
            links.clone(),
            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
        );
        let mut sink = online_observation::ObservationArtifactSink {
            ledger: &self.ledger,
            events: &self.events,
            verified: None,
            frame_retention: Some((
                self.owner_epoch,
                frame_retention::capture_pin_reason(request),
            )),
        };
        let frame_id = links.frame_id().ok_or_else(|| {
            online_observation::observation_integrity_failure(
                HostCode::ObservationFrameIdentityMissing,
            )
        })?;
        let mut pipeline = CapturePipeline::open_with_frame_store(
            Arc::clone(&self.artifacts),
            frame_store,
            CapturePipelineConfig {
                frame_store: self.capture_frame_store_config(),
                retention_class: if request.actor() == EventActor::Lab
                    && request.source() == EventSource::Lab
                {
                    RetentionClass::DebugFull
                } else {
                    RetentionClass::Adaptive
                },
                redaction_state: ArtifactRedactionState::NotRequired,
                ..CapturePipelineConfig::default()
            },
            write_context.clone(),
            &mut sink,
        )
        .map_err(online_observation::observation_artifact_failure)?;
        let mut events = contained_task::RuntimeArtifactEventSink {
            ledger: &self.ledger,
            events: &self.events,
        };
        let mut publish = |store: &ArtifactStore, input: ArtifactWriteRequest<'_>| {
            sink.publish_frame(store, input, Some(*frame_id))
        };
        let (frame_width, frame_height, frame_backend, capture_acquire_us) = (
            frame.width,
            frame.height,
            frame.backend_name,
            frame.capture_acquire_us(),
        );
        let capture_timing = frame.capture_timing();
        // Workflow #522 S5: kept before the frame moves into the pipeline.
        let producer_geometry = frame.geometry.clone();
        let reference = pipeline
            .with_frame_by_value(frame, |pipeline, frame| -> Result<_, RequestFailure> {
                let captured = pipeline
                    .record_frame_with_publisher(
                        FrameStoreFrameInput {
                            frame_index: 0,
                            file_name: "frame-0.png".to_owned(),
                            label: "initial".to_owned(),
                            recognition_state: RecognitionState::CompletedNoMatch,
                            pinned_reason: None,
                            frame,
                        },
                        write_context.clone(),
                        &mut events,
                        Some(&mut publish),
                    )
                    .map_err(|error| self.capture_material_failure(error, links.clone()))?;
                self.record_frame_pressure_failures(pipeline, &captured.frame.frame_failures)?;
                let reference = pipeline
                    .persist_frame_with_publisher(0, &mut events, Some(&mut publish))
                    .map_err(|error| self.capture_material_failure(error, links.clone()))?;
                pipeline
                    .poll_pressure_with_publisher(&write_context, &mut events, Some(&mut publish))
                    .map_err(|error| self.capture_material_failure(error, links.clone()))?;
                pipeline
                    .cleanup_spills()
                    .map_err(|error| self.capture_material_failure(error, links.clone()))?;
                Ok(reference)
            })
            .map_err(|error| self.readonly_frame_admission_failure(error, links.clone()))??;
        let thumbnail = pipeline
            .frame_thumbnail(0)
            .cloned()
            .map_err(|error| self.capture_material_failure(error, links.clone()))?;
        self.mark_observe_duplicate(
            request,
            &links,
            ObserveMark {
                links: links.clone(),
                thumbnail,
                captured_at_unix_ms: reference.created_at_unix_ms(),
            },
        )?;
        let observation = ReadonlyObservation::new(
            frame_width,
            frame_height,
            RecognitionVerdict::FrameDecoded,
            runtime_capture_backend(frame_backend)
                .map_err(RequestFailure::poison_without_terminal)?,
            reference.project(true),
        )
        // ISO-2b (#419, ISO-M row E48): an observation that cannot be formed from its frame fails
        // only this observe, non-fatal, with its own code; nothing is fenced.
        .map_err(|_| {
            RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::ReadonlyObservationInvalid,
                    ContractLocation::ObserveReadonly,
                    RuntimeErrorCode::CaptureFailed,
                ),
                RuntimeReceiptState::Failed,
                None,
            )
        })?;
        self.append_capture_completed(
            links.clone(),
            observation.width(),
            observation.height(),
            capture_acquire_us,
            capture_timing,
        )?;
        let event = self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Recognition,
            EventActor::Runtime,
            links.clone(),
            RecognitionPayloadDraft::completed(
                EventAction::RecognitionObserve,
                EffectDisposition::Performed,
                observation.width(),
                observation.height(),
                observation.verdict(),
                AuditInput::new(),
            ),
        )?;
        let verified = terminal(&sink.verified.ok_or_else(|| {
            online_observation::observation_integrity_failure(
                HostCode::ObservationVerifiedEventMissing,
            )
        })?);
        self.execution()?
            .commit_input_frame(
                instance_alias,
                actingcommand_contract::InputFrameReference {
                    frame_id: *frame_id,
                    width: observation.width(),
                    height: observation.height(),
                },
                owner,
            )
            // ISO-2 (#419, ISO-M rows E14, E15): a commit refused by the instance's session
            // fails only this observe.
            .map_err(|error| {
                RequestFailure::frame_handoff(
                    HostLocation::CommitCaptureInputFrame,
                    &error,
                    links.instance_id().copied(),
                )
            })?;
        let size = (observation.width(), observation.height());
        if let (Some(instance_id), Some(rotation)) = (
            links.instance_id().copied(),
            frame_rotation(size, &producer_geometry),
        ) {
            lock(&self.observe_marks, HostLocation::LockObserveMarks)?.hold_rotation(
                instance_id,
                FrameRotation {
                    frame_id: *frame_id,
                    size,
                    rotation,
                },
            );
        }
        Ok(CompletedReadonlyObservation {
            observation,
            requested_sequence,
            terminal: event,
            verified,
            links,
            artifact_links,
            change_digest,
            producer_geometry,
        })
    }

    /// Since 0.12.198 (`runtime-client` 45; `contracts/display-adapter.md` section 11): the
    /// display's rotation as the frame `frame_id` of `size`, observed on the instance
    /// `instance_alias`, recorded it. `None` when it is not held: another instance's, another size,
    /// a frame that is not its whole display, one the later frames of the instance let go, one
    /// before this start, a run's own (no answer names it), or an instance that is not registered.
    pub(super) fn observed_frame_rotation(
        &self,
        instance_alias: &str,
        frame_id: FrameId,
        size: (u32, u32),
    ) -> RuntimeHostResult<Option<CaptureRotationObservation>> {
        let instance_id = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .iter()
        .find(|(_, instance)| instance.instance_alias == instance_alias)
        .map(|(instance_id, _)| *instance_id);
        let Some(instance_id) = instance_id else {
            return Ok(None);
        };
        Ok(
            lock(&self.observe_marks, HostLocation::LockObserveMarks)?.rotation_of(
                instance_id,
                frame_id,
                size,
            ),
        )
    }

    /// Workflow #375 R5c: after an observe frame is persisted, under the instance's admission
    /// lock (so the host's order is the ledger's), compares it with the previous observe frame
    /// of its instance and origin. A near-duplicate captured less than 50 s after it gets one
    /// material-preserving `capture.dedup_window`, linked like every marker to the
    /// representative (the previous frame) and preserving the new frame.
    fn mark_observe_duplicate(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        links: &EventLinksDraft,
        current: ObserveMark,
    ) -> Result<(), RequestFailure> {
        // Observe links always name the instance; a frame without one has no chain.
        let Some(instance_id) = links.instance_id().copied() else {
            return Ok(());
        };
        let key = (
            instance_id,
            frame_retention::capture_pin_reason(request)
                == actingcommand_contract::ArtifactPinReason::Lab,
        );
        let mut marks = lock(&self.observe_marks, HostLocation::LockObserveMarks)?;
        if let Some(marker) = marks.marker(key, &current) {
            self.append_event(
                EventSeverity::Info,
                EventSource::System,
                OriginModule::CapturePipeline,
                EventActor::System,
                marker.representative,
                CapturePayloadDraft::dedup_window_preserving_material(
                    links,
                    marker.duration_ms,
                    AuditInput::new(),
                ),
            )?;
        }
        marks.record(key, current);
        Ok(())
    }

    fn issue_readonly_capability(
        &self,
        instance_id: InstanceId,
    ) -> Result<IssuedReadOnlyCaptureCapability, RequestFailure> {
        self.events
            .issuer()
            .issue_readonly_capture_capability(self.owner_epoch, instance_id)
            .map_err(|_| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::ReadonlyCapabilityIssueFailed,
                    HostLocation::IssueReadonlyCapability,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })
    }

    pub(super) fn append_capture_completed(
        &self,
        links: EventLinksDraft,
        width: u32,
        height: u32,
        capture_acquire_us: Option<u64>,
        capture_timing: Option<actingcommand_contract::CaptureTiming>,
    ) -> Result<PersistedEvent, RequestFailure> {
        self.append_event(
            EventSeverity::Info,
            EventSource::Device,
            OriginModule::Capture,
            EventActor::Runtime,
            links,
            CapturePayloadDraft::completed_with_timing(
                EventAction::CaptureObserve,
                EffectDisposition::Performed,
                width,
                height,
                capture_acquire_us,
                capture_timing,
                AuditInput::new(),
            ),
        )
    }
}

#[cfg(test)]
mod observe_mark_tests {
    use super::*;

    fn mark(captured_at_unix_ms: u64, shade: u8) -> ObserveMark {
        let frame = actingcommand_device::Frame::from_pixels(
            2,
            1,
            vec![shade; 6],
            actingcommand_device::PixelFormat::Rgb8,
            actingcommand_device::CaptureBackendName::AdbScreencap,
        )
        .expect("frame");
        ObserveMark {
            links: EventLinksDraft::default(),
            thumbnail: actingcommand_artifact_store::FrameThumbnail::of_frame(&frame),
            captured_at_unix_ms,
        }
    }

    #[test]
    fn observe_frames_chain_per_instance_and_origin_within_50_seconds() {
        let instance = *actingcommand_contract::IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance")
            .transport();
        let explicit = (instance, false);
        let lab = (instance, true);
        let mut marks = ObserveMarks::default();
        // The first observe capture after a start has no predecessor.
        assert!(marks.marker(explicit, &mark(1_000, 10)).is_none());
        marks.record(explicit, mark(1_000, 10));
        // A Lab capture never chains with an actingctl capture.
        assert!(marks.marker(lab, &mark(2_000, 10)).is_none());
        marks.record(lab, mark(2_000, 10));
        // Identical and less than 50 s later: marked against the previous frame of its origin.
        assert_eq!(
            marks
                .marker(explicit, &mark(50_999, 10))
                .map(|marker| marker.duration_ms),
            Some(49_999)
        );
        // 50 s or more later starts a new chain; so does a frame that is not similar.
        assert!(marks.marker(explicit, &mark(51_000, 10)).is_none());
        assert!(marks.marker(explicit, &mark(2_000, 200)).is_none());
    }

    // Since 0.12.198 (`runtime-client` 45; `contracts/display-adapter.md` section 11): an instance's
    // latest `HELD_FRAME_ROTATIONS` frames are held by their identity and size, the oldest let go
    // for a newer one, no frame found under another instance, and none of a removed one.
    #[test]
    fn the_rotations_of_an_instances_latest_frames_are_held_and_no_others() {
        let ids = actingcommand_contract::IdentifierIssuer::new().expect("issuer");
        let [first, second] =
            [(); 2].map(|()| *ids.mint_instance_id().expect("instance").transport());
        let size = (1_600, 720);
        let rotation = CaptureRotationObservation::Observed {
            rotation: actingcommand_contract::CaptureRotation::R270,
            source: actingcommand_contract::CaptureRotationSource::DumpsysDisplayOrientation,
        };
        let frames = (0..=HELD_FRAME_ROTATIONS)
            .map(|_| *ids.mint_frame_id().expect("frame").transport())
            .collect::<Vec<_>>();
        let mut marks = ObserveMarks::default();
        for frame_id in &frames {
            marks.hold_rotation(
                first,
                FrameRotation {
                    frame_id: *frame_id,
                    size,
                    rotation,
                },
            );
        }
        let held = |marks: &ObserveMarks, instance| {
            frames
                .iter()
                .filter(|frame_id| marks.rotation_of(instance, **frame_id, size) == Some(rotation))
                .count()
        };
        assert_eq!(held(&marks, first), HELD_FRAME_ROTATIONS);
        assert_eq!(marks.rotation_of(first, frames[0], size), None, "let go");
        assert_eq!(marks.rotation_of(first, frames[1], (720, 1_600)), None);
        assert_eq!(held(&marks, second), 0);
        marks.forget_instance(first);
        assert_eq!(held(&marks, first), 0);
    }

    // A frame's rotation is the one its geometry records, none known where its producer recorded no
    // geometry; a frame that is a part of its display, or turned from it, has none to hold.
    #[test]
    fn a_frame_that_is_not_its_whole_display_has_no_rotation_to_hold() {
        let rotation = CaptureRotationObservation::Observed {
            rotation: actingcommand_contract::CaptureRotation::R90,
            source: actingcommand_contract::CaptureRotationSource::DumpsysDisplayOrientation,
        };
        let extent = CaptureExtent::new(1_600, 720).expect("extent");
        let observed =
            CaptureGeometryObservation::Observed(actingcommand_contract::CaptureGeometry {
                backend: actingcommand_contract::CaptureBackendName::Acipb,
                source: actingcommand_contract::CaptureGeometrySource::AcipbFrameHeader,
                logical_display_extent: extent,
                rotation,
                sampled_at: std::time::SystemTime::UNIX_EPOCH,
                frame_transform: None,
                safe_insets: None,
            });
        assert_eq!(frame_rotation((1_600, 720), &observed), Some(rotation));
        assert_eq!(frame_rotation((1_280, 720), &observed), None, "cropped");
        assert_eq!(frame_rotation((720, 1_600), &observed), None, "turned");
        let unknown = CaptureGeometryObservation::Unknown(
            actingcommand_contract::CaptureGeometryUnknownReason::BackendUnsupported,
        );
        assert_eq!(
            frame_rotation((1_600, 720), &unknown),
            Some(CaptureRotationObservation::NotProvidedBySource)
        );
    }
}
