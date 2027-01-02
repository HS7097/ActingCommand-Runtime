// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    CleanupCauseDraft, CleanupCauseSeverity, DiagnosticDetailDraft, EventId, InstanceId,
    LifecycleCauseDraft, LifecycleFailurePhase, LifecycleNativeDetail, OwnerResourceDisposition,
    ResourceDisposition, ResourceDispositionScope, ResourceQuiescence, RuntimeResourceClosePhase,
    RuntimeResourceKind, Sensitivity,
};
use actingcommand_device::{
    DeviceCloseOccurrence, DeviceClosePhase, DeviceError, DeviceErrorSensitivity,
    DeviceErrorSeverity, DeviceResourceClosePhase, DeviceResourceKind, DeviceResourceQuiescence,
};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, OnceLock};
mod adb_recovery;
mod vendor_stdio;
pub(crate) use adb_recovery::adb_recovery_record;

pub type ExecutionKernelResult<T> = Result<T, ExecutionKernelError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionStdioObservation {
    pub facts: Arc<actingcommand_contract::VendorStdioFacts>,
    pub recorded_event: Arc<OnceLock<EventId>>,
}

impl ExecutionStdioObservation {
    pub(crate) fn from_device(value: &actingcommand_device::DeviceStdioObservation) -> Self {
        Self {
            facts: Arc::new(vendor_stdio::convert(&value.facts)),
            recorded_event: value.occurrence.recorded_event::<EventId>(),
        }
    }
}

pub(crate) fn merge_stdio_observations(
    target: &mut Vec<ExecutionStdioObservation>,
    incoming: &[ExecutionStdioObservation],
) {
    for observation in incoming {
        if !target
            .iter()
            .any(|current| Arc::ptr_eq(&current.recorded_event, &observation.recorded_event))
        {
            target.push(observation.clone());
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionLifecycleCause {
    pub cause: LifecycleCauseDraft,
    pub recorded_event: Arc<OnceLock<EventId>>,
    source_occurrence: Option<Arc<DeviceCloseOccurrence>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExecutionResourceContribution {
    pub occurrence: Arc<DeviceCloseOccurrence>,
    pub disposition: ResourceDisposition,
}

pub(crate) fn merge_resource_contributions(
    target: &mut Vec<ExecutionResourceContribution>,
    incoming: &[ExecutionResourceContribution],
) {
    for contribution in incoming {
        if let Some(current) = target
            .iter_mut()
            .find(|current| Arc::ptr_eq(&current.occurrence, &contribution.occurrence))
        {
            assert_eq!(current.disposition.scope, contribution.disposition.scope);
            // A retained backend can report part of its owned resources before Close
            // reports the complete boundary. Its identity counts that owner only once.
            current.disposition.resource_count = current
                .disposition
                .resource_count
                .max(contribution.disposition.resource_count);
            if contribution.disposition.quiescence == ResourceQuiescence::Unconfirmed {
                current.disposition.quiescence = ResourceQuiescence::Unconfirmed;
            }
        } else {
            target.push(contribution.clone());
        }
    }
}

pub(crate) fn resource_dispositions(
    contributions: &[ExecutionResourceContribution],
) -> Option<Vec<ResourceDisposition>> {
    if contributions.is_empty() {
        return None;
    }
    let mut groups: Vec<ResourceDisposition> = Vec::new();
    for contribution in contributions {
        let incoming = contribution.disposition;
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group.scope == incoming.scope)
        {
            group.resource_count = group
                .resource_count
                .checked_add(incoming.resource_count)
                .expect("execution resource count overflow");
            if incoming.quiescence == ResourceQuiescence::Unconfirmed {
                group.quiescence = ResourceQuiescence::Unconfirmed;
            }
        } else {
            groups.push(incoming);
        }
    }
    groups.sort_by_key(|group| match group.scope {
        ResourceDispositionScope::OperationResources => 0,
        ResourceDispositionScope::SessionBackends => 1,
    });
    Some(groups)
}

#[derive(Clone)]
pub struct ExecutionKernelError {
    code: Code,
    secondary_code: Option<Code>,
    device_severity: Option<DeviceErrorSeverity>,
    lifecycle: Box<ExecutionFailureContext>,
    closed_sessions: Vec<(InstanceId, ExecutionKernelError)>,
    instance_id: Option<InstanceId>,
    resource_quiescence: Option<ResourceQuiescence>,
    resource_count: u16,
}

/// Diagnostics and committed-fact identities shared by the kernel and its consumers.
/// Clones retain the identities of the original failure, causes and stdio observations.
#[derive(Clone, Default)]
pub struct ExecutionFailureContext {
    backend_open: Vec<actingcommand_device::BackendOpenObservation>,
    diagnostic_detail: Option<Box<DiagnosticDetailDraft>>,
    cleanup_cause: Option<Box<CleanupCauseDraft>>,
    vendor_stdio: Vec<ExecutionStdioObservation>,
    adb_recovery: Option<Box<actingcommand_contract::AdbTargetRecovery>>,
    recorded_event: Arc<OnceLock<EventId>>,
    native_detail: Option<Box<LifecycleNativeDetail>>,
    /// The native detail is the device message that the failure's own diagnostic detail
    /// carried before ledger revision 3 (a device failure without a fixed summary). The
    /// failure record's outcome holds it, so it needs no extra lifecycle record.
    native_detail_is_device_message: bool,
    causes: Vec<ExecutionLifecycleCause>,
    resources: Vec<ExecutionResourceContribution>,
    close_recording: bool,
    prior_recorded_event: Option<Arc<OnceLock<EventId>>>,
    /// #411 A50: why a capture open failed, when the device backend could tell.
    capture_open: Option<Box<actingcommand_device::CaptureOpenFailure>>,
    /// ISO-2b (#419 R1, ISO-M row E08): why the input's operation check stopped the input, when
    /// it did (the primary device failure's; a merged failure keeps the primary's).
    input_check_stop: Option<actingcommand_device::InputCheckStop>,
    /// #402 HS-3: why a paired Nemu open found no application index, when it refused for that.
    nemu_app_index_problem: Option<actingcommand_device::NemuAppIndexProblem>,
    /// Workflow #463 KB-1 fix round 1 (R2): the backend refused the input before it sent
    /// anything, because it does not perform it (the primary device failure's).
    input_unsupported: bool,
    /// Since 0.12.206: in what the screen read just before a press was not the one the press was
    /// for, when that refused it (the primary device failure's).
    input_screen_change: Option<actingcommand_device::InputScreenChange>,
    /// Workflow #479 F-2: the provider refused the operation before anything was opened, because
    /// this build has no backend for it on the instance's device system (the primary device
    /// failure's).
    device_system_unsupported: bool,
    /// Workflow #479 F-3a: why an iOS handset's capture through `acib` took no frame (the primary
    /// device failure's).
    ios_capture: Option<actingcommand_device::IosCaptureFailure>,
    /// Workflow #479 F-3a: the capture backend refused the picture it took as no frame and stays
    /// open holding nothing, so the capture closes no session (the primary device failure's).
    frame_refused: Option<actingcommand_device::FrameRefusal>,
    /// Workflow #479 IOS-APP: why an iOS handset's application command through `acib` failed (the
    /// primary device failure's).
    ios_application: Option<actingcommand_device::IosApplicationFailure>,
    /// Workflow #479 IOS-RUN: why an iOS handset's input through `acib` failed or was refused (the
    /// primary device failure's).
    ios_input: Option<actingcommand_device::IosInputFailure>,
    /// Workflow #479 IOS-RUN fix round 2: why the `acib release` that followed an iOS handset's
    /// gesture whose press is not known to have ended failed (the primary device failure's).
    ios_input_release: Option<actingcommand_device::IosInputFailure>,
    /// Workflow #515 ACIPB-WIRE: why an Android handset's touch open, input or frame through
    /// ACIPB failed or was refused (the primary device failure's).
    acipb: Option<actingcommand_device::AcipbFailure>,
}

impl ExecutionFailureContext {
    /// Workflow #515 ACIPB-WIRE: why the ACIPB touch open, input or frame this failure ended
    /// failed, when it was one (`DeviceError::acipb_failure`).
    pub const fn acipb_failure(&self) -> Option<&actingcommand_device::AcipbFailure> {
        self.acipb.as_ref()
    }

    /// Workflow #479 IOS-RUN: why the iOS handset's input this failure ended failed, when it was
    /// one (`DeviceError::ios_input_failure`).
    pub const fn ios_input_failure(&self) -> Option<actingcommand_device::IosInputFailure> {
        self.ios_input
    }

    /// Workflow #479 IOS-RUN fix round 2: why the `acib release` that followed the iOS handset's
    /// gesture this failure ended failed, when it did (`DeviceError::ios_input_release_failure`).
    pub const fn ios_input_release_failure(&self) -> Option<actingcommand_device::IosInputFailure> {
        self.ios_input_release
    }

    /// Workflow #479 IOS-APP: why the iOS handset's application command this failure ended failed,
    /// when it was one (`DeviceError::ios_application_failure`).
    pub const fn ios_application_failure(
        &self,
    ) -> Option<actingcommand_device::IosApplicationFailure> {
        self.ios_application
    }

    /// Workflow #479 F-3a: why the iOS handset's capture this failure ended took no frame, when it
    /// was one (`DeviceError::ios_capture_failure`).
    pub const fn ios_capture_failure(&self) -> Option<actingcommand_device::IosCaptureFailure> {
        self.ios_capture
    }

    /// Workflow #479 F-3a: why the capture backend refused its picture as no frame, when it did
    /// (`DeviceError::frame_refused`): the backend stays open and the session is kept.
    pub const fn frame_refused(&self) -> Option<actingcommand_device::FrameRefusal> {
        self.frame_refused
    }

    /// Workflow #479 F-2: whether the provider refused the operation this failure ended before
    /// anything was opened, because this build has no backend for it on the instance's device
    /// system (`DeviceError::device_system_unsupported`, an iOS handset).
    pub const fn device_system_unsupported(&self) -> bool {
        self.device_system_unsupported
    }

    /// Workflow #463 KB-1 fix round 1 (the coordinator's ruling R2 of 11-16): whether the input
    /// backend refused the input this failure ended before it sent anything, because it does not
    /// perform it (`DeviceError::input_unsupported`): nothing was performed.
    pub const fn input_unsupported(&self) -> bool {
        self.input_unsupported
    }

    /// Since 0.12.206: in what the screen was not the one the press this failure refused was for
    /// (`ExecutionKernel::input_on_screen`), with the screen as it was read, when that refused it
    /// (`DeviceError::input_screen_change`): nothing was pressed, and [`Self::input_unsupported`]
    /// answers true beside it.
    pub const fn input_screen_change(&self) -> Option<actingcommand_device::InputScreenChange> {
        self.input_screen_change
    }

    /// #402 HS-3: why the paired Nemu open this failure ended found no application index, when
    /// the provider refused it for that.
    pub const fn nemu_app_index_problem(
        &self,
    ) -> Option<actingcommand_device::NemuAppIndexProblem> {
        self.nemu_app_index_problem
    }

    /// ISO-2b (#419 R1, ISO-M row E08): why the input's operation check stopped the input this
    /// failure ended, when it did: the work that admitted the input ended, not the device.
    pub const fn input_check_stop(&self) -> Option<actingcommand_device::InputCheckStop> {
        self.input_check_stop
    }

    pub fn resource_dispositions(&self) -> Option<Vec<ResourceDisposition>> {
        resource_dispositions(&self.resources)
    }

    pub fn prior_recorded_event(&self) -> Option<EventId> {
        self.prior_recorded_event
            .as_ref()
            .and_then(|receipt| receipt.get().copied())
    }

    pub const fn is_resource_close_recording(&self) -> bool {
        self.close_recording
    }
    pub fn backend_open_observations(&self) -> &[actingcommand_device::BackendOpenObservation] {
        &self.backend_open
    }

    pub fn diagnostic_detail(&self) -> Option<&DiagnosticDetailDraft> {
        self.diagnostic_detail.as_deref()
    }

    pub fn cleanup_cause(&self) -> Option<&CleanupCauseDraft> {
        self.cleanup_cause.as_deref()
    }

    pub fn native_detail(&self) -> Option<&LifecycleNativeDetail> {
        self.native_detail.as_deref()
    }

    /// Whether the native detail is the device message of a failure without a fixed summary,
    /// which the failure record's own outcome carries (see the field).
    pub const fn native_detail_is_device_message(&self) -> bool {
        self.native_detail_is_device_message
    }

    pub fn adb_recovery(&self) -> Option<&actingcommand_contract::AdbTargetRecovery> {
        self.adb_recovery.as_deref()
    }

    /// #411 A50: why the capture open this failure ended failed, when the device backend could
    /// tell.
    pub fn capture_open_failure(&self) -> Option<&actingcommand_device::CaptureOpenFailure> {
        self.capture_open.as_deref()
    }

    pub fn lifecycle_causes(&self) -> &[ExecutionLifecycleCause] {
        &self.causes
    }

    pub fn vendor_stdio(&self) -> &[ExecutionStdioObservation] {
        &self.vendor_stdio
    }

    pub fn recorded_event(&self) -> &Arc<OnceLock<EventId>> {
        &self.recorded_event
    }

    pub fn with_diagnostic_detail(mut self, detail: DiagnosticDetailDraft) -> Self {
        if self.diagnostic_detail.is_none() {
            self.diagnostic_detail = Some(Box::new(detail));
        }
        self
    }

    pub fn with_native_detail(mut self, detail: LifecycleNativeDetail) -> Self {
        self.native_detail = Some(Box::new(detail));
        self.native_detail_is_device_message = false;
        self
    }

    /// REC-CONTENT (Runtime host): this context without its native detail, for a failure whose
    /// record the ledger's content check refused and that is handed on without that text. Every
    /// other member, the recording identity included, stays.
    pub fn without_native_detail(mut self) -> Self {
        self.native_detail = None;
        self.native_detail_is_device_message = false;
        self
    }

    pub fn with_related_stdio(mut self, related: &Self) -> Self {
        for observation in &related.backend_open {
            if !self
                .backend_open
                .iter()
                .any(|current| Arc::ptr_eq(&current.occurrence, &observation.occurrence))
            {
                self.backend_open.push(observation.clone());
            }
        }
        merge_stdio_observations(&mut self.vendor_stdio, &related.vendor_stdio);
        self
    }

    /// Retains each cause and its receipt when preserving a related close boundary.
    pub fn with_related_causes(mut self, related: &Self) -> Self {
        self.causes.extend(related.causes.iter().cloned());
        self
    }

    /// A newly combined message has its own receipt; shared receipts are untouched.
    pub fn with_fresh_recording(mut self) -> Self {
        self.recorded_event = Arc::new(OnceLock::new());
        self
    }

    /// Reuses the original failure's receipt after adding return-path context.
    pub fn with_recording_from(mut self, source: &Self) -> Self {
        self.recorded_event = Arc::clone(&source.recorded_event);
        self
    }

    fn merge(&mut self, secondary: &mut Self) {
        merge_resource_contributions(&mut self.resources, &secondary.resources);
        if secondary.close_recording && !self.close_recording {
            self.recorded_event = Arc::clone(&secondary.recorded_event);
            self.prior_recorded_event = secondary.prior_recorded_event.clone();
            self.close_recording = true;
        }
        for observation in &secondary.backend_open {
            if !self
                .backend_open
                .iter()
                .any(|current| Arc::ptr_eq(&current.occurrence, &observation.occurrence))
            {
                self.backend_open.push(observation.clone());
            }
        }
        merge_stdio_observations(&mut self.vendor_stdio, &secondary.vendor_stdio);
        for cause in std::mem::take(&mut secondary.causes) {
            if self.causes.iter().any(|current| {
                Arc::ptr_eq(&current.recorded_event, &cause.recorded_event)
                    || match (&current.source_occurrence, &cause.source_occurrence) {
                        (Some(current), Some(incoming)) => Arc::ptr_eq(current, incoming),
                        _ => false,
                    }
            }) {
                continue;
            }
            self.causes.push(cause);
        }
        if self.cleanup_cause.is_none() {
            self.cleanup_cause = secondary.cleanup_cause.take();
        }
    }
}

impl PartialEq for ExecutionKernelError {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code
            && self.secondary_code == other.secondary_code
            && self.device_severity == other.device_severity
            && self.diagnostic_detail() == other.diagnostic_detail()
            && self.cleanup_cause() == other.cleanup_cause()
    }
}
impl Eq for ExecutionKernelError {}

impl ExecutionKernelError {
    pub(crate) fn with_backend_open_observations(
        mut self,
        observations: &[actingcommand_device::BackendOpenObservation],
    ) -> Self {
        for observation in observations {
            if !self
                .lifecycle
                .backend_open
                .iter()
                .any(|current| Arc::ptr_eq(&current.occurrence, &observation.occurrence))
            {
                self.lifecycle.backend_open.push(observation.clone());
            }
        }
        self
    }

    pub(crate) fn with_backend_session_generation(mut self, generation: u64) -> Self {
        for observation in &mut self.lifecycle.backend_open {
            observation.report.session_generation = generation;
        }
        self
    }

    pub fn failure_context(&self) -> &ExecutionFailureContext {
        &self.lifecycle
    }

    pub(crate) fn resource_contributions(&self) -> &[ExecutionResourceContribution] {
        &self.lifecycle.resources
    }

    pub fn vendor_stdio(&self) -> &[ExecutionStdioObservation] {
        self.lifecycle.vendor_stdio()
    }

    pub(crate) fn with_stdio_observations(
        mut self,
        observations: &[ExecutionStdioObservation],
    ) -> Self {
        merge_stdio_observations(&mut self.lifecycle.vendor_stdio, observations);
        self
    }

    pub fn adb_recovery(&self) -> Option<&actingcommand_contract::AdbTargetRecovery> {
        self.lifecycle.adb_recovery()
    }
    pub(crate) fn fatal(code: impl Into<Code>) -> Self {
        Self {
            code: code.into(),
            secondary_code: None,
            device_severity: None,
            lifecycle: Box::default(),
            closed_sessions: Vec::new(),
            instance_id: None,
            resource_quiescence: None,
            resource_count: 0,
        }
    }

    pub(crate) fn device(code: impl Into<Code>, error: &DeviceError) -> Self {
        Self::device_with_scope(
            code.into(),
            error,
            ResourceDispositionScope::OperationResources,
        )
    }

    pub(crate) fn device_acquisition(code: impl Into<Code>, error: &DeviceError) -> Self {
        let mut result = Self::device(code, error);
        for resource in &mut result.lifecycle.resources {
            resource.disposition.scope = ResourceDispositionScope::OperationResources;
        }
        result
    }

    pub(crate) fn device_close(code: impl Into<Code>, error: &DeviceError) -> Self {
        Self::device_with_scope(
            code.into(),
            error,
            ResourceDispositionScope::SessionBackends,
        )
    }

    fn device_with_scope(
        code: Code,
        error: &DeviceError,
        default_scope: ResourceDispositionScope,
    ) -> Self {
        let code = match error.frame_memory_failure() {
            Some(actingcommand_device::FrameMemoryFailure::Capacity) => {
                SharedCode::FrameWorkspaceUnavailable.code()
            }
            Some(actingcommand_device::FrameMemoryFailure::Owner) => {
                SharedCode::FrameMemoryOwnerMissingOrMismatched.code()
            }
            Some(actingcommand_device::FrameMemoryFailure::Accounting) => {
                SharedCode::FrameMemoryAccountingInvalid.code()
            }
            Some(actingcommand_device::FrameMemoryFailure::BudgetSource) => {
                SharedCode::FrameMemoryBudgetSourceFailed.code()
            }
            None if code.as_str().starts_with("capture_backend_")
                && error.diagnostic().is_some_and(|diagnostic| {
                    diagnostic.category() == actingcommand_device::DeviceErrorCategory::FrameLayout
                }) =>
            {
                SharedCode::CaptureFrameInvalid.code()
            }
            None => code,
        };
        let mut causes = error
            .close_causes()
            .iter()
            .map(|cause| ExecutionLifecycleCause {
                source_occurrence: Some(Arc::clone(&cause.occurrence)),
                cause: LifecycleCauseDraft::new(
                    match cause.phase {
                        DeviceClosePhase::Reset => LifecycleFailurePhase::Reset,
                        DeviceClosePhase::ChildStop => LifecycleFailurePhase::ChildStop,
                        DeviceClosePhase::StderrReaderJoin => {
                            LifecycleFailurePhase::StderrReaderJoin
                        }
                        DeviceClosePhase::UnexpectedStderr => {
                            LifecycleFailurePhase::UnexpectedStderr
                        }
                    },
                    cause.backend,
                    code,
                    cleanup_severity(cause.severity),
                )
                .with_native_detail(LifecycleNativeDetail::new(
                    &cause.detail,
                    cause.detail_truncated,
                )),
                recorded_event: cause.occurrence.recorded_event::<EventId>(),
            })
            .collect::<Vec<_>>();
        causes.extend(error.resource_close_causes().iter().map(|cause| {
            ExecutionLifecycleCause {
                source_occurrence: Some(Arc::clone(cause.occurrence())),
                cause: LifecycleCauseDraft::new(
                    LifecycleFailurePhase::ResourceClose,
                    cause.backend(),
                    code,
                    cleanup_severity(cause.severity()),
                )
                .with_native_detail(LifecycleNativeDetail::new(
                    cause.detail(),
                    cause.detail_truncated(),
                ))
                .with_last_native_detail(cause.last_detail().map(|detail| {
                    LifecycleNativeDetail::new(detail, cause.last_detail_truncated())
                }))
                .with_resource_context(
                    runtime_resource_kind(cause.resource()),
                    runtime_resource_phase(cause.phase()),
                    cause.candidate_index(),
                    cause.native_instance(),
                    runtime_quiescence(
                        error
                            .resource_quiescence()
                            .unwrap_or(DeviceResourceQuiescence::Unconfirmed),
                    ),
                    if error.resource_quiescence() == Some(DeviceResourceQuiescence::Confirmed) {
                        OwnerResourceDisposition::ConfirmedClosed
                    } else {
                        OwnerResourceDisposition::Unconfirmed
                    },
                    cause.observation_count(),
                    cause.dropped_count(),
                )
                .with_vendor_stdio_facts(cause.vendor_stdio().map(vendor_stdio::convert)),
                recorded_event: cause.occurrence().recorded_event::<EventId>(),
            }
        }));
        Self {
            code,
            secondary_code: None,
            device_severity: Some(error.severity()),
            lifecycle: Box::new(ExecutionFailureContext {
                backend_open: error.backend_open_observations().to_vec(),
                diagnostic_detail: device_diagnostic_detail(error),
                vendor_stdio: error
                    .vendor_stdio()
                    .iter()
                    .map(ExecutionStdioObservation::from_device)
                    .collect(),
                adb_recovery: error.adb_recovery().map(adb_recovery_record).map(Box::new),
                native_detail: device_native_detail(error),
                native_detail_is_device_message: error.diagnostic_message().is_none(),
                capture_open: error.capture_open_failure().cloned().map(Box::new),
                input_check_stop: error.input_check_stop(),
                nemu_app_index_problem: error.nemu_app_index_problem(),
                input_unsupported: error.input_unsupported(),
                input_screen_change: error.input_screen_change(),
                device_system_unsupported: error.device_system_unsupported(),
                ios_capture: error.ios_capture_failure(),
                frame_refused: error.frame_refused(),
                ios_application: error.ios_application_failure(),
                ios_input: error.ios_input_failure(),
                ios_input_release: error.ios_input_release_failure(),
                acipb: error.acipb_failure().cloned(),
                causes,
                resources: error
                    .resource_contributions()
                    .map(|(occurrence, quiescence, resource_count, scope)| {
                        ExecutionResourceContribution {
                            occurrence: Arc::clone(occurrence),
                            disposition: ResourceDisposition {
                                scope: scope.unwrap_or(default_scope),
                                resource_count,
                                quiescence: runtime_quiescence(quiescence),
                            },
                        }
                    })
                    .collect(),
                ..ExecutionFailureContext::default()
            }),
            closed_sessions: Vec::new(),
            instance_id: None,
            resource_quiescence: error.resource_quiescence().map(runtime_quiescence),
            resource_count: error.resource_count(),
        }
    }

    pub(crate) fn merge(mut primary: Self, mut secondary: Self) -> Self {
        primary.lifecycle.merge(&mut secondary.lifecycle);
        primary.refresh_resource_summary();
        primary
            .closed_sessions
            .append(&mut secondary.closed_sessions);
        if primary.code == secondary.code
            && primary.secondary_code == secondary.secondary_code
            && primary.device_severity == secondary.device_severity
        {
            return primary;
        }
        primary.secondary_code = Some(secondary.code);
        primary.device_severity =
            merge_severity(primary.device_severity, secondary.device_severity);
        primary
    }

    /// Retains the primary operation and the real result of its owner-led cleanup.
    pub fn merge_cleanup(mut primary: Self, secondary: Self) -> Self {
        if primary.lifecycle.cleanup_cause.is_none()
            && !Arc::ptr_eq(primary.recorded_event(), secondary.recorded_event())
            && !(secondary.lifecycle.close_recording && primary.code == secondary.code)
        {
            // Ledger revision 3: the cleanup is the failure's `cleanup` link (its code, with
            // its device text as a foreign link) and its typed detail.
            primary.lifecycle.cleanup_cause = Some(Box::new(
                CleanupCauseDraft::new(
                    secondary.code,
                    if secondary.is_fatal() {
                        CleanupCauseSeverity::Fatal
                    } else {
                        CleanupCauseSeverity::Transient
                    },
                    secondary.diagnostic_detail().cloned(),
                )
                .with_native_detail(secondary.native_detail().cloned()),
            ));
        }
        Self::merge(primary, secondary)
    }

    fn refresh_resource_summary(&mut self) {
        self.resource_count = 0;
        self.resource_quiescence = None;
        for contribution in &self.lifecycle.resources {
            self.resource_count = self
                .resource_count
                .checked_add(contribution.disposition.resource_count)
                .expect("execution resource count overflow");
            self.resource_quiescence = merge_quiescence(
                self.resource_quiescence,
                Some(contribution.disposition.quiescence),
            );
        }
    }

    pub(crate) fn with_close_outcome(
        mut self,
        outcome: &crate::ExecutionResourceCloseOutcome,
    ) -> Self {
        self = self.with_stdio_observations(outcome.vendor_stdio());
        merge_resource_contributions(&mut self.lifecycle.resources, &outcome.resources);
        self.refresh_resource_summary();
        self
    }

    /// Allocate once at the real Close composition, before response/join/cache clones.
    pub(crate) fn with_close_recording(mut self) -> Self {
        self.lifecycle.prior_recorded_event = Some(Arc::clone(self.recorded_event()));
        *self.lifecycle = self.lifecycle.as_ref().clone().with_fresh_recording();
        self.lifecycle.close_recording = true;
        self
    }

    pub(crate) fn merge_retirement(mut primary: Self, secondary: Self) -> Self {
        let cause = LifecycleCauseDraft::new(
            LifecycleFailurePhase::Retirement,
            "execution_kernel",
            secondary.code,
            if secondary.is_fatal() {
                CleanupCauseSeverity::Fatal
            } else {
                CleanupCauseSeverity::Transient
            },
        )
        .with_detail(secondary.diagnostic_detail().cloned());
        // Ledger revision 3: the retired failure's device text rides on the cause's
        // `foreign_other_error` link instead of its detail's message.
        let cause = match secondary.native_detail() {
            Some(native) => cause.with_native_detail(native.clone()),
            None => cause,
        };
        primary.lifecycle.causes.push(ExecutionLifecycleCause {
            source_occurrence: None,
            cause,
            recorded_event: Arc::clone(&secondary.lifecycle.recorded_event),
        });
        Self::merge(primary, secondary)
    }

    pub fn recorded_event(&self) -> &Arc<OnceLock<EventId>> {
        self.lifecycle.recorded_event()
    }
    pub const fn instance_id(&self) -> Option<InstanceId> {
        self.instance_id
    }
    pub(crate) fn with_instance_id(mut self, instance_id: InstanceId) -> Self {
        self.instance_id = Some(instance_id);
        self
    }
    pub fn lifecycle_causes(&self) -> &[ExecutionLifecycleCause] {
        self.lifecycle.lifecycle_causes()
    }
    pub fn native_detail(&self) -> Option<&LifecycleNativeDetail> {
        self.lifecycle.native_detail()
    }
    pub const fn resource_quiescence(&self) -> Option<ResourceQuiescence> {
        self.resource_quiescence
    }
    /// Workflow #479 F-3a fix round 1: whether this failure is a picture its backend refused as no
    /// frame ([`ExecutionFailureContext::frame_refused`]) and leaves no resource unconfirmed. Only
    /// such a failure keeps its session and closes nothing (the kernel, the session's worker and
    /// the host's close read this one test); one that carries the mark beside an unconfirmed
    /// resource is an unconfirmed resource and is handled as one.
    pub fn frame_refused_holding_nothing(&self) -> bool {
        self.lifecycle.frame_refused().is_some()
            && self.resource_quiescence != Some(ResourceQuiescence::Unconfirmed)
    }
    /// Since 0.12.188: whether this failure is an input its backend refused before it sent anything,
    /// because it does not perform it ([`ExecutionFailureContext::input_unsupported`]), and leaves no
    /// resource unconfirmed. As after a refused picture ([`Self::frame_refused_holding_nothing`]) the
    /// session goes on and nothing is closed (the session's worker and the host's close read this one
    /// test): the run that asked for it goes on with its own capture session.
    pub fn input_refused_holding_nothing(&self) -> bool {
        self.lifecycle.input_unsupported()
            && self.resource_quiescence != Some(ResourceQuiescence::Unconfirmed)
    }
    pub const fn resource_count(&self) -> u16 {
        self.resource_count
    }
    pub fn take_closed_sessions(&mut self) -> Vec<(InstanceId, ExecutionKernelError)> {
        std::mem::take(&mut self.closed_sessions)
    }
    pub(crate) fn with_closed_sessions(
        mut self,
        sessions: Vec<(InstanceId, ExecutionKernelError)>,
    ) -> Self {
        self.closed_sessions = sessions;
        self
    }

    pub const fn code(&self) -> Code {
        self.code
    }

    pub const fn secondary_code(&self) -> Option<Code> {
        self.secondary_code
    }

    pub const fn device_severity(&self) -> Option<DeviceErrorSeverity> {
        self.device_severity
    }

    pub fn diagnostic_detail(&self) -> Option<&DiagnosticDetailDraft> {
        self.lifecycle.diagnostic_detail()
    }

    pub fn cleanup_cause(&self) -> Option<&CleanupCauseDraft> {
        self.lifecycle.cleanup_cause()
    }

    pub const fn is_fatal(&self) -> bool {
        !matches!(self.device_severity, Some(DeviceErrorSeverity::Transient))
    }
}

const fn cleanup_severity(severity: DeviceErrorSeverity) -> CleanupCauseSeverity {
    match severity {
        DeviceErrorSeverity::Transient => CleanupCauseSeverity::Transient,
        DeviceErrorSeverity::Fatal => CleanupCauseSeverity::Fatal,
    }
}

pub(crate) const fn runtime_quiescence(quiescence: DeviceResourceQuiescence) -> ResourceQuiescence {
    match quiescence {
        DeviceResourceQuiescence::Confirmed => ResourceQuiescence::Confirmed,
        DeviceResourceQuiescence::Unconfirmed => ResourceQuiescence::Unconfirmed,
    }
}

const fn merge_quiescence(
    left: Option<ResourceQuiescence>,
    right: Option<ResourceQuiescence>,
) -> Option<ResourceQuiescence> {
    match (left, right) {
        (Some(ResourceQuiescence::Unconfirmed), _) | (_, Some(ResourceQuiescence::Unconfirmed)) => {
            Some(ResourceQuiescence::Unconfirmed)
        }
        (Some(ResourceQuiescence::Confirmed), _) | (_, Some(ResourceQuiescence::Confirmed)) => {
            Some(ResourceQuiescence::Confirmed)
        }
        (None, None) => None,
    }
}

const fn runtime_resource_kind(resource: DeviceResourceKind) -> RuntimeResourceKind {
    match resource {
        DeviceResourceKind::CaptureBackend => RuntimeResourceKind::CaptureBackend,
        DeviceResourceKind::InputBackend => RuntimeResourceKind::InputBackend,
        DeviceResourceKind::ProviderConnection => RuntimeResourceKind::ProviderConnection,
        DeviceResourceKind::VendorStdio => RuntimeResourceKind::VendorStdio,
        DeviceResourceKind::ExternalChild => RuntimeResourceKind::ExternalChild,
        DeviceResourceKind::InProcessWorker => RuntimeResourceKind::InProcessWorker,
        DeviceResourceKind::Library => RuntimeResourceKind::Library,
        DeviceResourceKind::FileDescriptor => RuntimeResourceKind::FileDescriptor,
        DeviceResourceKind::TemporaryPath => RuntimeResourceKind::TemporaryPath,
        DeviceResourceKind::PipeReader => RuntimeResourceKind::PipeReader,
        DeviceResourceKind::FactoryCandidate => RuntimeResourceKind::FactoryCandidate,
    }
}

const fn runtime_resource_phase(phase: DeviceResourceClosePhase) -> RuntimeResourceClosePhase {
    match phase {
        DeviceResourceClosePhase::Close => RuntimeResourceClosePhase::Close,
        DeviceResourceClosePhase::AcquisitionCleanup => {
            RuntimeResourceClosePhase::AcquisitionCleanup
        }
        DeviceResourceClosePhase::DisconnectSymbol => RuntimeResourceClosePhase::DisconnectSymbol,
        DeviceResourceClosePhase::DisconnectCall => RuntimeResourceClosePhase::DisconnectCall,
        DeviceResourceClosePhase::WorkerSend => RuntimeResourceClosePhase::WorkerSend,
        DeviceResourceClosePhase::WorkerReceive => RuntimeResourceClosePhase::WorkerReceive,
        DeviceResourceClosePhase::WorkerJoin => RuntimeResourceClosePhase::WorkerJoin,
        DeviceResourceClosePhase::InitialPoll => RuntimeResourceClosePhase::InitialPoll,
        DeviceResourceClosePhase::Kill => RuntimeResourceClosePhase::Kill,
        DeviceResourceClosePhase::ExitPoll => RuntimeResourceClosePhase::ExitPoll,
        DeviceResourceClosePhase::Deadline => RuntimeResourceClosePhase::Deadline,
        DeviceResourceClosePhase::RestoreFlush => RuntimeResourceClosePhase::RestoreFlush,
        DeviceResourceClosePhase::RestoreWin32 => RuntimeResourceClosePhase::RestoreWin32,
        DeviceResourceClosePhase::RestoreCrt => RuntimeResourceClosePhase::RestoreCrt,
        DeviceResourceClosePhase::SnapshotFlush => RuntimeResourceClosePhase::SnapshotFlush,
        DeviceResourceClosePhase::SnapshotRead => RuntimeResourceClosePhase::SnapshotRead,
        DeviceResourceClosePhase::FileDescriptorClose => {
            RuntimeResourceClosePhase::FileDescriptorClose
        }
        DeviceResourceClosePhase::Unlink => RuntimeResourceClosePhase::Unlink,
        DeviceResourceClosePhase::LibraryUnload => RuntimeResourceClosePhase::LibraryUnload,
    }
}

impl fmt::Debug for ExecutionKernelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExecutionKernelError")
            .field("code", &self.code.as_str())
            .field("secondary_code", &self.secondary_code.map(Code::as_str))
            .field("device_severity", &self.device_severity)
            .finish()
    }
}

impl fmt::Display for ExecutionKernelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.secondary_code {
            Some(secondary) => write!(
                formatter,
                "execution kernel error {} with cleanup error {secondary}",
                self.code
            ),
            None => write!(formatter, "execution kernel error {}", self.code),
        }
    }
}

impl Error for ExecutionKernelError {}

/// The device's own text, recorded as the failure's `foreign_other_error` link (ledger
/// revision 3). Beside a fixed diagnostic summary (Runtime text, which is no longer persisted)
/// it is the device's differing message; without a summary it is the message the diagnostic
/// detail used to carry. A message equal to the summary is Runtime text and is dropped.
fn device_native_detail(error: &DeviceError) -> Option<Box<LifecycleNativeDetail>> {
    let message = error.message();
    let device_text = match error.diagnostic_message() {
        Some(summary) => message != summary,
        None => error.diagnostic().is_some() && error.diagnostic_context().is_some(),
    };
    if !device_text {
        return None;
    }
    let declared = match error
        .diagnostic_context()
        .map(|context| context.declared_sensitivity())
    {
        Some(DeviceErrorSensitivity::Secret) => Sensitivity::Secret,
        _ => Sensitivity::Sensitive,
    };
    LifecycleNativeDetail::bounded(message)
        .map(|detail| Box::new(detail.with_declared_sensitivity(declared)))
}

/// Where the device failure arose; its text is the native detail ([`device_native_detail`]).
fn device_diagnostic_detail(error: &DeviceError) -> Option<Box<DiagnosticDetailDraft>> {
    let diagnostic = error.diagnostic()?;
    let context = error.diagnostic_context()?;
    Some(Box::new(DiagnosticDetailDraft::new(
        diagnostic.category().as_str(),
        diagnostic.stage(),
        context.backend(),
        context.operation().as_str(),
    )))
}

const fn merge_severity(
    left: Option<DeviceErrorSeverity>,
    right: Option<DeviceErrorSeverity>,
) -> Option<DeviceErrorSeverity> {
    match (left, right) {
        (Some(DeviceErrorSeverity::Fatal), _) | (_, Some(DeviceErrorSeverity::Fatal)) => {
            Some(DeviceErrorSeverity::Fatal)
        }
        (Some(DeviceErrorSeverity::Transient), _) | (_, Some(DeviceErrorSeverity::Transient)) => {
            Some(DeviceErrorSeverity::Transient)
        }
        (None, None) => None,
    }
}
