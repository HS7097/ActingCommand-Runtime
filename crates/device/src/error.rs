// SPDX-License-Identifier: AGPL-3.0-only

use crate::{AdbInputBoundsContext, NemuConfiguredAdbClass, NemuResolutionContext};
use actingcommand_contract::ResourceDispositionScope;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Location;
use std::error::Error;
use std::fmt;
use std::sync::{Arc, OnceLock};

pub type DeviceResult<T> = Result<T, DeviceError>;

/// Identity and the downstream ledger receipt travel with the original observation.
#[derive(Default, Debug)]
pub struct DeviceCloseOccurrence {
    recorded_event: OnceLock<Arc<dyn std::any::Any + Send + Sync>>,
}

impl DeviceCloseOccurrence {
    pub fn recorded_event<T: Send + Sync + 'static>(&self) -> Arc<OnceLock<T>> {
        Arc::clone(
            self.recorded_event
                .get_or_init(|| Arc::new(OnceLock::<T>::new())),
        )
        .downcast::<OnceLock<T>>()
        .expect("one ledger event type per device occurrence")
    }
}

impl PartialEq for DeviceCloseOccurrence {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}
impl Eq for DeviceCloseOccurrence {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceErrorSeverity {
    Transient,
    Fatal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceClosePhase {
    Reset,
    ChildStop,
    StderrReaderJoin,
    UnexpectedStderr,
}

/// Device-effect close requires the same ResourceClose step that admitted it.
///
/// ```compile_fail
/// fn close(backend: &mut dyn actingcommand_device::InputBackend) {
///     backend.close_once(actingcommand_device::DeviceCloseAuthority::FencedDeviceWrite);
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceCloseAuthority {
    LocalOnly,
    FencedDeviceWrite(Arc<actingcommand_contract::FencedWrite>),
}

impl DeviceCloseAuthority {
    pub fn resource_close_witness(&self) -> Option<&actingcommand_contract::FencedWrite> {
        match self {
            Self::FencedDeviceWrite(witness)
                if witness.purpose()
                    == actingcommand_contract::FencedWritePurpose::ResourceClose =>
            {
                Some(witness)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceResourceQuiescence {
    Confirmed,
    Unconfirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceResourceKind {
    CaptureBackend,
    InputBackend,
    ProviderConnection,
    VendorStdio,
    ExternalChild,
    InProcessWorker,
    Library,
    FileDescriptor,
    TemporaryPath,
    PipeReader,
    FactoryCandidate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceResourceClosePhase {
    Close,
    AcquisitionCleanup,
    DisconnectSymbol,
    DisconnectCall,
    WorkerSend,
    WorkerReceive,
    WorkerJoin,
    InitialPoll,
    Kill,
    ExitPoll,
    Deadline,
    RestoreFlush,
    RestoreWin32,
    RestoreCrt,
    SnapshotFlush,
    SnapshotRead,
    FileDescriptorClose,
    Unlink,
    LibraryUnload,
}

#[derive(Debug, Clone)]
pub struct DeviceResourceCloseOutcome {
    quiescence: DeviceResourceQuiescence,
    resource_count: u16,
    vendor_stdio: Vec<DeviceStdioObservation>,
    resource_contributions: Vec<ResourceContribution>,
}

impl PartialEq for DeviceResourceCloseOutcome {
    fn eq(&self, other: &Self) -> bool {
        self.quiescence == other.quiescence
            && self.resource_count == other.resource_count
            && self.vendor_stdio == other.vendor_stdio
    }
}
impl Eq for DeviceResourceCloseOutcome {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceStdioObservation {
    pub facts: Arc<crate::VendorStdioFacts>,
    pub occurrence: Arc<DeviceCloseOccurrence>,
}

fn merge_stdio_observations(
    target: &mut Vec<DeviceStdioObservation>,
    incoming: &[DeviceStdioObservation],
) {
    for observation in incoming {
        if !target
            .iter()
            .any(|current| Arc::ptr_eq(&current.occurrence, &observation.occurrence))
        {
            target.push(observation.clone());
        }
    }
}

impl DeviceResourceCloseOutcome {
    pub fn confirmed(resource_count: u16) -> Self {
        Self {
            quiescence: DeviceResourceQuiescence::Confirmed,
            resource_count,
            vendor_stdio: Vec::new(),
            resource_contributions: vec![ResourceContribution {
                occurrence: Arc::default(),
                quiescence: DeviceResourceQuiescence::Confirmed,
                resource_count,
                scope: None,
            }],
        }
    }

    pub const fn quiescence(&self) -> DeviceResourceQuiescence {
        self.quiescence
    }

    pub const fn resource_count(&self) -> u16 {
        self.resource_count
    }

    pub fn vendor_stdio(&self) -> &[DeviceStdioObservation] {
        &self.vendor_stdio
    }

    pub fn resource_contributions(
        &self,
    ) -> impl Iterator<
        Item = (
            &Arc<DeviceCloseOccurrence>,
            DeviceResourceQuiescence,
            u16,
            Option<ResourceDispositionScope>,
        ),
    > {
        self.resource_contributions.iter().map(|item| {
            (
                &item.occurrence,
                item.quiescence,
                item.resource_count,
                item.scope,
            )
        })
    }

    pub(crate) fn with_operation_resources(mut self) -> Self {
        for item in &mut self.resource_contributions {
            item.scope = Some(ResourceDispositionScope::OperationResources);
        }
        self
    }

    pub(crate) fn with_backend_resource_owner(
        mut self,
        owner: &Arc<DeviceCloseOccurrence>,
    ) -> Self {
        bind_backend_resource_contributions(&mut self.resource_contributions, owner);
        self
    }

    pub(crate) fn with_vendor_stdio(mut self, facts: Arc<crate::VendorStdioFacts>) -> Self {
        self.vendor_stdio.push(DeviceStdioObservation {
            facts,
            occurrence: Arc::new(DeviceCloseOccurrence::default()),
        });
        self
    }

    pub(crate) fn with_stdio_observations(
        mut self,
        observations: &[DeviceStdioObservation],
    ) -> Self {
        merge_stdio_observations(&mut self.vendor_stdio, observations);
        self
    }

    pub fn combine(mut self, other: Self) -> Self {
        merge_stdio_observations(&mut self.vendor_stdio, &other.vendor_stdio);
        for contribution in other.resource_contributions {
            merge_resource_contribution(&mut self.resource_contributions, contribution);
        }
        let resource_count = self
            .resource_contributions
            .iter()
            .fold(0_u16, |count, item| {
                count
                    .checked_add(item.resource_count)
                    .expect("device resource count overflow")
            });
        Self {
            quiescence: if matches!(
                (self.quiescence, other.quiescence),
                (
                    DeviceResourceQuiescence::Confirmed,
                    DeviceResourceQuiescence::Confirmed
                )
            ) {
                DeviceResourceQuiescence::Confirmed
            } else {
                DeviceResourceQuiescence::Unconfirmed
            },
            resource_count,
            vendor_stdio: self.vendor_stdio,
            resource_contributions: self.resource_contributions,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceResourceCloseCause {
    vendor_stdio: Option<Arc<crate::VendorStdioFacts>>,
    occurrence: Arc<DeviceCloseOccurrence>,
    resource: DeviceResourceKind,
    phase: DeviceResourceClosePhase,
    backend: &'static str,
    candidate_index: Option<u8>,
    native_instance: Option<i32>,
    severity: DeviceErrorSeverity,
    detail: String,
    detail_truncated: bool,
    last_detail: Option<String>,
    last_detail_truncated: bool,
    observation_count: u16,
    dropped_count: u16,
}

impl DeviceResourceCloseCause {
    pub fn vendor_stdio(&self) -> Option<&crate::VendorStdioFacts> {
        self.vendor_stdio.as_deref()
    }

    pub fn occurrence(&self) -> &Arc<DeviceCloseOccurrence> {
        &self.occurrence
    }

    pub fn last_detail(&self) -> Option<&str> {
        self.last_detail.as_deref()
    }

    pub const fn last_detail_truncated(&self) -> bool {
        self.last_detail_truncated
    }
    pub const fn resource(&self) -> DeviceResourceKind {
        self.resource
    }

    pub const fn phase(&self) -> DeviceResourceClosePhase {
        self.phase
    }

    pub const fn backend(&self) -> &'static str {
        self.backend
    }

    pub const fn candidate_index(&self) -> Option<u8> {
        self.candidate_index
    }

    pub const fn native_instance(&self) -> Option<i32> {
        self.native_instance
    }

    pub const fn severity(&self) -> DeviceErrorSeverity {
        self.severity
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    pub const fn detail_truncated(&self) -> bool {
        self.detail_truncated
    }

    pub const fn observation_count(&self) -> u16 {
        self.observation_count
    }

    pub const fn dropped_count(&self) -> u16 {
        self.dropped_count
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCloseCause {
    pub occurrence: Arc<DeviceCloseOccurrence>,
    pub phase: DeviceClosePhase,
    pub backend: &'static str,
    pub severity: DeviceErrorSeverity,
    pub detail: String,
    pub detail_truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceErrorCategory {
    BackendLaunch,
    Handshake,
    ChildExit,
    CommandWrite,
    CommandFlush,
    Protocol,
    Response,
    Native,
    FrameLayout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceErrorSensitivity {
    Public,
    Internal,
    Sensitive,
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceErrorDiagnosticMessage {
    AdbDeviceStateAfterConnectAttempt,
    AdbDeviceStateConnectFailed,
    AdbDeviceStateConnectDisabled,
    AdbShellInputDeviceStateUnavailable,
    AdbShellInputBoundsUnavailableOrInvalid,
    AdbShellInputRotationUnavailable,
    DeviceRegistryCaptureOpenFailed,
    DeviceRegistryInputOpenFailed,
    DeviceRegistryInputOperationFailed,
    MumuManagerDiscoveryFailed,
    NemuCaptureIdentityUncoordinated,
    NemuInstallationResolveFailed,
    NemuTargetResolveFailed,
    SegmentedSwipeCapabilityUnsupported,
}

impl DeviceErrorDiagnosticMessage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AdbDeviceStateAfterConnectAttempt => {
                "adb device state is unavailable after one connect attempt"
            }
            Self::AdbDeviceStateConnectFailed => "adb device state and one connect attempt failed",
            Self::AdbDeviceStateConnectDisabled => {
                "adb device state is unavailable and connect is disabled"
            }
            Self::AdbShellInputDeviceStateUnavailable => {
                "adb shell input device state is unavailable"
            }
            Self::AdbShellInputBoundsUnavailableOrInvalid => {
                "adb shell input bounds are unavailable or invalid"
            }
            Self::AdbShellInputRotationUnavailable => "adb shell input rotation is unavailable",
            Self::DeviceRegistryCaptureOpenFailed => "device registry capture open failed",
            Self::DeviceRegistryInputOpenFailed => "device registry input open failed",
            Self::DeviceRegistryInputOperationFailed => "device registry input operation failed",
            Self::MumuManagerDiscoveryFailed => "MuMuManager instance discovery failed",
            Self::NemuCaptureIdentityUncoordinated => "Nemu capture identity is not coordinated",
            Self::NemuInstallationResolveFailed => "MuMu installation resolution failed",
            Self::NemuTargetResolveFailed => "Nemu running target resolution failed",
            Self::SegmentedSwipeCapabilityUnsupported => {
                "selected input backend does not support segmented swipe"
            }
        }
    }
}

/// The `device_category` vocabulary (Workflow #378 A3): an outcome names a device failure's
/// category with this token, as `as_str` spells it.
impl actingcommand_contract::outcome::VocabularyToken for DeviceErrorCategory {
    const VOCABULARY: &'static str = "device_category";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

impl DeviceErrorCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BackendLaunch => "backend_launch",
            Self::Handshake => "handshake",
            Self::ChildExit => "child_exit",
            Self::CommandWrite => "command_write",
            Self::CommandFlush => "command_flush",
            Self::Protocol => "protocol",
            Self::Response => "response",
            Self::Native => "native",
            Self::FrameLayout => "frame_layout",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceErrorDiagnostic {
    category: DeviceErrorCategory,
    stage: Location,
}

impl DeviceErrorDiagnostic {
    pub const fn new(category: DeviceErrorCategory, stage: Location) -> Self {
        Self { category, stage }
    }

    pub const fn category(self) -> DeviceErrorCategory {
        self.category
    }

    pub const fn stage(self) -> Location {
        self.stage
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceErrorContext {
    backend: String,
    operation: Location,
    declared_sensitivity: DeviceErrorSensitivity,
}

impl DeviceErrorContext {
    pub fn backend(&self) -> &str {
        &self.backend
    }

    pub const fn operation(&self) -> Location {
        self.operation
    }

    pub const fn declared_sensitivity(&self) -> DeviceErrorSensitivity {
        self.declared_sensitivity
    }
}

/// #411 A50: why opening a capture backend failed, when the backend can tell. A backend that
/// cannot tell attaches none; the Runtime then reports the cause `other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureOpenCause {
    /// The display of the instance's application package does not exist: the application is
    /// not running (a Nemu display lookup by package answered no display). #402 HS-5a: since
    /// 0.12.40 no paired session reports it; one without its package's display takes the main
    /// display (`nemu_paired_display`).
    DisplayMissing,
    /// The connection to the emulator instance failed (a Nemu connect answered no handle).
    ConnectionFailed,
    /// #503: a paired open's CAP-IDX port check did not pass: its bounded `info -v <index>` read
    /// through `MuMuManager` failed, or it reported another port than the bound one.
    PortCheckFailed,
    /// #503: a paired open's `MuMuManager version` read failed or answered no version the Nemu
    /// input accepts.
    ManagerVersionFailed,
    /// #503: a paired open's `MuMuManager version` read did not end within its bound.
    ManagerVersionTimeout,
    /// #503: another vendor library call held the process's stdio redirect past its bound while a
    /// paired open's worker loaded the library, connected or probed the display
    /// (`vendor_stdio_redirect_busy`).
    VendorStdioBusy,
    /// #503: a paired open's worker answered a failure of its library load, its display lookup or
    /// its resolution probe.
    ProbeFailed,
    /// #503: a paired open's worker did not answer its library load, connection and resolution
    /// probe within its timeout.
    ProbeTimeout,
}

/// #411 A50: a capture open failure's cause with the application package and the emulator
/// instance index the backend used, each when it knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureOpenFailure {
    pub cause: CaptureOpenCause,
    pub application_id: Option<String>,
    pub instance_index: Option<i64>,
    /// #503: how long the step of a paired open that failed took, from its start to its failure
    /// ([`DeviceError::with_paired_open_step`]).
    pub elapsed: Option<std::time::Duration>,
    /// #503 NEMU-VER: which way the paired open's `MuMuManager version` read gave no version the
    /// Nemu input accepts, and after how many reads, when that step failed.
    pub manager_version: Option<ManagerVersionFailure>,
}

/// #503 NEMU-VER: which way a paired open's `MuMuManager version` read gave no version the Nemu
/// input accepts (the vocabulary `manager_version_problem`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagerVersionProblem {
    /// The read did not run: no single `MuMuManager.exe` under the installation's root, a path
    /// that is not Unicode, or a start, pipe or wait of the program that failed.
    LaunchFailed,
    /// The program exited with an error.
    ExitNonzero,
    /// Its output was not UTF-8 or was over 4096 bytes.
    OutputInvalid,
    /// Its output was not JSON.
    JsonInvalid,
    /// Its JSON held no `version` string of four dot-separated numbers.
    VersionMissing,
    /// The version is below the Runtime's floor (`MUMU_MANAGER_MINIMUM_VERSION`).
    BelowMinimum,
    /// The read did not end within its bound.
    Timeout,
}

impl ManagerVersionProblem {
    /// Whether another read may answer otherwise: every problem but a read past its bound and a
    /// version below the floor.
    pub const fn read_again(self) -> bool {
        !matches!(self, Self::Timeout | Self::BelowMinimum)
    }
}

/// #503 NEMU-VER: a `MuMuManager version` read of a paired open that gave no version the Nemu
/// input accepts: its problem, the exit code of a program that exited with an error when the
/// system gave one, and how many reads the open made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManagerVersionFailure {
    pub problem: ManagerVersionProblem,
    pub exit_code: Option<i32>,
    pub attempts: u32,
}

impl ManagerVersionFailure {
    /// One read's failure for `problem`.
    pub const fn once(problem: ManagerVersionProblem, exit_code: Option<i32>) -> Self {
        Self {
            problem,
            exit_code,
            attempts: 1,
        }
    }
}

/// #503: a step of a paired Nemu open before the session writes its own open report; the step
/// names a failure that named no cause of its own ([`DeviceError::with_paired_open_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairedOpenStep {
    /// The CAP-IDX port check of an instance bound off its index's base port.
    PortCheck,
    /// The `MuMuManager version` read the Nemu input requires.
    ManagerVersion,
    /// The worker's library load, connection, display lookup and resolution probe.
    Probe,
}

impl PairedOpenStep {
    /// The cause of `error`, this step's failure: a wait at the vendor stdio redirect past its
    /// bound in any step, the step's timeout where its own wait expired, its failure otherwise.
    fn cause_of(self, error: &DeviceError) -> CaptureOpenCause {
        match (self, error.wait_expired()) {
            (_, Some(DeviceWaitExpired::VendorStdioGate)) => CaptureOpenCause::VendorStdioBusy,
            (Self::PortCheck, _) => CaptureOpenCause::PortCheckFailed,
            (Self::ManagerVersion, Some(DeviceWaitExpired::Command)) => {
                CaptureOpenCause::ManagerVersionTimeout
            }
            (Self::ManagerVersion, _) => CaptureOpenCause::ManagerVersionFailed,
            (Self::Probe, Some(DeviceWaitExpired::WorkerReply)) => CaptureOpenCause::ProbeTimeout,
            (Self::Probe, _) => CaptureOpenCause::ProbeFailed,
        }
    }
}

/// #503: a bounded wait of the device layer that ended its operation without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceWaitExpired {
    /// A command-line program (adb, `MuMuManager`) did not end within its timeout.
    Command,
    /// Another vendor library call held the process's stdio redirect past the wait's bound
    /// (`vendor_stdio_redirect_busy`).
    VendorStdioGate,
    /// A Nemu IPC worker did not answer a request within its timeout.
    WorkerReply,
}

/// #402 HS-3 (design HS-M §4.1): why a paired Nemu open found no application index to open with,
/// when the configuration names none and the Runtime read the application's state from
/// `MuMuManager` (`control -v <index> app info -pkg <package>`) to resolve one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NemuAppIndexProblem {
    /// `MuMuManager` reports the package not installed on the instance.
    PackageNotInstalled,
    /// `MuMuManager` reports the package installed but not running. #402 HS-5b: since 0.12.40
    /// never reported; `stopped` resolves the index as `running` does.
    ApplicationNotRunning,
    /// The read gave no answer: no `MuMuManager` to read through, a failed or expired run, a
    /// non-zero exit or an error envelope.
    InfoUnavailable,
    /// The read answered something other than the documented document (not UTF-8, not JSON,
    /// over the output bound, or no known `state`).
    InfoMalformed,
}

#[derive(Clone)]
enum StoredDiagnosticMessage {
    Fixed(DeviceErrorDiagnosticMessage),
    NemuResolution(NemuResolutionContext, String),
    AdbInputBounds(AdbInputBoundsContext, String),
}

#[derive(Clone)]
pub struct DeviceError {
    evidence: Option<Box<StoredDeviceEvidence>>,
    occurrence: Arc<DeviceCloseOccurrence>,
    severity: DeviceErrorSeverity,
    message: String,
    diagnostic: Option<DeviceErrorDiagnostic>,
    context: Option<Box<DeviceErrorContext>>,
    diagnostic_message: Option<Box<StoredDiagnosticMessage>>,
    close_causes: Box<[DeviceCloseCause]>,
    resource_close_causes: Box<[DeviceResourceCloseCause]>,
    resource_quiescence: Option<DeviceResourceQuiescence>,
    resource_count: u16,
}

#[derive(Debug, Clone)]
struct ResourceContribution {
    occurrence: Arc<DeviceCloseOccurrence>,
    quiescence: DeviceResourceQuiescence,
    resource_count: u16,
    // None is resolved by the acquisition/close boundary. Explicit scope belongs
    // to this contribution, including mixed active/candidate cleanup results.
    scope: Option<ResourceDispositionScope>,
}

fn merge_resource_contribution(
    target: &mut Vec<ResourceContribution>,
    incoming: ResourceContribution,
) {
    if let Some(current) = target
        .iter_mut()
        .find(|current| Arc::ptr_eq(&current.occurrence, &incoming.occurrence))
    {
        if let (Some(current), Some(incoming)) = (current.scope, incoming.scope) {
            assert_eq!(
                current, incoming,
                "resource contribution ownership conflict"
            );
        }
        current.scope = current.scope.or(incoming.scope);
        current.resource_count = current.resource_count.max(incoming.resource_count);
        if incoming.quiescence == DeviceResourceQuiescence::Unconfirmed {
            current.quiescence = DeviceResourceQuiescence::Unconfirmed;
        }
    } else {
        target.push(incoming);
    }
}

fn bind_backend_resource_contributions(
    contributions: &mut Vec<ResourceContribution>,
    owner: &Arc<DeviceCloseOccurrence>,
) {
    let mut owned: Option<ResourceContribution> = None;
    contributions.retain(|item| {
        if item.scope == Some(ResourceDispositionScope::OperationResources) {
            return true;
        }
        if let Some(current) = &mut owned {
            current.resource_count = current
                .resource_count
                .checked_add(item.resource_count)
                .expect("device resource count overflow");
            if item.quiescence == DeviceResourceQuiescence::Unconfirmed {
                current.quiescence = DeviceResourceQuiescence::Unconfirmed;
            }
        } else {
            owned = Some(ResourceContribution {
                occurrence: Arc::clone(owner),
                quiescence: item.quiescence,
                resource_count: item.resource_count,
                scope: Some(ResourceDispositionScope::SessionBackends),
            });
        }
        false
    });
    if let Some(owned) = owned {
        contributions.push(owned);
    }
}

#[derive(Clone, Default)]
struct StoredDeviceEvidence {
    resource_contributions: Vec<ResourceContribution>,
    input_parameters: Option<actingcommand_contract::BackendInputParameterCheck>,
    frame_memory: Option<crate::FrameMemoryFailure>,
    capture_probe_check: Option<crate::backend_open::CaptureProbeCheck>,
    backend_open: Vec<crate::BackendOpenObservation>,
    vendor_stdio: Vec<DeviceStdioObservation>,
    command: Option<crate::AdbCommandEvidence>,
    recovery: Option<crate::AdbTargetRecovery>,
    /// #411 A50: why a capture open failed, when the backend could tell.
    capture_open: Option<CaptureOpenFailure>,
    /// #503: the bounded wait that expired without an answer and ended the operation.
    wait_expired: Option<DeviceWaitExpired>,
    /// #503 NEMU-VER: why a `MuMuManager version` read gave no version the Nemu input accepts.
    manager_version: Option<ManagerVersionFailure>,
    /// ISO-2b (#419 R1, ISO-M row E08): why the input's operation check stopped it.
    input_check_stop: Option<crate::InputCheckStop>,
    /// #402 HS-3: why a paired Nemu open found no application index.
    nemu_app_index_problem: Option<NemuAppIndexProblem>,
    /// Workflow #463 KB-1 fix round 1 (R2): the backend refused the input before it sent
    /// anything, because it does not perform it.
    input_unsupported: bool,
    /// Since 0.12.206: in what the screen read just before a press was not the one the press was
    /// for, when that refused it.
    input_screen_change: Option<crate::InputScreenChange>,
    /// Workflow #479 F-2: the registry refused the operation before anything was opened, because
    /// this build has no backend for it on the instance's device system (an iOS handset).
    device_system_unsupported: bool,
    /// Workflow #479 F-3a: why an iOS handset's capture through `acib` took no frame.
    ios_capture: Option<IosCaptureFailure>,
    /// Workflow #479 F-3a: the backend refused the picture it took as no frame, and stays open,
    /// holding nothing: the capture closes no session.
    frame_refused: Option<FrameRefusal>,
    /// Workflow #479 IOS-APP: why an iOS handset's application command through `acib` failed.
    ios_application: Option<IosApplicationFailure>,
    /// Workflow #479 IOS-RUN: why an iOS handset's input through `acib` failed or was refused.
    ios_input: Option<IosInputFailure>,
    /// Workflow #479 IOS-RUN fix round 2: why the `acib release` that followed a gesture whose
    /// press is not known to have ended failed, when it did.
    ios_input_release: Option<IosInputFailure>,
    /// Workflow #515 ACIPB-WIRE: why an Android handset's touch open, input or frame through
    /// ACIPB failed or was refused.
    acipb: Option<AcipbFailure>,
    /// The console's live view, S6: the code of a failure of the scrcpy stream.
    stream_capture: Option<crate::StreamCaptureCode>,
}

/// Where the protocol proved that the gesture never began. An open can
/// fail before a session exists; a re-open within a gesture is that gesture's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcipbNoPress {
    Opening,
    Gesture,
}

/// Workflow #515 ACIPB-WIRE (`contracts/device-binding.md`, "The ACIPB backends"): why an Android
/// handset's touch open, input or frame through ACIPB failed or was refused: the one cause
/// (`acipb_problem`, which also says the code it lands on), the handset's label
/// (`handset:<alias>`, never its serial; `device_label` of the code it lands on), and, for a frame
/// whose PNG picture is not of the size its header names, the two sizes. Never a text the phone
/// answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcipbFailure {
    pub problem: crate::AcipbProblem,
    pub device_label: String,
    pub sizes: Option<AcipbFrameSizes>,
    /// An explicit refusal at open or a control gesture whose position in the
    /// protocol proves that no press happened. The cause alone cannot say so.
    pub no_press: Option<AcipbNoPress>,
}

impl AcipbFailure {
    /// The cause `problem` of the handset labelled `device_label` alone.
    pub fn of(problem: crate::AcipbProblem, device_label: impl Into<String>) -> Self {
        Self {
            problem,
            device_label: device_label.into(),
            sizes: None,
            no_press: None,
        }
    }

    pub fn with_open_refusal(mut self) -> Self {
        self.no_press = Some(AcipbNoPress::Opening);
        self
    }

    pub fn with_pressed_nothing(mut self) -> Self {
        self.no_press = Some(AcipbNoPress::Gesture);
        self
    }
}

/// Workflow #515 ACIPB-WIRE: the size an ACIPB frame's header names and the size of its PNG
/// picture, when the two differ (`capture_frame_invalid`, values `frame_width`, `frame_height`,
/// `picture_width`, `picture_height`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcipbFrameSizes {
    pub header_width: u32,
    pub header_height: u32,
    pub picture_width: u32,
    pub picture_height: u32,
}

/// Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The input"): why an iOS
/// handset's input through `acib` failed or was refused: the one cause (`ios_input_problem`), and
/// `acib`'s own word of the device or the tunnel where it answered one. Never `acib`'s error text,
/// its standard error or a session number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IosInputFailure {
    pub problem: crate::IosInputProblem,
    pub acib_problem: Option<crate::AcibProblem>,
    /// Workflow #437 GROUP-PROBE: of a failed `acib hid-probe` that answered its parts, the first
    /// part that was not answered, in `acib`'s words ([`AcibProbePart`]); `None` otherwise.
    pub acib_probe_part: Option<AcibProbePart>,
}

impl IosInputFailure {
    /// The cause `problem` alone, with no word of `acib`'s.
    pub const fn of(problem: crate::IosInputProblem) -> Self {
        Self {
            problem,
            acib_problem: None,
            acib_probe_part: None,
        }
    }
}

/// Workflow #437 GROUP-PROBE (`contracts/device-binding.md`, "An iOS handset", "The preparation";
/// the coordinator's rulings of 12-05): the first of the three parts of `acib hid-probe`'s line
/// (`media_support`, `stream_status`, `hid_surfaces`, in the order `acib` asks them) that was not
/// answered, in `acib`'s own words (`apps/acib/README.md`, "Touching the screen"): the part, how it
/// ended (`outcome`: `service_not_listed`, `service_unreachable`, `handshake_failed`, `failed`,
/// `no_answer` or `not_asked`) and the kind of its error where `acib` gave one (`error_kind`:
/// `device_refused`, `answer_unreadable`, `connection_failed`, `xpc_failed` or `other`). Only
/// words `acib` answers are kept; never its error text. A diagnosis only: the probe's cause is
/// what it was without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcibProbePart {
    pub part: &'static str,
    pub outcome: &'static str,
    pub error_kind: Option<&'static str>,
}

impl AcibProbePart {
    /// The part and its words as one token: `<part>:<outcome>`, or
    /// `<part>:<outcome>:<error_kind>` when `acib` gave the kind.
    pub fn token(&self) -> String {
        match self.error_kind {
            Some(error_kind) => format!("{}:{}:{error_kind}", self.part, self.outcome),
            None => format!("{}:{}", self.part, self.outcome),
        }
    }
}

/// Workflow #479 IOS-APP (`contracts/device-binding.md`, "An iOS handset", "The application
/// commands"): why an iOS handset's application command through `acib` failed: the one cause
/// (`ios_application_problem`), and `acib`'s own word of the device, the tunnel or a service inside
/// it and its stage where it answered them. Never `acib`'s error text, its standard error or a
/// session number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IosApplicationFailure {
    pub problem: crate::IosApplicationProblem,
    pub acib_problem: Option<crate::AcibProblem>,
    pub acib_stage: Option<crate::AcibApplicationStage>,
}

impl IosApplicationFailure {
    /// The cause `problem` alone, with no word of `acib`'s.
    pub const fn of(problem: crate::IosApplicationProblem) -> Self {
        Self {
            problem,
            acib_problem: None,
            acib_stage: None,
        }
    }
}

/// Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): why an iOS handset's
/// capture through `acib` took no frame: the one cause (`ios_capture_problem`), and `acib`'s own
/// word and stage where it answered them. Never `acib`'s error text, its standard error or a
/// session number. Workflow #503 IOS-SHOT-RETRY: how many `acib screenshot` children the capture
/// asked (`attempts`), when it asked more than one; `None` after one ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IosCaptureFailure {
    pub problem: crate::IosCaptureProblem,
    pub acib_problem: Option<crate::AcibProblem>,
    pub acib_stage: Option<crate::AcibStage>,
    pub attempts: Option<u32>,
}

impl IosCaptureFailure {
    /// The cause `problem` alone, with no word of `acib`'s, after one ask.
    pub const fn of(problem: crate::IosCaptureProblem) -> Self {
        Self {
            problem,
            acib_problem: None,
            acib_stage: None,
            attempts: None,
        }
    }
}

/// Workflow #479 F-3a: why a backend refused the picture it took as no frame, keeping itself open
/// for the next capture (the coordinator's ruling 3 on #479 F-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameRefusal {
    /// Every byte of the converted picture is zero (`capture_frame_all_black`).
    AllBlack,
}

impl DeviceError {
    /// The console's live view, S6: this error as a failure of the scrcpy stream, whose code is
    /// `code`; its message, which starts with the code's spelling, is as it was.
    pub(crate) fn with_stream_capture_code(mut self, code: crate::StreamCaptureCode) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .stream_capture = Some(code);
        self
    }

    /// The console's live view, S6: the code of the scrcpy stream's failure, when this error is
    /// one ([`Self::with_stream_capture_code`]).
    pub(crate) fn stream_capture_code(&self) -> Option<crate::StreamCaptureCode> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.stream_capture)
    }

    /// Workflow #479 F-3a: this error as an iOS handset's capture through `acib` that took no
    /// frame, for `failure`.
    pub fn with_ios_capture_failure(mut self, failure: IosCaptureFailure) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .ios_capture = Some(failure);
        self
    }

    /// Workflow #479 F-3a: why the iOS handset's capture this error ended took no frame, when it
    /// was one ([`Self::with_ios_capture_failure`]).
    pub fn ios_capture_failure(&self) -> Option<IosCaptureFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.ios_capture)
    }

    /// Workflow #479 IOS-APP: this error as an iOS handset's application command through `acib`
    /// that failed, for `failure`.
    pub fn with_ios_application_failure(mut self, failure: IosApplicationFailure) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .ios_application = Some(failure);
        self
    }

    /// Workflow #479 IOS-APP: why the iOS handset's application command this error ended failed,
    /// when it was one ([`Self::with_ios_application_failure`]).
    pub fn ios_application_failure(&self) -> Option<IosApplicationFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.ios_application)
    }

    /// Workflow #479 IOS-RUN: this error as an iOS handset's input through `acib` that failed or
    /// was refused, for `failure`.
    pub fn with_ios_input_failure(mut self, failure: IosInputFailure) -> Self {
        self.evidence.get_or_insert_with(Default::default).ios_input = Some(failure);
        self
    }

    /// Workflow #479 IOS-RUN: why the iOS handset's input this error ended failed, when it was one
    /// ([`Self::with_ios_input_failure`]).
    pub fn ios_input_failure(&self) -> Option<IosInputFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.ios_input)
    }

    /// Workflow #479 IOS-RUN fix round 2: this error, an iOS handset's gesture whose press is not
    /// known to have ended, with the failure of the `acib release` that followed it (`failure`),
    /// which changes nothing of the gesture's own.
    pub fn with_ios_input_release_failure(mut self, failure: IosInputFailure) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .ios_input_release = Some(failure);
        self
    }

    /// Workflow #479 IOS-RUN fix round 2: why the `acib release` that followed the gesture this
    /// error ended failed, when it did ([`Self::with_ios_input_release_failure`]).
    pub fn ios_input_release_failure(&self) -> Option<IosInputFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.ios_input_release)
    }

    /// Workflow #515 ACIPB-WIRE: this error as an Android handset's touch open, input or frame
    /// through ACIPB that failed or was refused, for `failure`.
    pub fn with_acipb_failure(mut self, failure: AcipbFailure) -> Self {
        self.evidence.get_or_insert_with(Default::default).acipb = Some(failure);
        self
    }

    /// Workflow #515 ACIPB-WIRE: why the ACIPB touch open, input or frame this error ended failed,
    /// when it was one ([`Self::with_acipb_failure`]).
    pub fn acipb_failure(&self) -> Option<&AcipbFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.acipb.as_ref())
    }

    /// Workflow #479 F-3a: this error as a picture its backend refused as no frame (`refusal`),
    /// the backend open and holding nothing, so nothing is to close.
    pub fn with_frame_refused(mut self, refusal: FrameRefusal) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .frame_refused = Some(refusal);
        self
    }

    /// Workflow #479 F-3a: why the backend refused its picture as no frame, when it did
    /// ([`Self::with_frame_refused`]).
    pub fn frame_refused(&self) -> Option<FrameRefusal> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.frame_refused)
    }

    /// Workflow #479 F-2: this error as the refusal of a capture, input or application operation
    /// on a handset of a device system this build has no backend for, made before anything was
    /// opened or run.
    pub fn with_device_system_unsupported(mut self) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .device_system_unsupported = true;
        self
    }

    /// Workflow #479 F-2: whether this error is such a refusal
    /// ([`Self::with_device_system_unsupported`]).
    pub fn device_system_unsupported(&self) -> bool {
        self.evidence
            .as_deref()
            .is_some_and(|evidence| evidence.device_system_unsupported)
    }

    /// Workflow #463 KB-1 fix round 1 (the coordinator's ruling R2 of 11-16): this error as the
    /// refusal of an input its backend does not perform, made before anything was sent (the Nemu
    /// input's of a key or a text it does not send). Not a device failure: the
    /// Runtime answers it as the input capability's denial, nothing performed.
    pub fn with_input_unsupported(mut self) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .input_unsupported = true;
        self
    }

    /// Workflow #463 KB-1 fix round 1 (R2): whether the backend refused the input before it sent
    /// anything, because it does not perform it ([`Self::with_input_unsupported`]).
    pub fn input_unsupported(&self) -> bool {
        self.evidence
            .as_deref()
            .is_some_and(|evidence| evidence.input_unsupported)
    }

    /// Since 0.12.206: this error as the refusal of a press on a named screen
    /// ([`crate::InputBackend::press_on_screen`]) because the screen read just before it is another
    /// one (`change`). Nothing was pressed and the backend stays open, so it is refused as an input
    /// the backend does not perform is ([`Self::with_input_unsupported`]): the session and its
    /// lease go on.
    pub fn with_input_screen_change(mut self, change: crate::InputScreenChange) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .input_screen_change = Some(change);
        self.with_input_unsupported()
    }

    /// Since 0.12.206: in what the screen was not the one the press this error refused was for,
    /// when that refused it ([`Self::with_input_screen_change`]).
    pub fn input_screen_change(&self) -> Option<crate::InputScreenChange> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.input_screen_change)
    }

    /// ISO-2b (#419 R1, ISO-M row E08): an input that its operation check
    /// ([`crate::InputOperationCheck`]) stopped because the work that admitted it ended
    /// (`stop`), not because the device failed. The input cannot go on, so the error is fatal to
    /// its operation; it names the stop, so the owner of that work ends it with its own code.
    pub fn input_check_stopped(stop: crate::InputCheckStop, message: impl Into<String>) -> Self {
        let mut error = Self::fatal(message);
        error
            .evidence
            .get_or_insert_with(Default::default)
            .input_check_stop = Some(stop);
        error
    }

    /// ISO-2b (#419 R1, ISO-M row E08): why the input's operation check stopped it, when it did.
    pub fn input_check_stop(&self) -> Option<crate::InputCheckStop> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.input_check_stop)
    }

    /// #411 A50: this error with the cause of the capture open it ended.
    pub fn with_capture_open_failure(mut self, failure: CaptureOpenFailure) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .capture_open = Some(failure);
        self
    }

    /// #411 A50: the cause of the capture open this error ended, when the backend could tell.
    pub fn capture_open_failure(&self) -> Option<&CaptureOpenFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.capture_open.as_ref())
    }

    /// #503: this error as the failure of the paired open's step `step`, which took `elapsed`. A
    /// cause the backend named already is kept, given `elapsed` when it has no time yet; otherwise
    /// the step names it ([`PairedOpenStep`]), with the application package and the emulator
    /// instance index when they are known.
    pub fn with_paired_open_step(
        self,
        step: PairedOpenStep,
        elapsed: std::time::Duration,
        application_id: Option<String>,
        instance_index: Option<i64>,
    ) -> Self {
        let failure = match self.capture_open_failure() {
            Some(named) => CaptureOpenFailure {
                elapsed: named.elapsed.or(Some(elapsed)),
                ..named.clone()
            },
            None => CaptureOpenFailure {
                cause: step.cause_of(&self),
                application_id,
                instance_index,
                elapsed: Some(elapsed),
                manager_version: self.manager_version_failure(),
            },
        };
        self.with_capture_open_failure(failure)
    }

    /// #503 NEMU-VER: this error as a `MuMuManager version` read that gave no version the Nemu
    /// input accepts, for `failure`.
    pub fn with_manager_version_failure(mut self, failure: ManagerVersionFailure) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .manager_version = Some(failure);
        self
    }

    /// #503 NEMU-VER: why the `MuMuManager version` read this error ended gave no version the
    /// Nemu input accepts, when it was one ([`Self::with_manager_version_failure`]).
    pub fn manager_version_failure(&self) -> Option<ManagerVersionFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.manager_version)
    }

    /// #503: this error as one that the bounded wait `wait` ended without an answer.
    pub fn with_wait_expired(mut self, wait: DeviceWaitExpired) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .wait_expired = Some(wait);
        self
    }

    /// #503: the bounded wait that ended this error without an answer, when one did
    /// ([`Self::with_wait_expired`]).
    pub fn wait_expired(&self) -> Option<DeviceWaitExpired> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.wait_expired)
    }

    /// #402 HS-3: this error as the refusal of a paired Nemu open that found no application
    /// index, for `problem`.
    pub fn with_nemu_app_index_problem(mut self, problem: NemuAppIndexProblem) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .nemu_app_index_problem = Some(problem);
        self
    }

    /// #402 HS-3: why the paired Nemu open this error refused found no application index.
    pub fn nemu_app_index_problem(&self) -> Option<NemuAppIndexProblem> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.nemu_app_index_problem)
    }

    pub(crate) fn with_input_parameters(
        mut self,
        check: actingcommand_contract::BackendInputParameterCheck,
    ) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .input_parameters = Some(check);
        self
    }

    pub(crate) fn input_parameters(
        &self,
    ) -> Option<&actingcommand_contract::BackendInputParameterCheck> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.input_parameters.as_ref())
    }

    pub(crate) fn input_parameter_failure(self) -> Self {
        self.with_input_parameters(actingcommand_contract::BackendInputParameterCheck::failed())
    }

    /// A shared ADB prerequisite is not the touch protocol's handshake check.
    pub(crate) fn without_input_parameters(mut self) -> Self {
        if let Some(evidence) = &mut self.evidence {
            evidence.input_parameters = None;
        }
        self
    }
    pub(crate) fn with_capture_probe_check(
        mut self,
        check: crate::backend_open::CaptureProbeCheck,
    ) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .capture_probe_check = Some(check);
        self
    }

    pub(crate) fn capture_probe_check(&self) -> Option<crate::backend_open::CaptureProbeCheck> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.capture_probe_check)
    }

    pub fn frame_memory(failure: crate::FrameMemoryFailure) -> Self {
        let mut error = match failure {
            crate::FrameMemoryFailure::Capacity => {
                Self::transient(SharedCode::FrameWorkspaceUnavailable.as_str())
            }
            crate::FrameMemoryFailure::Owner => {
                Self::fatal(SharedCode::FrameMemoryOwnerMissingOrMismatched.as_str())
            }
            crate::FrameMemoryFailure::Accounting => {
                Self::fatal(SharedCode::FrameMemoryAccountingInvalid.as_str())
            }
            crate::FrameMemoryFailure::BudgetSource => {
                Self::fatal(SharedCode::FrameMemoryBudgetSourceFailed.as_str())
            }
        };
        error
            .evidence
            .get_or_insert_with(Default::default)
            .frame_memory = Some(failure);
        error
    }

    pub fn frame_memory_failure(&self) -> Option<crate::FrameMemoryFailure> {
        self.evidence
            .as_deref()
            .and_then(|evidence| evidence.frame_memory)
    }

    pub fn with_frame_memory_failure(mut self, failure: crate::FrameMemoryFailure) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .frame_memory = Some(failure);
        self
    }
    pub(crate) fn with_backend_open_configuration(
        mut self,
        report: &actingcommand_contract::BackendOpenReport,
    ) -> Self {
        if let Some(evidence) = &mut self.evidence {
            for observation in &mut evidence.backend_open {
                if observation.report.entry == report.entry {
                    observation.report.serial_configured = observation
                        .report
                        .serial_configured
                        .or(report.serial_configured);
                    observation.report.installation_source = observation
                        .report
                        .installation_source
                        .or(report.installation_source);
                }
            }
        }
        self
    }

    pub fn backend_open_observations(&self) -> &[crate::BackendOpenObservation] {
        self.evidence
            .as_deref()
            .map_or(&[], |value| value.backend_open.as_slice())
    }

    /// Transfer the same occurrences into the enclosing command's ordered result.
    pub fn take_backend_open_observations(&mut self) -> Vec<crate::BackendOpenObservation> {
        self.evidence.as_mut().map_or_else(Vec::new, |evidence| {
            std::mem::take(&mut evidence.backend_open)
        })
    }

    pub fn with_backend_open_observation(
        mut self,
        observation: crate::BackendOpenObservation,
    ) -> Self {
        self.evidence
            .get_or_insert_with(Default::default)
            .backend_open
            .push(observation);
        self
    }

    pub fn adb_command(&self) -> Option<&crate::AdbCommandEvidence> {
        self.evidence
            .as_deref()
            .and_then(|value| value.command.as_ref())
    }
    pub(crate) fn with_adb_command(mut self, evidence: crate::AdbCommandEvidence) -> Self {
        self.evidence.get_or_insert_with(Default::default).command = Some(evidence);
        self
    }
    pub fn adb_recovery(&self) -> Option<&crate::AdbTargetRecovery> {
        self.evidence
            .as_deref()
            .and_then(|value| value.recovery.as_ref())
    }
    pub fn with_adb_recovery(mut self, report: crate::AdbTargetRecovery) -> Self {
        self.evidence.get_or_insert_with(Default::default).recovery = Some(report);
        self
    }

    pub fn transient(message: impl Into<String>) -> Self {
        Self {
            evidence: None,
            occurrence: Arc::new(DeviceCloseOccurrence::default()),
            severity: DeviceErrorSeverity::Transient,
            message: crate::device_serial::redact_owned(message.into()),
            diagnostic: None,
            context: None,
            diagnostic_message: None,
            close_causes: Box::default(),
            resource_close_causes: Box::default(),
            resource_quiescence: None,
            resource_count: 0,
        }
    }

    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            evidence: None,
            occurrence: Arc::new(DeviceCloseOccurrence::default()),
            severity: DeviceErrorSeverity::Fatal,
            message: crate::device_serial::redact_owned(message.into()),
            diagnostic: None,
            context: None,
            diagnostic_message: None,
            close_causes: Box::default(),
            resource_close_causes: Box::default(),
            resource_quiescence: None,
            resource_count: 0,
        }
    }

    pub fn with_severity(severity: DeviceErrorSeverity, message: impl Into<String>) -> Self {
        Self {
            evidence: None,
            occurrence: Arc::new(DeviceCloseOccurrence::default()),
            severity,
            message: crate::device_serial::redact_owned(message.into()),
            diagnostic: None,
            context: None,
            diagnostic_message: None,
            close_causes: Box::default(),
            resource_close_causes: Box::default(),
            resource_quiescence: None,
            resource_count: 0,
        }
    }

    pub fn with_diagnostic(
        mut self,
        category: DeviceErrorCategory,
        stage: impl Into<Location>,
    ) -> Self {
        self.diagnostic = Some(DeviceErrorDiagnostic::new(category, stage.into()));
        self
    }

    pub fn close_causes(&self) -> &[DeviceCloseCause] {
        &self.close_causes
    }

    pub fn resource_close_causes(&self) -> &[DeviceResourceCloseCause] {
        &self.resource_close_causes
    }

    pub const fn resource_quiescence(&self) -> Option<DeviceResourceQuiescence> {
        self.resource_quiescence
    }

    pub const fn resource_count(&self) -> u16 {
        self.resource_count
    }

    pub fn resource_contributions(
        &self,
    ) -> impl Iterator<
        Item = (
            &Arc<DeviceCloseOccurrence>,
            DeviceResourceQuiescence,
            u16,
            Option<ResourceDispositionScope>,
        ),
    > {
        self.evidence
            .iter()
            .flat_map(|evidence| &evidence.resource_contributions)
            .map(|contribution| {
                (
                    &contribution.occurrence,
                    contribution.quiescence,
                    contribution.resource_count,
                    contribution.scope,
                )
            })
    }

    /// An installed backend reports its own retained resources, rather than a command's
    /// temporary resources. Acquisition callers still classify these as operation resources.
    pub(crate) fn with_backend_resources(mut self) -> Self {
        if let Some(evidence) = &mut self.evidence {
            for item in &mut evidence.resource_contributions {
                item.scope
                    .get_or_insert(ResourceDispositionScope::SessionBackends);
            }
        }
        self
    }

    pub(crate) fn with_operation_resources(mut self) -> Self {
        if let Some(evidence) = &mut self.evidence {
            for item in &mut evidence.resource_contributions {
                item.scope = Some(ResourceDispositionScope::OperationResources);
            }
        }
        self
    }

    pub(crate) fn with_backend_resource_owner(
        mut self,
        owner: &Arc<DeviceCloseOccurrence>,
    ) -> Self {
        if let Some(evidence) = &mut self.evidence {
            bind_backend_resource_contributions(&mut evidence.resource_contributions, owner);
        }
        self
    }

    fn add_resource_contribution(&mut self, incoming: ResourceContribution) {
        let evidence = self.evidence.get_or_insert_with(Default::default);
        merge_resource_contribution(&mut evidence.resource_contributions, incoming);
        self.resource_count = evidence
            .resource_contributions
            .iter()
            .fold(0_u16, |count, item| {
                count
                    .checked_add(item.resource_count)
                    .expect("device resource count overflow")
            });
        self.resource_quiescence = Some(
            if evidence
                .resource_contributions
                .iter()
                .any(|item| item.quiescence == DeviceResourceQuiescence::Unconfirmed)
            {
                DeviceResourceQuiescence::Unconfirmed
            } else {
                DeviceResourceQuiescence::Confirmed
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_resource_close_cause(
        mut self,
        resource: DeviceResourceKind,
        phase: DeviceResourceClosePhase,
        backend: &'static str,
        candidate_index: Option<u8>,
        native_instance: Option<i32>,
        quiescence: DeviceResourceQuiescence,
        resource_count: u16,
    ) -> Self {
        let mut end = self.message.len().min(1024);
        while !self.message.is_char_boundary(end) {
            end -= 1;
        }
        let cause = DeviceResourceCloseCause {
            vendor_stdio: None,
            occurrence: Arc::new(DeviceCloseOccurrence::default()),
            resource,
            phase,
            backend,
            candidate_index,
            native_instance,
            severity: self.severity,
            detail: self.message[..end].to_owned(),
            detail_truncated: end < self.message.len(),
            last_detail: None,
            last_detail_truncated: false,
            observation_count: 1,
            dropped_count: 0,
        };
        self.add_resource_contribution(ResourceContribution {
            occurrence: Arc::clone(&cause.occurrence),
            quiescence,
            resource_count,
            scope: None,
        });
        let mut causes = self.resource_close_causes.into_vec();
        merge_resource_cause(&mut causes, cause);
        self.resource_close_causes = causes.into_boxed_slice();
        self
    }

    pub fn with_resource_quiescence(
        self,
        quiescence: DeviceResourceQuiescence,
        resource_count: u16,
    ) -> Self {
        let count = self.resource_count.max(resource_count);
        self.with_resource_summary(quiescence, count)
    }

    pub fn with_resource_summary(
        mut self,
        quiescence: DeviceResourceQuiescence,
        resource_count: u16,
    ) -> Self {
        self.resource_quiescence = Some(quiescence);
        self.resource_count = resource_count;
        self.evidence
            .get_or_insert_with(Default::default)
            .resource_contributions = vec![ResourceContribution {
            occurrence: Arc::clone(&self.occurrence),
            quiescence,
            resource_count,
            scope: None,
        }];
        self
    }

    pub fn with_resource_candidate_index(mut self, candidate_index: u8) -> Self {
        for cause in &mut self.resource_close_causes {
            if cause.candidate_index.is_none() {
                cause.candidate_index = Some(candidate_index);
            }
        }
        self
    }

    /// Attach owner observations without changing any close occurrence or outcome.
    pub fn with_vendor_stdio_facts(mut self, facts: Arc<crate::VendorStdioFacts>) -> Self {
        if self.resource_close_causes.is_empty() {
            let evidence = self.evidence.get_or_insert_with(Default::default);
            if let Some(observation) = evidence
                .vendor_stdio
                .iter_mut()
                .find(|observation| Arc::ptr_eq(&observation.occurrence, &self.occurrence))
            {
                observation.facts = Arc::clone(&facts);
            } else {
                evidence.vendor_stdio.push(DeviceStdioObservation {
                    facts: Arc::clone(&facts),
                    occurrence: Arc::clone(&self.occurrence),
                });
            }
        }
        for cause in &mut self.resource_close_causes {
            if cause.backend == "nemu_vendor_stdio" {
                cause.vendor_stdio = Some(Arc::clone(&facts));
            }
        }
        self
    }

    pub fn vendor_stdio(&self) -> &[DeviceStdioObservation] {
        self.evidence
            .as_deref()
            .map_or(&[], |evidence| evidence.vendor_stdio.as_slice())
    }

    pub fn with_stdio_observations(mut self, observations: &[DeviceStdioObservation]) -> Self {
        if !observations.is_empty() {
            merge_stdio_observations(
                &mut self
                    .evidence
                    .get_or_insert_with(Default::default)
                    .vendor_stdio,
                observations,
            );
        }
        self
    }

    pub fn merge_resource_cleanup(mut self, cleanup: Self) -> Self {
        self = self.with_stdio_observations(cleanup.vendor_stdio());
        if let Some(evidence) = cleanup.evidence {
            let StoredDeviceEvidence {
                resource_contributions,
                ..
            } = *evidence;
            for contribution in resource_contributions {
                self.add_resource_contribution(contribution);
            }
        }
        let mut causes = self.resource_close_causes.into_vec();
        for cause in cleanup.resource_close_causes {
            merge_resource_cause(&mut causes, cause);
        }
        self.resource_close_causes = causes.into_boxed_slice();
        self.resource_quiescence = match (self.resource_quiescence, cleanup.resource_quiescence) {
            (Some(DeviceResourceQuiescence::Unconfirmed), _)
            | (_, Some(DeviceResourceQuiescence::Unconfirmed)) => {
                Some(DeviceResourceQuiescence::Unconfirmed)
            }
            (Some(DeviceResourceQuiescence::Confirmed), _)
            | (_, Some(DeviceResourceQuiescence::Confirmed)) => {
                Some(DeviceResourceQuiescence::Confirmed)
            }
            (None, None) => None,
        };
        if matches!(cleanup.severity, DeviceErrorSeverity::Fatal) {
            self.severity = DeviceErrorSeverity::Fatal;
        }
        self
    }

    pub(crate) fn with_close_outcome(mut self, outcome: &DeviceResourceCloseOutcome) -> Self {
        self = self.with_stdio_observations(outcome.vendor_stdio());
        for contribution in &outcome.resource_contributions {
            self.add_resource_contribution(contribution.clone());
        }
        self
    }

    /// Fold repeated observations at the producing operation, before cloning its cause.
    pub(crate) fn fold_resource_observation(&mut self, incoming: Self) -> DeviceResult<()> {
        let current = self
            .resource_close_causes
            .first_mut()
            .expect("resource observation has a cause");
        let next = incoming
            .resource_close_causes
            .first()
            .expect("resource observation has a cause");
        current.observation_count = current.observation_count.checked_add(1).ok_or_else(|| {
            DeviceError::fatal("child close observation capacity exceeded")
                .with_resource_quiescence(DeviceResourceQuiescence::Unconfirmed, 1)
        })?;
        current.last_detail = Some(next.detail.clone());
        current.last_detail_truncated = next.detail_truncated;
        current.dropped_count = current.observation_count.saturating_sub(2);
        Ok(())
    }

    pub fn aggregate_close(backend: &'static str, phases: [Option<Self>; 4]) -> DeviceResult<()> {
        let mut messages = Vec::new();
        let mut causes = Vec::new();
        let mut resource_causes = Vec::new();
        let mut quiescence = DeviceResourceQuiescence::Confirmed;
        for (phase, error) in [
            DeviceClosePhase::Reset,
            DeviceClosePhase::ChildStop,
            DeviceClosePhase::StderrReaderJoin,
            DeviceClosePhase::UnexpectedStderr,
        ]
        .into_iter()
        .zip(phases)
        {
            if let Some(error) = error {
                let disposition = error.resource_quiescence.unwrap_or(match phase {
                    DeviceClosePhase::UnexpectedStderr => DeviceResourceQuiescence::Confirmed,
                    _ => DeviceResourceQuiescence::Unconfirmed,
                });
                if disposition == DeviceResourceQuiescence::Unconfirmed {
                    quiescence = DeviceResourceQuiescence::Unconfirmed;
                }
                for cause in error.resource_close_causes.iter().cloned() {
                    merge_resource_cause(&mut resource_causes, cause);
                }
                messages.push(error.to_string());
                let mut end = error.message.len().min(1024);
                while !error.message.is_char_boundary(end) {
                    end -= 1;
                }
                causes.push(DeviceCloseCause {
                    occurrence: Arc::clone(&error.occurrence),
                    phase,
                    backend,
                    severity: error.severity,
                    detail: error.message[..end].to_owned(),
                    detail_truncated: end < error.message.len(),
                });
            }
        }
        if causes.is_empty() {
            return Ok(());
        }
        let mut error = Self::fatal(messages.join("; "));
        error.close_causes = causes.into_boxed_slice();
        error.resource_close_causes = resource_causes.into_boxed_slice();
        Err(error.with_resource_summary(quiescence, 1))
    }

    pub fn with_diagnostic_if_absent(
        mut self,
        category: DeviceErrorCategory,
        stage: impl Into<Location>,
    ) -> Self {
        if self.diagnostic.is_none() {
            self.diagnostic = Some(DeviceErrorDiagnostic::new(category, stage.into()));
        }
        self
    }

    pub fn with_diagnostic_context(
        mut self,
        backend: impl Into<String>,
        operation: impl Into<Location>,
        declared_sensitivity: DeviceErrorSensitivity,
    ) -> Self {
        self.context = Some(Box::new(DeviceErrorContext {
            backend: backend.into(),
            operation: operation.into(),
            declared_sensitivity,
        }));
        self
    }

    pub fn with_diagnostic_context_if_absent(
        mut self,
        backend: impl Into<String>,
        operation: impl Into<Location>,
        declared_sensitivity: DeviceErrorSensitivity,
    ) -> Self {
        if self.context.is_none() {
            self.context = Some(Box::new(DeviceErrorContext {
                backend: backend.into(),
                operation: operation.into(),
                declared_sensitivity,
            }));
        }
        self
    }

    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = crate::device_serial::redact_owned(message.into());
        self
    }

    pub fn with_diagnostic_message(mut self, message: DeviceErrorDiagnosticMessage) -> Self {
        self.diagnostic_message = Some(Box::new(StoredDiagnosticMessage::Fixed(message)));
        self
    }

    pub fn with_nemu_resolution_context_if_absent(
        mut self,
        context: NemuResolutionContext,
    ) -> Self {
        if self.diagnostic_message.is_none()
            && !(self.diagnostic.is_some() && self.context.is_some())
        {
            self.diagnostic_message = Some(Box::new(StoredDiagnosticMessage::NemuResolution(
                context,
                context.render(),
            )));
        }
        self
    }

    pub(crate) fn with_nemu_resolution_provenance(
        mut self,
        configured_adb: Option<NemuConfiguredAdbClass>,
        explicit_root: bool,
        explicit_dll: bool,
    ) -> Self {
        if let Some(StoredDiagnosticMessage::NemuResolution(context, rendered)) =
            self.diagnostic_message.as_deref_mut()
        {
            *context = context.with_provenance(configured_adb, explicit_root, explicit_dll);
            *rendered = context.render();
        }
        self
    }

    pub fn with_adb_input_bounds_context_if_absent(
        mut self,
        context: AdbInputBoundsContext,
    ) -> Self {
        if self.diagnostic_message.is_none()
            && !(self.diagnostic.is_some() && self.context.is_some())
        {
            self.diagnostic_message = Some(Box::new(StoredDiagnosticMessage::AdbInputBounds(
                context,
                context.render(),
            )));
        }
        self
    }

    pub fn adb_input_bounds_context(&self) -> Option<AdbInputBoundsContext> {
        match self.diagnostic_message.as_deref() {
            Some(StoredDiagnosticMessage::AdbInputBounds(context, _)) => Some(*context),
            _ => None,
        }
    }

    pub fn nemu_resolution_context(&self) -> Option<NemuResolutionContext> {
        match self.diagnostic_message.as_deref() {
            Some(StoredDiagnosticMessage::NemuResolution(context, _)) => Some(*context),
            _ => None,
        }
    }

    pub fn with_severity_and_message(
        mut self,
        severity: DeviceErrorSeverity,
        message: impl Into<String>,
    ) -> Self {
        self.severity = severity;
        self.message = crate::device_serial::redact_owned(message.into());
        self
    }

    pub fn is_fallback_eligible(&self) -> bool {
        matches!(self.severity, DeviceErrorSeverity::Transient)
            && self.resource_quiescence.is_none()
            && self.resource_close_causes.is_empty()
    }

    pub fn severity(&self) -> DeviceErrorSeverity {
        self.severity
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub const fn diagnostic(&self) -> Option<DeviceErrorDiagnostic> {
        self.diagnostic
    }

    pub fn diagnostic_context(&self) -> Option<&DeviceErrorContext> {
        self.context.as_deref()
    }

    pub fn diagnostic_message(&self) -> Option<&str> {
        match self.diagnostic_message.as_deref() {
            Some(StoredDiagnosticMessage::Fixed(message)) => Some(message.as_str()),
            Some(StoredDiagnosticMessage::NemuResolution(_, rendered)) => Some(rendered),
            Some(StoredDiagnosticMessage::AdbInputBounds(_, rendered)) => Some(rendered),
            None => None,
        }
    }
}

impl fmt::Debug for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceError")
            .field("severity", &self.severity)
            .field("message", &self.message)
            .field("diagnostic", &self.diagnostic)
            .field("context", &self.context)
            .finish()
    }
}

impl PartialEq for DeviceError {
    fn eq(&self, other: &Self) -> bool {
        self.severity == other.severity
            && self.message == other.message
            && self.diagnostic == other.diagnostic
            && self.resource_close_causes == other.resource_close_causes
            && self.resource_quiescence == other.resource_quiescence
            && self.resource_count == other.resource_count
    }
}

impl Eq for DeviceError {}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.severity, self.message)
    }
}

impl Error for DeviceError {}

fn merge_resource_cause(
    causes: &mut Vec<DeviceResourceCloseCause>,
    incoming: DeviceResourceCloseCause,
) -> bool {
    if causes
        .iter()
        .any(|cause| Arc::ptr_eq(&cause.occurrence, &incoming.occurrence))
    {
        return false;
    }
    causes.push(incoming);
    true
}
