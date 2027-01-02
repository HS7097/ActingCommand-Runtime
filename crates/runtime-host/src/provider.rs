// SPDX-License-Identifier: AGPL-3.0-only

#[cfg(feature = "fixture-backends")]
mod fixtures;
// HS-4 (#402): the capability table names what the Nemu input performs.
#[cfg(test)]
mod gate_hs4;
// Workflow #463 KB-1 fix round 1: the registry's input hands a key on its frame on as one.
#[cfg(test)]
mod gate_463_kb1;
// Workflow #515 T3: an Android handset's Android user in its registration and its foreground.
#[cfg(test)]
mod gate_515_t3;
// Since 0.12.206: the registry's input hands a press on a named screen, and the screen's read, on.
#[cfg(test)]
mod gate_screen_press;

use crate::codes::{HostCode, HostLocation};
use crate::{RuntimeClock, RuntimeHostError, RuntimeHostResult, SystemRuntimeClock};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::Location;
use actingcommand_contract::{
    ApplicationLifecycleAction, EmulatorCapability, EmulatorCapabilityAvailability,
    EmulatorCapabilityEvidence, EmulatorCapabilityImplementation, EmulatorCapabilityProfile,
    EmulatorInstanceAction, EmulatorVersionEvidence, EmulatorVersionUnavailableReason, FencedWrite,
    InstanceId, MAX_INSTANCE_ALIAS_BYTES, RuntimeErrorCode,
};
use actingcommand_device::{
    AcibCaptureSource, Adb, AdbConfig, CaptureBackend, CaptureBackendChoice, CaptureBackendConfig,
    DeviceError, DeviceErrorCategory, DeviceErrorDiagnosticMessage, DeviceErrorSensitivity,
    DeviceLocation, DeviceResult, DeviceTarget, DisplayStreamOpenFailure, DisplayStreamSettings,
    HandsetApplication, InputBackend, ManagerVersionFailure, MumuApplicationState,
    MumuDiscoveryReport, MumuManagerReads, MumuManagerVersion, NemuAppIndex, NemuAppIndexProblem,
    NemuApplicationTarget, NemuInputConfig, NemuIpcSession, NemuResolutionReason,
    NemuSessionBackends, OpenedDisplayStream, PreparedSegmentedSwipePlan, SystemMumuManagerReads,
    TouchBackendChoice, TouchBackendConfig, create_touch_backend_for_fenced_input,
    discover_mumu_installation, mumu_state_wait,
};
use actingcommand_device::{AdbDeviceStateShell, DeviceStateShell};
use actingcommand_device::{
    AdbTrackDevices, DeviceSerial, TrackDevicesEvent, TrackDevicesStopper, TrackedDevices,
};
pub use actingcommand_execution_kernel::{
    DeviceLinkWatch, DeviceLinkWatchEvent, DeviceLinkWatchStop, DeviceProcessPresence,
    DiscoveredInstanceBinding, EmulatorControlFailure, EmulatorControlOutcome,
    EmulatorControlResult, ExecutionBackendProvider, ExternalRunnerDevice,
    ForegroundApplicationObservation, HandsetBinding, HandsetEndpoint, InstanceDiscoveryFailure,
    InstanceState, KeyedHandsetBinding, PendingAdbEndpoint, ProviderDiscoveredInstance,
    ProviderInstanceDiscovery, RecognitionVisionProvider, ResolvedAdbEndpoint,
    ResolvedExecutionInstance, ResolvedInstanceEndpoint, VisionFfiProvider, VisionModelIdentity,
};
#[cfg(feature = "fixture-backends")]
pub use fixtures::FixtureInstanceSpec;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Placeholder port of a pending discovery binding: never dispatched, because every path that
/// opens a session refuses a pending entry first, and always overwritten by the rebind.
const PENDING_ADB_PORT: u16 = 0;

/// The bounded `info -v <index>` read of a discovery-bound instance:
/// `actingcommand_device::read_instance_state` in production, a fake in the registry's tests.
type InstanceStateReader = Arc<dyn Fn(&Path, u16) -> DeviceResult<InstanceState> + Send + Sync>;

/// The start or the stop of a discovery-bound instance's emulator, by the given `MuMuManager.exe` and
/// MuMu index, with the given readiness wait: `actingcommand_device::control_instance` in production, a
/// fake in the registry's tests.
type EmulatorController = Arc<
    dyn Fn(
            &Path,
            u16,
            EmulatorInstanceAction,
            Duration,
        ) -> EmulatorControlResult<EmulatorControlOutcome>
        + Send
        + Sync,
>;

/// #402 HS-3 (design HS-M §4.1): the bounded `control -v <index> app info -pkg <package>` read a
/// paired Nemu open makes when the configuration names no `nemu_app_index`, through the given
/// `MuMuManager.exe` and MuMu index: `actingcommand_device::read_application_state` in
/// production (`MUMU_MANAGER_COMMAND_TIMEOUT`), a fake in the registry's tests.
type ApplicationStateReader =
    Arc<dyn Fn(&Path, u16, &str) -> DeviceResult<MumuApplicationState> + Send + Sync>;

/// #503 NEMU-VER: the bounded `MuMuManager version` read of the installation a paired Nemu open
/// of the given capture resolves, bounded by the given timeout:
/// `actingcommand_device::read_nemu_input_version` in production, a fake in the registry's tests.
type ManagerVersionReader =
    Arc<dyn Fn(&CaptureBackendConfig, Duration) -> DeviceResult<MumuManagerVersion> + Send + Sync>;

/// #503 NEMU-VER: the waits between the reads of `MuMuManager version` a paired open makes when
/// a read gives an answer the Nemu input cannot use, neither past its bound nor below the floor:
/// three reads in all, one second after the first and two seconds after the second, on the
/// Runtime clock (`RuntimeClock::pause`). Constants of this build, not configuration
/// (`contracts/device-binding.md`, "Backends").
const MANAGER_VERSION_READ_WAITS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];

/// #402 HS-3: the paired Nemu open itself, `NemuIpcSession::open` in production; the registry's
/// tests put a fake in its place, which opens no device.
type NemuSessionOpener = Arc<
    dyn Fn(
            CaptureBackendConfig,
            NemuApplicationTarget,
            NemuInputConfig,
            Option<&actingcommand_device::FrameMemoryBudget>,
        ) -> DeviceResult<actingcommand_device::OpenedBackend<NemuSessionBackends>>
        + Send
        + Sync,
>;

/// #402 HS-3 (design HS-M §4.1): the application index a paired Nemu open resolves to when the
/// configuration names none and `MuMuManager` reports the application running (#402 HS-5b: or
/// stopped): the main application, not a clone (the frozen capture bench used it too).
const RESOLVED_NEMU_APP_INDEX: u32 = 0;

/// Workflow #479 IOS-APP: the evidence of an iOS handset's three application rows in its
/// capability table, the commands' `acib` (a free text of the table, as an Android one's
/// `adb_application_lifecycle`).
const IOS_APPLICATION_LIFECYCLE: &str = "acib_application_lifecycle";

/// The typed, serde-free assembly the daemon hands the registry: every instance it registers,
/// the vision provider it injects and the discovery surface it exposes. Built by the daemon
/// from its configuration; consumed once by [`ExecutionBackendRegistry::from_assembly`].
pub struct ProviderAssembly {
    pub instances: Vec<InstanceSpec>,
    pub vision: Option<VisionSpec>,
    pub discovery: Option<DiscoverySpec>,
}

/// One instance to register: its alias, its identity and the backends behind it.
pub struct InstanceSpec {
    alias: String,
    instance_id: InstanceId,
    mode: InstanceMode,
}

pub enum InstanceMode {
    /// A physical device or emulator reached through ADB (and optionally Nemu IPC).
    Real(Box<ExecutionBackendRegistration>),
    /// A device-free fixture replaying configured frames.
    #[cfg(feature = "fixture-backends")]
    Fixture(FixtureInstanceSpec),
}

impl InstanceSpec {
    /// A real instance; alias and identity are the registration's.
    pub fn real(registration: ExecutionBackendRegistration) -> Self {
        Self {
            alias: registration.instance_alias.clone(),
            instance_id: registration.instance_id,
            mode: InstanceMode::Real(Box::new(registration)),
        }
    }

    /// A fixture instance under the same alias rules as a real one.
    #[cfg(feature = "fixture-backends")]
    pub fn fixture(
        alias: impl Into<String>,
        instance_id: InstanceId,
        fixture: FixtureInstanceSpec,
    ) -> RuntimeHostResult<Self> {
        let alias = alias.into();
        validate_alias(&alias)?;
        Ok(Self {
            alias,
            instance_id,
            mode: InstanceMode::Fixture(fixture),
        })
    }

    pub fn alias(&self) -> &str {
        &self.alias
    }

    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub const fn mode(&self) -> &InstanceMode {
        &self.mode
    }

    /// Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not
    /// resolve"): the registration of an entry bound by discovery whose emulator the start's
    /// discovery did not resolve, for `refusal`: its target is a stand-in the registry opens no
    /// session on. A fixture has no emulator and is as it was.
    pub fn with_unresolved_emulator(
        mut self,
        refusal: actingcommand_contract::outcome::Outcome,
    ) -> Self {
        match &mut self.mode {
            InstanceMode::Real(registration) => registration.unresolved = Some(refusal),
            #[cfg(feature = "fixture-backends")]
            InstanceMode::Fixture(_) => {}
        }
        self
    }
}

/// The vision provider injected into the registry, already constructed by provider startup.
pub struct VisionSpec {
    provider: Arc<dyn RecognitionVisionProvider>,
}

impl VisionSpec {
    pub fn new(provider: Arc<dyn RecognitionVisionProvider>) -> Self {
        Self { provider }
    }
}

/// The provider's instance-discovery surface: `MuMuManager` discovery from an explicit
/// install root or, without one, from the resolver's own sources.
pub struct DiscoverySpec {
    mumu_root: Option<PathBuf>,
}

impl DiscoverySpec {
    pub fn new(mumu_root: Option<PathBuf>) -> Self {
        Self { mumu_root }
    }

    pub fn mumu_root(&self) -> Option<&Path> {
        self.mumu_root.as_deref()
    }

    /// One `MuMuManager` discovery run, its refusal classified as the provider view reports
    /// it: a version below the policy floor or unparseable is
    /// `mumu_manager_version_unsupported`, anything else (no install, tool spawn, exit,
    /// timeout, decode or JSON failure) `instance_discovery_unavailable`. Binds, rebinds and
    /// registers nothing.
    pub fn discover(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        self.discover_with(&mut SystemMumuManagerReads)
    }

    /// Workflow #503 NOISE-B: [`Self::discover`] with discovery's reads (the vendor tool's two and
    /// the process listing) through `reads`; the program's are [`SystemMumuManagerReads`], whose
    /// listing is bounded at 60 s, and a test injects its own. A listing past its bound is
    /// `instance_discovery_unavailable`, as any other failure of the listing.
    pub fn discover_with(
        &self,
        reads: &mut dyn MumuManagerReads,
    ) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        discover_mumu_installation(self.mumu_root.as_deref(), reads)
            .map(|discovered| discovered.report)
            .map_err(|error| {
                let code = if matches!(
                    error
                        .nemu_resolution_context()
                        .map(|context| context.reason()),
                    Some(
                        NemuResolutionReason::ProviderVersionBelowMinimum
                            | NemuResolutionReason::ProviderVersionUnparseable
                    )
                ) {
                    HostCode::MumuManagerVersionUnsupported.as_str()
                } else {
                    SharedCode::InstanceDiscoveryUnavailable.as_str()
                };
                Box::new(InstanceDiscoveryFailure { code, error })
            })
    }
}

pub struct ExecutionBackendRegistration {
    instance_alias: String,
    instance_id: InstanceId,
    application_id: String,
    input: TouchBackendConfig,
    capture: CaptureBackendConfig,
    configuration: actingcommand_contract::EffectiveDeviceConfiguration,
    discovered: Option<DiscoveredInstanceBinding>,
    /// Discovery reported the instance stopped: the target carries no port yet.
    endpoint_pending: bool,
    /// Since 0.12.200: why the start's discovery resolved no emulator for the entry
    /// ([`InstanceSpec::with_unresolved_emulator`]).
    unresolved: Option<actingcommand_contract::outcome::Outcome>,
    provider_profile: Option<EmulatorCapabilityProfile>,
    nemu_app_index: Option<NemuAppIndex>,
    /// Workflow #398 RD-1b: the handset behind the targets; `None` for an emulator.
    handset: Option<HandsetEndpoint>,
    /// Workflow #479 F-3a: where an iOS handset's frames are taken from (`acib`); `None` for
    /// every other registration, and for an iOS handset whose registration names none (its
    /// capture then answers `acib_missing`).
    ios_capture: Option<AcibCaptureSource>,
    /// Workflow #515 T3: an Android handset's application, its Android user and its launch
    /// component; the default (user `0`, no component) unless the registration names one. Only an
    /// Android handset's application commands and foreground read it.
    handset_application: HandsetApplication,
}

impl ExecutionBackendRegistration {
    pub fn new(
        instance_alias: impl Into<String>,
        instance_id: InstanceId,
        application_id: impl Into<String>,
        input: TouchBackendConfig,
        capture: CaptureBackendConfig,
    ) -> RuntimeHostResult<Self> {
        let instance_alias = instance_alias.into();
        let application_id = application_id.into();
        validate_alias(&instance_alias)?;
        validate_application_id(&application_id)?;
        check_backend_selection(
            &input,
            &capture,
            HostLocation::BuildExecutionBackendRegistry,
        )?;
        let milliseconds = |duration: Duration| {
            u64::try_from(duration.as_millis()).map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::ExecutionConfigurationTimeoutOverflow,
                    HostLocation::BuildExecutionBackendRegistry,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })
        };
        let configuration = actingcommand_contract::EffectiveDeviceConfiguration {
            input_backend: input.requested.as_str().to_owned(),
            capture_backend: capture.requested.as_str().to_owned(),
            input_adb: input.adb_config.adb_path.clone(),
            capture_adb: capture.adb_config.adb_path.clone(),
            // Workflow #398 RD-1a (L1): the record names the target by its label.
            configured_serial: input.target.configured_label(),
            resolved_serial: input.target.label(),
            input_command_timeout_ms: milliseconds(input.adb_config.command_timeout)?,
            capture_command_timeout_ms: milliseconds(capture.adb_config.command_timeout)?,
            capture_timeout_ms: milliseconds(capture.capture_timeout)?,
            configured_mumu_root: capture.nemu.nemu_folder.clone(),
            configured_capture_dll: capture.nemu.dll_path.clone(),
        };
        Ok(Self {
            instance_alias,
            instance_id,
            application_id,
            input,
            capture,
            configuration,
            discovered: None,
            endpoint_pending: false,
            unresolved: None,
            provider_profile: None,
            nemu_app_index: None,
            handset: None,
            ios_capture: None,
            handset_application: HandsetApplication::default(),
        })
    }

    /// Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
    /// handset"): an Android handset's application, the Android user its package is installed for
    /// and the launch component its entry names. Only an Android handset reads it.
    pub fn with_handset_application(mut self, application: HandsetApplication) -> Self {
        self.handset_application = application;
        self
    }

    /// Workflow #398 RD-1b (model-398 v1.1 §3.1): marks the registration as a handset's. Its
    /// targets are addressed by the bound serial; an unbound handset's targets carry the
    /// unbound stand-in serial and the registry refuses every session on it.
    pub fn with_handset(mut self, handset: HandsetEndpoint) -> Self {
        self.handset = Some(handset);
        self
    }

    /// Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): where an iOS
    /// handset's frames are taken from: the install root's `acib` and the salt of the handset's
    /// key. Only an iOS handset's registration reads it.
    pub fn with_ios_capture(mut self, source: AcibCaptureSource) -> Self {
        self.ios_capture = Some(source);
        self
    }

    /// Tests (Workflow #479 IOS-RUN): the alias the registration registers.
    #[cfg(test)]
    pub(crate) fn instance_alias(&self) -> &str {
        &self.instance_alias
    }

    /// The input backend's target (the capture target is the same, see [`Self::new`]).
    pub const fn input_target(&self) -> &DeviceTarget {
        &self.input.target
    }

    /// The capture backend's target.
    pub const fn capture_target(&self) -> &DeviceTarget {
        &self.capture.target
    }

    /// Marks the registration as bound through MuMu instance discovery.
    pub fn with_discovered_binding(mut self, discovered: DiscoveredInstanceBinding) -> Self {
        self.discovered = Some(discovered);
        self.endpoint_pending = false;
        self
    }

    /// Marks the registration as discovered stopped: it is registered with a pending endpoint
    /// (no port) and bound once emulator control starts the instance.
    pub fn with_pending_discovered_binding(
        mut self,
        discovered: DiscoveredInstanceBinding,
    ) -> Self {
        self.discovered = Some(discovered);
        self.endpoint_pending = true;
        self
    }

    /// Attaches the provider capability profile admitted at startup; its provider-owned rows
    /// replace the registry placeholder rows when the registration is registered.
    pub fn with_capability_profile(mut self, profile: EmulatorCapabilityProfile) -> Self {
        self.provider_profile = Some(profile);
        self
    }

    /// The configuration's `nemu_app_index`, whatever the registration's backends (#402 HS-3:
    /// an emulator entry may name it beside any backends since `actingd-config` revision 26, and
    /// a backend switch to Nemu touch opens with it). Only a paired Nemu open uses it, and then
    /// the file's value wins: nothing is read from `MuMuManager`.
    pub fn with_nemu_app_index(mut self, app_index: NemuAppIndex) -> RuntimeHostResult<Self> {
        check_nemu_application(&self.application_id, app_index)?;
        self.nemu_app_index = Some(app_index);
        Ok(self)
    }
}

/// The registration's check of `application_id` beside a configured `nemu_app_index` (Workflow
/// #513 B1-4: a changed application's too).
fn check_nemu_application(application_id: &str, app_index: NemuAppIndex) -> RuntimeHostResult<()> {
    NemuApplicationTarget::new(application_id, app_index)
        .map(|_| ())
        .map_err(|error| {
            RuntimeHostError::fatal(
                HostCode::NemuApplicationIdentityInvalid,
                HostLocation::BuildExecutionBackendRegistry,
                RuntimeErrorCode::RuntimeHalted,
            )
            .with_native_detail(error.to_string())
        })
}

/// The registration's own checks of a pair of backends (#402 HS-2: shared by the registration
/// and a backend switch, design HS-M §3.2 step 3.3): both chosen explicitly, both on one target,
/// and Nemu touch only beside Nemu capture. A refusal names `operation`.
fn check_backend_selection(
    input: &TouchBackendConfig,
    capture: &CaptureBackendConfig,
    operation: HostLocation,
) -> RuntimeHostResult<()> {
    if matches!(
        input.requested,
        TouchBackendChoice::Auto | TouchBackendChoice::AutoFastest
    ) || matches!(
        capture.requested,
        CaptureBackendChoice::Auto | CaptureBackendChoice::AutoFastest
    ) {
        return Err(RuntimeHostError::fatal(
            HostCode::ExecutionBackendSelectionNotExplicit,
            operation,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    if input.target.adb_arg() != capture.target.adb_arg() {
        return Err(RuntimeHostError::fatal(
            HostCode::ExecutionBackendTargetMismatch,
            operation,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    if input.requested == TouchBackendChoice::NemuIpc
        && capture.requested != CaptureBackendChoice::NemuIpc
    {
        return Err(RuntimeHostError::fatal(
            HostCode::NemuInputRequiresPairedCapture,
            operation,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    Ok(())
}

enum RegistryEntry {
    Real(Box<ExecutionBackendEntry>),
    #[cfg(feature = "fixture-backends")]
    Fixture(fixtures::FixtureEntry),
}

impl RegistryEntry {
    const fn instance_id(&self) -> InstanceId {
        match self {
            Self::Real(entry) => entry.instance_id,
            #[cfg(feature = "fixture-backends")]
            Self::Fixture(fixture) => fixture.instance_id(),
        }
    }

    /// Workflow #398 RD-2: a bound handset's serial and adb; `None` for every other entry.
    fn bound_handset(&self) -> Option<(DeviceSerial, AdbConfig)> {
        match self {
            Self::Real(entry) => entry.bound_handset(),
            #[cfg(feature = "fixture-backends")]
            Self::Fixture(_) => None,
        }
    }
}

struct ExecutionBackendEntry {
    instance_id: InstanceId,
    /// The instance's application, behind its own lock because (Workflow #513 B1-4) a change of the
    /// configuration while the Runtime runs replaces it ([`Self::set_application`]). A reader
    /// copies it and lets the lock go, so nothing is taken or run under it.
    application_id: Mutex<String>,
    application_adb: AdbConfig,
    /// The provider capability profile admitted at startup, whose provider-owned rows every
    /// capability table of the entry keeps (#402 HS-2: a backend switch recomputes the table).
    provider_profile: Option<EmulatorCapabilityProfile>,
    nemu_app_index: Option<NemuAppIndex>,
    /// The ADB endpoint and everything built on it, behind a lock because emulator control
    /// (re)binds a discovery-bound entry and (#402 HS-2) a backend switch replaces its backends.
    /// Every guarded section only copies plain data.
    endpoint: Mutex<EntryEndpoint>,
    /// Workflow #479 F-3a: where an iOS handset's frames are taken from (the registration's).
    ios_capture: Option<AcibCaptureSource>,
    /// Workflow #479 IOS-RUN: what the reads of an iOS handset's screen, its input and its
    /// application commands share, in memory: the interface's orientation read for the next
    /// coordinate input, and whether a gesture's press is not known to have ended. Every entry has
    /// one; only an iOS handset's is ever read.
    ios_touch: Arc<actingcommand_device::AcibTouchState>,
    /// Workflow #515 S2b: what the ACIPB touch's answers tell of an Android handset's clock, in
    /// memory only; nothing reads it yet: the capture tells its frames' times by its own stream
    /// alone until both clocks are measured (S2d, `acipb_capture_backend`). Every entry has one, and
    /// a handset's entry keeps the binding it was registered with (one bound anew gets an entry of its
    /// own, [`InstanceRegistry::replace_registered`]), so it is always of one phone.
    acipb_clock: Arc<actingcommand_device::InputBridgePhoneClock>,
    /// Workflow #515 T3: an Android handset's application (its Android user and launch
    /// component), the registration's; read only while the endpoint is an Android handset's.
    handset_application: HandsetApplication,
}

struct EntryEndpoint {
    state: ResolvedInstanceEndpoint,
    audit_endpoint: String,
    application_target: DeviceTarget,
    input: TouchBackendConfig,
    capture: CaptureBackendConfig,
    configuration: actingcommand_contract::EffectiveDeviceConfiguration,
    /// The capability table of the backends in effect (#402 HS-2: under the lock, since a
    /// switch replaces it with the backends).
    capabilities: EmulatorCapabilityProfile,
    /// #402 HS-3 (design HS-M §4.1, "the cache"): the Nemu application index a paired open
    /// resolved from `MuMuManager` when the configuration names none, for the entry's MuMu index,
    /// package and root, in memory only. Only a rebinding drops it (#402 HS-5b, HS3-4: the
    /// application stopping or starting keeps it); the next paired open then reads again.
    resolved_nemu_app_index: Option<NemuAppIndex>,
    /// #503 NEMU-VER: the `MuMuManager version` a paired open of this binding read and the Nemu
    /// input accepted, in memory only, as `resolved_nemu_app_index` is kept: the version is the
    /// installation's, so a later paired open reads nothing. Only a rebinding drops it; the next
    /// paired open then reads again.
    nemu_manager_version: Option<MumuManagerVersion>,
    /// Workflow #515 ACIPB-WIRE fix round 1: the idle time the hello of the last ACIPB touch open
    /// of this binding gave (`idle_timeout_ms`), in memory only; the host compares each gesture's
    /// plan with it before its intent. The next open replaces it.
    acipb_idle_timeout: Option<Duration>,
}

/// #402 HS-3 (design HS-M §4.1 item 3): where a paired Nemu open reads its application's state.
enum ApplicationStateSource {
    /// A discovery-bound entry: the `MuMuManager.exe` it was discovered through and its index.
    Binding {
        mumu_manager_path: PathBuf,
        instance_index: u16,
    },
    /// An entry without a discovery binding: the capture's own resolution (its MuMu root's one
    /// `MuMuManager.exe`, the index it names or derives from the port).
    Capture,
    /// A handset: it has no `MuMuManager`, which is never read for it.
    Handset,
}

impl EntryEndpoint {
    /// #402 HS-3: where a paired Nemu open of this endpoint reads its application's state.
    fn application_state_source(&self) -> ApplicationStateSource {
        if self.handset().is_some() {
            return ApplicationStateSource::Handset;
        }
        match self.state.discovered_binding() {
            Some(discovered) => ApplicationStateSource::Binding {
                mumu_manager_path: discovered.mumu_manager_path().to_path_buf(),
                instance_index: discovered.instance_index(),
            },
            None => ApplicationStateSource::Capture,
        }
    }

    /// Workflow #398 RD-1b: the handset behind the endpoint; `None` for an emulator.
    fn handset(&self) -> Option<&HandsetEndpoint> {
        self.state.bound().and_then(ResolvedAdbEndpoint::handset)
    }

    /// The typed refusal of every session-opening path while the port is unknown, and of a
    /// handset the private binding file has no serial for (Workflow #398 RD-1b, model-398 §3.6):
    /// no adb command runs against it. Workflow #479 F-2: first, of an iOS handset, bound or not:
    /// this build has no backend for any input or application operation on its device system,
    /// so nothing is opened or run for it (`device_system_backend_missing`, the stage
    /// `device_system_unsupported`). Workflow #479 F-3a: its capture opens through `acib`
    /// (`open_ios_capture`) before this is asked; Workflow #479 IOS-APP: and its application
    /// commands run through `acib` (`control_ios_application`) before this is asked; Workflow #479
    /// IOS-RUN: and so do its input (`open_ios_input`), its ADB baseline (none) and its foreground
    /// observation (Workflow #479 G3: `acib front` of its application).
    fn require_bound(&self, operation: impl Into<Location>) -> DeviceResult<()> {
        let operation: Location = operation.into();
        if self
            .handset()
            .is_some_and(|handset| handset.system() == actingcommand_contract::DeviceSystem::Ios)
        {
            return Err(DeviceError::fatal(
                "device system without backend: this build has no backend for that operation on an iOS handset; nothing is opened",
            )
            .with_device_system_unsupported()
            .with_diagnostic(
                DeviceErrorCategory::Protocol,
                HostLocation::DeviceSystemUnsupported,
            )
            .with_diagnostic_context(
                "execution_backend_registry",
                operation,
                DeviceErrorSensitivity::Sensitive,
            ));
        }
        if self.handset() == Some(&HandsetEndpoint::Unbound) {
            return Err(unbound_handset_refusal(operation));
        }
        // Since 0.12.200: the host refuses such an instance at the front of its admission; this
        // keeps every path of the registry off its stand-in target too.
        if self.state.unresolved().is_some() {
            return Err(DeviceError::fatal(
                "adb endpoint unresolved: the start's discovery did not resolve the emulator this instance's entry names; correct the entry or the emulator and restart",
            )
            .with_diagnostic(
                DeviceErrorCategory::Protocol,
                HostLocation::AdbEndpointUnresolved,
            )
            .with_diagnostic_context(
                "execution_backend_registry",
                operation,
                DeviceErrorSensitivity::Sensitive,
            ));
        }
        if self.state.is_pending() {
            return Err(DeviceError::fatal(
                "adb endpoint pending: the discovered instance was stopped and has reported no ADB port; start it through emulator control first",
            )
            .with_diagnostic(
                DeviceErrorCategory::Protocol,
                HostLocation::AdbEndpointPending,
            )
            .with_diagnostic_context(
                "execution_backend_registry",
                operation,
                DeviceErrorSensitivity::Sensitive,
            ));
        }
        Ok(())
    }

    /// Workflow #479 F-3a: the binding of an iOS handset behind the endpoint, `Some(None)` while it
    /// is unbound; `None` for every other endpoint.
    fn ios_binding(&self) -> Option<Option<KeyedHandsetBinding>> {
        match self.handset() {
            Some(HandsetEndpoint::Ios(binding)) => Some(binding.clone()),
            _ => None,
        }
    }

    /// CAP-IDX (since 0.12.27): a discovery-bound entry's capture takes its MuMu index from the
    /// binding, never from the ADB port, so a port MuMu shifted at launch still opens the bound
    /// index. Called where the endpoint is built and on every rebinding.
    fn bind_capture_index(&mut self) {
        if let Some(discovered) = self.state.discovered_binding() {
            self.capture.nemu.instance_id = Some(i32::from(discovered.instance_index()));
        }
    }

    /// CAP-IDX: what a Nemu IPC open of a discovery-bound entry checks its bound port against
    /// (`actingcommand_device::verify_mumu_target_port`); `None` for every other entry.
    fn nemu_port_check(&self) -> Option<NemuPortCheck> {
        if self.capture.requested != CaptureBackendChoice::NemuIpc {
            return None;
        }
        let discovered = self.state.discovered_binding()?;
        Some(NemuPortCheck {
            mumu_manager_path: discovered.mumu_manager_path().to_path_buf(),
            instance_index: discovered.instance_index(),
            bound_port: self.capture.target.port,
        })
    }

    /// Rewrites every port-dependent field for the given target.
    fn set_target(&mut self, host: &str, port: u16) {
        for target in [
            &mut self.application_target,
            &mut self.input.target,
            &mut self.capture.target,
        ] {
            target.host = host.to_owned();
            target.port = port;
        }
        self.audit_endpoint = self.application_target.label();
        self.configuration.resolved_serial = self.audit_endpoint.clone();
    }
}

/// CAP-IDX: a discovery-bound Nemu IPC entry's index, the `MuMuManager` it was discovered
/// through and the port it is bound to, copied out of the endpoint lock before the check reads.
struct NemuPortCheck {
    mumu_manager_path: PathBuf,
    instance_index: u16,
    bound_port: u16,
}

impl NemuPortCheck {
    /// No read on the index's base port; one bounded `info -v <index>` read otherwise, whose
    /// reported port must be the bound one (`target_identity_mismatch` otherwise, #419).
    fn verify(&self, reader: &InstanceStateReader) -> DeviceResult<()> {
        actingcommand_device::verify_mumu_target_port(self.instance_index, self.bound_port, || {
            reader(self.mumu_manager_path.as_path(), self.instance_index)
        })
    }
}

/// What a paired Nemu open reads and opens through: the CAP-IDX `info -v <index>` read, the #402
/// HS-3 `app info -pkg` read, the #503 NEMU-VER `version` read and the clock its waits run on, and
/// the paired open itself (the registry's own, or its tests' fakes).
struct NemuOpenReads<'a> {
    instance_state: &'a InstanceStateReader,
    application_state: &'a ApplicationStateReader,
    manager_version: &'a ManagerVersionReader,
    clock: &'a dyn RuntimeClock,
    open: &'a NemuSessionOpener,
}

/// Workflow #398 RD-1b: the refusal of every session-opening path of a handset the private binding
/// file binds no device to, at `operation`: no command runs against it. Workflow #479 F-3a: an
/// unbound iOS handset's capture answers it too.
fn unbound_handset_refusal(operation: impl Into<Location>) -> DeviceError {
    DeviceError::fatal(
        "device binding missing: the private binding file binds no device to this handset instance; bind one",
    )
    .with_diagnostic(
        DeviceErrorCategory::Protocol,
        HostLocation::DeviceEndpointUnbound,
    )
    .with_diagnostic_context(
        "execution_backend_registry",
        operation,
        DeviceErrorSensitivity::Sensitive,
    )
}

/// Why a look at an iOS handset gave no answer when its registration names no source: it knows no
/// `acib`.
const fn acib_missing() -> actingcommand_device::IosFrontUnknown {
    actingcommand_device::IosFrontUnknown::of(actingcommand_device::IosFrontProblem::AcibMissing)
}

/// Workflow #479 IOS-RUN: the ADB baseline of an iOS handset bound by `binding`: it has none, so a
/// bound one has nothing to wait for; an unbound one is refused as every unbound handset is.
fn ios_no_adb_baseline(binding: Option<&KeyedHandsetBinding>) -> DeviceResult<()> {
    match binding {
        Some(_) => Ok(()),
        None => Err(unbound_handset_refusal(HostLocation::ProbeAdbBaseline)),
    }
}

/// The backend-open report of a capture open, before the backend is selected.
fn capture_open_report(
    capture: &CaptureBackendConfig,
) -> actingcommand_contract::BackendOpenReport {
    let mut report = actingcommand_contract::BackendOpenReport::unobserved(
        actingcommand_contract::BackendOpenEntry::Capture,
    );
    report.source = actingcommand_contract::BackendOpenSource::Native;
    report.requested = capture.requested.as_str().into();
    report.serial_configured = Some(capture.target.serial.is_some());
    report.installation_source = capture
        .resolved_mumu
        .as_ref()
        .map(|context| context.source.into());
    report
}

/// The backend-open report of a paired Nemu IPC session open.
fn nemu_pair_open_report() -> actingcommand_contract::BackendOpenReport {
    let mut report = actingcommand_contract::BackendOpenReport::unobserved(
        actingcommand_contract::BackendOpenEntry::NemuPair,
    );
    report.source = actingcommand_contract::BackendOpenSource::Native;
    report.requested = "nemu_ipc".into();
    report
}

impl ExecutionBackendEntry {
    fn new(registration: ExecutionBackendRegistration) -> RuntimeHostResult<Self> {
        let state = match (
            registration.unresolved,
            registration.discovered,
            registration.endpoint_pending,
        ) {
            (Some(refusal), _, _) => ResolvedInstanceEndpoint::Unresolved(refusal),
            (None, Some(discovered), true) => ResolvedInstanceEndpoint::Pending(
                PendingAdbEndpoint::new(registration.input.target.host.clone(), discovered),
            ),
            (None, discovered, _) => {
                let mut adb_endpoint = ResolvedAdbEndpoint::new(
                    registration.input.target.host.clone(),
                    registration.input.target.port,
                    registration.input.target.serial.is_some(),
                );
                if let Some(discovered) = discovered {
                    adb_endpoint = adb_endpoint.with_discovered_binding(discovered);
                }
                if let Some(handset) = registration.handset {
                    adb_endpoint = adb_endpoint.with_handset(handset);
                }
                ResolvedInstanceEndpoint::Bound(adb_endpoint)
            }
        };
        let application_adb = registration.input.adb_config.clone();
        let application_target = registration.input.target.clone();
        let capabilities = entry_capability_profile(
            registration.input.requested,
            registration.capture.requested,
            registration.provider_profile.as_ref(),
            state.bound().and_then(ResolvedAdbEndpoint::handset),
        )?;
        let mut endpoint = EntryEndpoint {
            state,
            // Workflow #398 RD-1a: the audit endpoint names the target by its label.
            audit_endpoint: application_target.label(),
            application_target,
            input: registration.input,
            capture: registration.capture,
            configuration: registration.configuration,
            capabilities,
            resolved_nemu_app_index: None,
            nemu_manager_version: None,
            acipb_idle_timeout: None,
        };
        if endpoint.state.bound().is_none() {
            let host = endpoint.application_target.host.clone();
            endpoint.set_target(&host, PENDING_ADB_PORT);
        }
        endpoint.bind_capture_index();
        Ok(Self {
            instance_id: registration.instance_id,
            application_id: Mutex::new(registration.application_id),
            application_adb,
            provider_profile: registration.provider_profile,
            nemu_app_index: registration.nemu_app_index,
            endpoint: Mutex::new(endpoint),
            ios_capture: registration.ios_capture,
            ios_touch: Arc::new(actingcommand_device::AcibTouchState::new()),
            acipb_clock: Arc::new(actingcommand_device::InputBridgePhoneClock::new()),
            handset_application: registration.handset_application,
        })
    }

    /// The instance's application now. Every writer replaces it whole, so a poisoned lock still
    /// holds a consistent value.
    fn application_id(&self) -> String {
        self.application_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Workflow #513 B1-4 (`InstanceRegistry::set_application`): the entry's application becomes
    /// `application_id` under the registration's own checks of it, all or nothing, and the Nemu
    /// application index a paired open resolved for the one before is dropped, so that the next
    /// paired open reads the new one's. Nothing else of the entry changes: its endpoint, its
    /// backends and a session already open, which the caller closed before. Opens nothing.
    fn set_application(&self, application_id: &str) -> RuntimeHostResult<()> {
        validate_application_id(application_id)?;
        if let Some(app_index) = self.nemu_app_index {
            check_nemu_application(application_id, app_index)?;
        }
        *self
            .application_id
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = application_id.to_owned();
        self.endpoint().resolved_nemu_app_index = None;
        Ok(())
    }

    /// Workflow #515 T3: the entry's application on an Android handset (bound or not), whose
    /// application commands and foreground carry its Android user; `None` for an emulator and an
    /// iOS handset, whose commands and foreground are as before.
    fn android_handset_application(&self) -> Option<&HandsetApplication> {
        matches!(
            self.endpoint().handset(),
            Some(HandsetEndpoint::Bound(_) | HandsetEndpoint::Unbound)
        )
        .then_some(&self.handset_application)
    }

    /// The guarded sections never panic, so a poisoned lock still holds a consistent state.
    fn endpoint(&self) -> MutexGuard<'_, EntryEndpoint> {
        self.endpoint.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// #402 HS-2 (design HS-M §3.2 step 3.3): the entry's backends become `touch` and
    /// `capture`, under the lock that guards them, all or nothing: the registration's own checks
    /// (`check_backend_selection`), the record of the configuration in effect and the capability
    /// table recomputed from the new backends and merged with the provider's rows as at
    /// registration. Every other setting of the two backends (adb, target, timeouts, tool paths,
    /// the Nemu folder and index) is the entry's as it was. Opens nothing. Returns the Nemu
    /// application index the configuration names, when `touch` is Nemu IPC (#402 HS-3: without
    /// one, the paired open resolves it, `resolved_nemu_app_index`).
    fn switch_backends(
        &self,
        touch: TouchBackendChoice,
        capture: CaptureBackendChoice,
    ) -> RuntimeHostResult<Option<u32>> {
        let mut endpoint = self.endpoint();
        let input = endpoint.input.clone().with_requested(touch);
        let candidate = endpoint.capture.clone().with_requested(capture);
        check_backend_selection(&input, &candidate, HostLocation::SwitchInstanceBackends)?;
        let capabilities = entry_capability_profile(
            touch,
            capture,
            self.provider_profile.as_ref(),
            endpoint.handset(),
        )?;
        endpoint.configuration.input_backend = touch.as_str().to_owned();
        endpoint.configuration.capture_backend = capture.as_str().to_owned();
        endpoint.input = input;
        endpoint.capture = candidate;
        endpoint.capabilities = capabilities;
        Ok(self
            .nemu_app_index
            .filter(|_| touch == TouchBackendChoice::NemuIpc)
            .map(NemuAppIndex::index))
    }

    fn resolve(&self) -> ResolvedExecutionInstance {
        let (state, audit_endpoint, configuration, capabilities) = {
            let endpoint = self.endpoint();
            (
                endpoint.state.clone(),
                endpoint.audit_endpoint.clone(),
                endpoint.configuration.clone(),
                endpoint.capabilities.clone(),
            )
        };
        let resolved = ResolvedExecutionInstance::new(self.instance_id, audit_endpoint)
            .with_configuration(configuration)
            .with_capabilities(capabilities);
        match state {
            ResolvedInstanceEndpoint::Bound(adb_endpoint) => {
                resolved.with_adb_endpoint(adb_endpoint)
            }
            ResolvedInstanceEndpoint::Pending(pending) => resolved.with_pending_endpoint(pending),
            ResolvedInstanceEndpoint::Unresolved(refusal) => {
                resolved.with_unresolved_endpoint(refusal)
            }
        }
    }

    fn open_input(
        &self,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        // Workflow #479 IOS-RUN: an iOS handset's input is `acib`'s, whatever stand-ins its
        // registration holds: bound, one read-only `acib hid-probe` opens it; unbound, what an
        // unbound handset answers.
        let ios = self.endpoint().ios_binding();
        if let Some(binding) = ios {
            return self.open_ios_input(binding);
        }
        let input = {
            let endpoint = self.endpoint();
            endpoint.require_bound(HostLocation::OpenInput)?;
            endpoint.input.clone()
        };
        let requested = input.requested;
        // Workflow #515 ACIPB-WIRE: an Android handset's touch through ACIPB opens by its
        // handshake.
        if requested == TouchBackendChoice::Acipb {
            return self.open_acipb_input(input);
        }
        let serial_configured = input.target.serial.is_some();
        let mut report = actingcommand_contract::BackendOpenReport::unobserved(
            actingcommand_contract::BackendOpenEntry::Input,
        );
        report.source = actingcommand_contract::BackendOpenSource::Native;
        report.requested = requested.as_str().into();
        report.serial_configured = Some(serial_configured);
        create_touch_backend_for_fenced_input(input)
            .map(|backend| {
                let report = backend.open_report(serial_configured);
                actingcommand_device::OpenedBackend::new(
                    Box::new(DeviceRegistryInputDiagnosticBackend::new(
                        Box::new(backend),
                        requested,
                    )) as Box<dyn InputBackend>,
                    report,
                )
            })
            .map_err(|error| actingcommand_device::observe_open_failure(report, error))
    }

    /// Workflow #515 ACIPB-WIRE (`contracts/device-binding.md`, "The ACIPB backends"): the input
    /// of a bound Android handset through its InputBridge module, opened by its handshake (the
    /// self-check, then one session's hello, `ping` and `capabilities`). Workflow #515 FREE-TOUCH:
    /// a gesture binds no application, and since 0.12.185 nothing checks the window it presses on
    /// (`contracts/application-lifecycle.md`, "The foreground gate"). Its failures name their cause
    /// (`acipb_problem`) and land on the code it names (`RuntimeHostError::execution`). Fix round
    /// 1: the idle time its hello gave is kept for the host's admission of each gesture
    /// ([`Self::acipb_idle_timeout`]).
    fn open_acipb_input(
        &self,
        input: TouchBackendConfig,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        let serial = input
            .target
            .serial
            .clone()
            .unwrap_or_else(|| DeviceSerial::new(input.target.adb_arg(), input.target.label()));
        let source =
            actingcommand_device::InputBridgeSource::new(input.adb_config.adb_path.clone(), serial)
                .with_clock(Arc::clone(&self.acipb_clock));
        let touch = actingcommand_device::open_acipb_touch(source, input.adb_config)?;
        self.endpoint().acipb_idle_timeout = Some(touch.idle_timeout);
        let mut opened = touch.opened;
        opened.backend = Box::new(DeviceRegistryInputDiagnosticBackend::new(
            opened.backend,
            TouchBackendChoice::Acipb,
        ));
        Ok(opened)
    }

    /// Workflow #515 ACIPB-WIRE fix round 1: the idle time the hello of this binding's last ACIPB
    /// touch open gave, from memory; `None` before any.
    fn acipb_idle_timeout(&self) -> Option<Duration> {
        self.endpoint().acipb_idle_timeout
    }

    /// Since 0.12.206: what the paired Nemu input keeps of its command's time for the final lift, by
    /// the two times its session is opened with; `None` for another touch.
    fn nemu_lift_reserve(&self) -> Option<Duration> {
        let endpoint = self.endpoint();
        let input = &endpoint.input;
        (input.requested == TouchBackendChoice::NemuIpc).then(|| {
            input
                .maatouch_config
                .shutdown_timeout
                .min(input.adb_config.command_timeout)
        })
    }

    /// Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The input"): the
    /// input of an iOS handset bound by its key (`binding`), opened after one read-only `acib
    /// hid-probe`, sharing the entry's touch state. An unbound one is refused as every unbound
    /// handset is; a registration that names no source knows no `acib` (`acib_missing`).
    fn open_ios_input(
        &self,
        binding: Option<KeyedHandsetBinding>,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        let binding = binding.ok_or_else(|| unbound_handset_refusal(HostLocation::OpenInput))?;
        let Some(source) = self.ios_capture.as_ref() else {
            let mut report = actingcommand_contract::BackendOpenReport::unobserved(
                actingcommand_contract::BackendOpenEntry::Input,
            );
            report.source = actingcommand_contract::BackendOpenSource::Native;
            report.requested = actingcommand_contract::ACIB_TOUCH_BACKEND.into();
            return Err(actingcommand_device::observe_open_failure(
                report,
                DeviceError::transient("acib hid-probe failed: acib_missing")
                    .with_ios_input_failure(actingcommand_device::IosInputFailure::of(
                        actingcommand_device::IosInputProblem::AcibMissing,
                    )),
            ));
        };
        actingcommand_device::open_acib_touch(
            source,
            binding.device_key().as_str(),
            Arc::clone(&self.ios_touch),
        )
    }

    /// The key of this iOS handset, for a read of its screen. Any other entry is refused; an
    /// unbound handset as every unbound handset is.
    fn ios_screen_binding(&self) -> DeviceResult<KeyedHandsetBinding> {
        let Some(binding) = self.endpoint().ios_binding() else {
            return Err(DeviceError::transient(
                "only an iOS handset has a screen acib reads",
            ));
        };
        binding
            .ok_or_else(|| unbound_handset_refusal(ContractLocation::ObserveForegroundApplication))
    }

    /// Since 0.12.196 (`contracts/device-binding.md`, "An iOS handset", "The orientation before an
    /// input"): the orientation of this iOS handset's interface for a frame of `width` x `height`,
    /// by one read-only `acib orientation`, its reading kept for that frame's input; over USB alone
    /// for an input of a person's window (`usb_only`). Refused as [`Self::ios_screen_binding`].
    fn observe_ios_orientation(
        &self,
        width: u32,
        height: u32,
        usb_only: bool,
    ) -> DeviceResult<actingcommand_device::IosFrameOrientation> {
        let binding = self.ios_screen_binding()?;
        let Some(source) = self.ios_capture.as_ref() else {
            // No reading is left for an input, and none was before: nothing was read.
            return Ok(actingcommand_device::IosFrameOrientation::Unread(
                actingcommand_device::IosFrontUnknown::of(
                    actingcommand_device::IosFrontProblem::AcibMissing,
                ),
            ));
        };
        actingcommand_device::observe_acib_orientation(
            source,
            binding.device_key().as_str(),
            (width, height),
            &self.ios_touch,
            usb_only,
        )
    }

    /// Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The application in
    /// front"): whether the configured application is in front of this iOS handset for a frame of
    /// `width` x `height`, by one read-only `acib front`; since 0.12.196 no input asks it and it
    /// leaves no reading for one. Refused as [`Self::ios_screen_binding`].
    fn observe_ios_front(
        &self,
        width: u32,
        height: u32,
    ) -> DeviceResult<actingcommand_device::IosFront> {
        let binding = self.ios_screen_binding()?;
        let Some(source) = self.ios_capture.as_ref() else {
            return Ok(actingcommand_device::IosFront::Unknown(
                actingcommand_device::IosFrontUnknown::of(
                    actingcommand_device::IosFrontProblem::AcibMissing,
                ),
            ));
        };
        actingcommand_device::observe_acib_front(
            source,
            binding.device_key().as_str(),
            &self.application_id(),
            (width, height),
            &self.ios_touch,
        )
    }

    /// Workflow #479 G3 (`contracts/device-binding.md`, "An iOS handset", "The application in
    /// front"): whether `application_id` is in front of this iOS handset bound by `binding`, of
    /// either shape (`observe_acib_application_front`), in the device layer's own answers; no `acib`
    /// known is no answer. It leaves no reading for an input.
    fn ios_application_front(
        &self,
        binding: &KeyedHandsetBinding,
        application_id: &str,
    ) -> DeviceResult<actingcommand_device::IosFront> {
        let Some(source) = self.ios_capture.as_ref() else {
            return Ok(actingcommand_device::IosFront::Unknown(
                actingcommand_device::IosFrontUnknown::of(
                    actingcommand_device::IosFrontProblem::AcibMissing,
                ),
            ));
        };
        actingcommand_device::observe_acib_application_front(
            source,
            binding.device_key().as_str(),
            application_id,
            &self.ios_touch,
        )
    }

    /// Workflow #437 LADDER-FRONT (0.12.205): [`Self::ios_application_front`] of the configured
    /// application, for who tells one that is not in front from no answer. Refused as
    /// [`Self::ios_screen_binding`].
    fn observe_ios_application_front(&self) -> DeviceResult<actingcommand_device::IosFront> {
        let binding = self.ios_screen_binding()?;
        self.ios_application_front(&binding, &self.application_id())
    }

    /// Since 0.12.205 (`contracts/live-view.md`, "An iPhone's window"): whether this iOS handset is
    /// plugged in now, by one read-only `acib devices`. Refused as [`Self::ios_screen_binding`].
    fn observe_ios_cable(&self) -> DeviceResult<actingcommand_device::IosCable> {
        let binding = self.ios_screen_binding()?;
        match self.ios_capture.as_ref() {
            Some(source) => {
                actingcommand_device::observe_acib_cable(source, binding.device_key().as_str())
            }
            None => Ok(actingcommand_device::IosCable::Unread(acib_missing())),
        }
    }

    /// Since 0.12.205 (the same section): whether this iOS handset streams its screen now, by one
    /// read-only `acib hid-probe --usb-only`. Refused as [`Self::ios_screen_binding`].
    fn observe_ios_screen_stream(&self) -> DeviceResult<actingcommand_device::IosScreenStream> {
        let binding = self.ios_screen_binding()?;
        match self.ios_capture.as_ref() {
            Some(source) => actingcommand_device::observe_acib_screen_stream(
                source,
                binding.device_key().as_str(),
            ),
            None => Ok(actingcommand_device::IosScreenStream::Unread(acib_missing())),
        }
    }

    /// The capture configuration an open uses: the bound endpoint's, with the binding's index,
    /// after the CAP-IDX port check (a refusal is observed as a failed capture open).
    fn capture_for_open(&self, reader: &InstanceStateReader) -> DeviceResult<CaptureBackendConfig> {
        let (capture, port_check) = {
            let endpoint = self.endpoint();
            endpoint.require_bound(HostLocation::OpenCapture)?;
            (endpoint.capture.clone(), endpoint.nemu_port_check())
        };
        if let Some(port_check) = port_check {
            port_check.verify(reader).map_err(|error| {
                actingcommand_device::observe_open_failure(capture_open_report(&capture), error)
            })?;
        }
        Ok(capture)
    }

    fn open_capture(
        &self,
        memory: Option<&actingcommand_device::FrameMemoryBudget>,
        reader: &InstanceStateReader,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
        // Workflow #479 F-3a: an iOS handset's capture is `acib`'s, whatever stand-ins its
        // registration holds: bound, one `acib screenshot` child per frame; unbound, what an
        // unbound handset answers.
        let ios = self.endpoint().ios_binding();
        if let Some(binding) = ios {
            return self.open_ios_capture(binding);
        }
        let capture = self.capture_for_open(reader)?;
        let report = capture_open_report(&capture);
        actingcommand_device::create_capture_backend_with_memory(capture, memory)
            .map(|selected| {
                let report = selected.open_report();
                actingcommand_device::OpenedBackend::new(
                    Box::new(selected) as Box<dyn CaptureBackend>,
                    report,
                )
            })
            .map_err(|error| actingcommand_device::observe_open_failure(report, error))
    }

    /// Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): the capture of an
    /// iOS handset bound by its key (`binding`), one `acib screenshot` child per frame from the
    /// registration's source; it holds nothing between frames, so this open takes no frame. An
    /// unbound one is refused as every unbound handset is; a registration that names no source
    /// knows no `acib` (`acib_missing`).
    fn open_ios_capture(
        &self,
        binding: Option<KeyedHandsetBinding>,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
        let binding = binding.ok_or_else(|| unbound_handset_refusal(HostLocation::OpenCapture))?;
        let source = self.ios_capture.as_ref().ok_or_else(|| {
            DeviceError::fatal("acib screenshot gave no frame: acib_missing")
                .with_ios_capture_failure(actingcommand_device::IosCaptureFailure::of(
                    actingcommand_device::IosCaptureProblem::AcibMissing,
                ))
        })?;
        Ok(actingcommand_device::open_acib_screen_capture(
            source,
            binding.device_key().as_str(),
        ))
    }

    /// The console's read-only scrcpy stream, through the adb and target of the application's
    /// commands, independent of its capture. Only an explicit window can ask for a bound Android
    /// handset. Take its target and check the binding under the same lock: a replacement between
    /// the view's check and its keeper's open must never direct the open to the new device.
    fn open_display_stream(
        &self,
        expected: Option<&ResolvedAdbEndpoint>,
        settings: &DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<OpenedDisplayStream>, DisplayStreamOpenFailure> {
        let target = {
            let endpoint = self.endpoint();
            let Some(bound) = endpoint.state.bound() else {
                return Ok(None);
            };
            // The host owns the current accepted emulator name (bind_observed_endpoint);
            // the provider keeps the discovery's original name. Match the entire binding
            // with that one host-owned member supplied by the pin.
            if let Some(expected) = expected
                && expected != bound
                && !expected.discovered_binding().is_some_and(|binding| {
                    endpoint
                        .state
                        .clone()
                        .with_instance_name(binding.instance_name())
                        .bound()
                        == Some(expected)
                })
            {
                return Ok(None);
            }
            if let Some(handset) = bound.handset() {
                let Some(binding) = handset.binding() else {
                    return Ok(None);
                };
                if expected.is_none()
                    || endpoint.application_target.connect
                    || endpoint.application_target.serial.as_ref() != Some(binding.serial())
                {
                    return Ok(None);
                }
            }
            endpoint.application_target.clone()
        };
        actingcommand_device::open_scrcpy_display_stream(
            self.application_adb.clone(),
            target,
            settings,
            stopped,
        )
        .map(Some)
    }

    fn open_nemu_session(
        &self,
        memory: Option<&actingcommand_device::FrameMemoryBudget>,
        reads: &NemuOpenReads<'_>,
    ) -> DeviceResult<Option<actingcommand_device::OpenedBackend<NemuSessionBackends>>> {
        // Same pending guard as `open_input` / `open_capture`: a paired session is opened on
        // the bound target only, with the binding's index after the same CAP-IDX port check.
        let (input, capture, port_check, source, resolved, version) = {
            let endpoint = self.endpoint();
            if endpoint.input.requested != TouchBackendChoice::NemuIpc {
                return Ok(None);
            }
            endpoint.require_bound(HostLocation::OpenNemuSession)?;
            (
                endpoint.input.clone(),
                endpoint.capture.clone(),
                endpoint.nemu_port_check(),
                endpoint.application_state_source(),
                endpoint.resolved_nemu_app_index,
                endpoint.nemu_manager_version,
            )
        };
        if let Some(port_check) = port_check {
            // #503: a port check that does not pass names its step and how long it took.
            let started = std::time::Instant::now();
            port_check.verify(reads.instance_state).map_err(|error| {
                let error = error.with_paired_open_step(
                    actingcommand_device::PairedOpenStep::PortCheck,
                    started.elapsed(),
                    Some(self.application_id()),
                    Some(i64::from(port_check.instance_index)),
                );
                actingcommand_device::observe_open_failure(nemu_pair_open_report(), error)
            })?;
        }
        // #402 HS-3 (design HS-M §4.1): the file's index wins; without one the index resolved
        // before holds until a rebinding (#402 HS-5b, HS3-4: only a rebinding drops it; the
        // application stopping or starting does not), else `MuMuManager` is read once.
        let app_index = match (self.nemu_app_index, resolved) {
            (Some(index), _) | (None, Some(index)) => index,
            (None, None) => {
                let index = self
                    .resolve_nemu_app_index(source, &capture, reads.application_state)
                    .map_err(|error| {
                        actingcommand_device::observe_open_failure(nemu_pair_open_report(), error)
                    })?;
                self.endpoint().resolved_nemu_app_index = Some(index);
                index
            }
        };
        let application = NemuApplicationTarget::new(&self.application_id(), app_index)?;
        // #503 NEMU-VER: the version the Nemu input requires is the installation's, read once
        // for the binding; a later paired open reads nothing until a rebinding.
        if version.is_none() {
            let version = self
                .read_manager_version(&capture, input.adb_config.command_timeout, reads)
                .map_err(|error| {
                    actingcommand_device::observe_open_failure(nemu_pair_open_report(), error)
                })?;
            self.endpoint().nemu_manager_version = Some(version);
        }
        (reads.open)(
            capture,
            application,
            NemuInputConfig {
                command_timeout: input.adb_config.command_timeout,
                shutdown_timeout: input.maatouch_config.shutdown_timeout,
                tap_hold: input.maatouch_config.tap_hold,
                // Since 0.12.190: its keys and its texts go out through the instance's adb, the
                // one its application commands run on.
                adb: input.adb_config,
                target: input.target,
            },
            memory,
        )
        .map_err(|error| actingcommand_device::observe_open_failure(nemu_pair_open_report(), error))
        .map(|mut pair| {
            pair.backend.input = Box::new(DeviceRegistryInputDiagnosticBackend::new(
                pair.backend.input,
                TouchBackendChoice::NemuIpc,
            ));
            Some(pair)
        })
    }

    /// #402 HS-3 (design HS-M §4.1 item 2): the application index of a paired open whose
    /// configuration names none, from one bounded `control -v <index> app info -pkg <package>`
    /// read through `source`: `running` is the main application's index, and so is `stopped`
    /// (#402 HS-5b, design `model-hs5.md` §4.3: the index is the MuMu clone's, whether the
    /// application runs or not, and a paired session without the application's display takes
    /// the main display); `not_installed`, a read that gave no answer and one that answered
    /// another document refuse the open, the problem named on the error
    /// (`nemu_app_index_problem`). A handset is refused before anything is read.
    fn resolve_nemu_app_index(
        &self,
        source: ApplicationStateSource,
        capture: &CaptureBackendConfig,
        reader: &ApplicationStateReader,
    ) -> DeviceResult<NemuAppIndex> {
        let refused = |problem: NemuAppIndexProblem, message: String| {
            DeviceError::fatal(message)
                .with_diagnostic(DeviceErrorCategory::Protocol, HostLocation::OpenNemuSession)
                .with_nemu_app_index_problem(problem)
        };
        let (mumu_manager_path, instance_index) = match source {
            ApplicationStateSource::Binding {
                mumu_manager_path,
                instance_index,
            } => (mumu_manager_path, instance_index),
            ApplicationStateSource::Capture => {
                actingcommand_device::nemu_application_state_source(capture).map_err(|error| {
                    error.with_nemu_app_index_problem(NemuAppIndexProblem::InfoUnavailable)
                })?
            }
            ApplicationStateSource::Handset => {
                return Err(refused(
                    NemuAppIndexProblem::InfoUnavailable,
                    "Nemu application index unresolved: a handset has no MuMuManager, which is never read for it".to_owned(),
                ));
            }
        };
        let application_id = self.application_id();
        match reader(
            mumu_manager_path.as_path(),
            instance_index,
            application_id.as_str(),
        ) {
            Ok(MumuApplicationState::Running | MumuApplicationState::Stopped) => {
                NemuAppIndex::try_from(RESOLVED_NEMU_APP_INDEX)
            }
            Ok(MumuApplicationState::NotInstalled) => Err(refused(
                NemuAppIndexProblem::PackageNotInstalled,
                format!(
                    "Nemu application index unresolved: MuMuManager reports package {application_id} not installed on MuMu instance {instance_index}",
                ),
            )),
            Err(error) => {
                let problem = actingcommand_device::application_state_read_problem(&error);
                Err(error.with_nemu_app_index_problem(problem))
            }
        }
    }

    /// #503 NEMU-VER (`contracts/device-binding.md`, "Backends"): the `MuMuManager version` of the
    /// installation a paired open of `capture` resolves, read through `reads` and bounded by
    /// `timeout` (the instance's adb command timeout), when the Nemu input accepts it. A read whose
    /// answer it cannot use is read again, unless the read passed its bound or answered a version
    /// below the floor: after the waits of [`MANAGER_VERSION_READ_WAITS`] on the Runtime clock,
    /// three reads in all. The last failure names the step as before (`manager_version_failed`,
    /// past its bound `manager_version_timeout`) with the time of all its reads, its problem, its
    /// exit code and how many reads were made. A failure that is no read (a capture that resolves
    /// no installation) is the open's as before: read once and named by no step.
    fn read_manager_version(
        &self,
        capture: &CaptureBackendConfig,
        timeout: Duration,
        reads: &NemuOpenReads<'_>,
    ) -> DeviceResult<MumuManagerVersion> {
        let started = std::time::Instant::now();
        let mut waits = MANAGER_VERSION_READ_WAITS.iter();
        let mut attempts = 1_u32;
        loop {
            let error = match (reads.manager_version)(capture, timeout) {
                Ok(version) => return Ok(version),
                Err(error) => error,
            };
            let Some(failure) = error.manager_version_failure() else {
                return Err(error);
            };
            match waits.next() {
                Some(wait) if failure.problem.read_again() => {
                    reads.clock.pause(*wait);
                    attempts += 1;
                }
                _ => {
                    return Err(error
                        .with_manager_version_failure(ManagerVersionFailure {
                            attempts,
                            ..failure
                        })
                        .with_paired_open_step(
                            actingcommand_device::PairedOpenStep::ManagerVersion,
                            started.elapsed(),
                            Some(self.application_id()),
                            capture.nemu.instance_id.map(i64::from),
                        ));
                }
            }
        }
    }

    /// #402 HS-3: the index the entry's last paired open resolved, while its touch backend is
    /// Nemu IPC and the resolution holds (`resolved_nemu_app_index`).
    fn resolved_nemu_app_index(&self) -> Option<u32> {
        let endpoint = self.endpoint();
        if endpoint.input.requested != TouchBackendChoice::NemuIpc {
            return None;
        }
        endpoint.resolved_nemu_app_index.map(NemuAppIndex::index)
    }

    fn control_application(
        &self,
        witness: &FencedWrite,
        action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        // Workflow #479 IOS-APP: an iOS handset's application commands are `acib`'s, whatever
        // stand-ins its registration holds; an Android one's take the adb path below.
        let ios = self.endpoint().ios_binding();
        if let Some(binding) = ios {
            return self.control_ios_application(binding, witness, action);
        }
        let application_target = {
            let endpoint = self.endpoint();
            endpoint.require_bound(HostLocation::ControlApplication)?;
            endpoint.application_target.clone()
        };
        let serial = application_target.adb_arg();
        let adb = Adb::new(self.application_adb.clone());
        adb.ensure_device(&serial, application_target.connect)?;
        // Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
        // handset"): an Android handset's commands run under its application's Android user; an
        // emulator's are the commands of before, byte for byte (the stop, half a second, the
        // launch for a restart).
        adb.control_application(
            witness,
            &serial,
            &self.application_id(),
            self.android_handset_application(),
            action,
        )
    }

    /// Workflow #479 IOS-APP (`contracts/device-binding.md`, "An iOS handset", "The application
    /// commands"): `action` on the configured application (its bundle) of an iOS handset bound by
    /// its key (`binding`), through the registration's `acib`: `acib launch --via appservice`,
    /// `acib stop --via appservice --signal kill`, a restart a stop then a launch (Workflow #479
    /// IOS-APPSVC-RT, 0.12.131). An unbound one is refused as every unbound
    /// handset is; a registration that names no source knows no `acib` (`acib_missing`).
    fn control_ios_application(
        &self,
        binding: Option<KeyedHandsetBinding>,
        witness: &FencedWrite,
        action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        let binding =
            binding.ok_or_else(|| unbound_handset_refusal(HostLocation::ControlApplication))?;
        let Some(source) = self.ios_capture.as_ref() else {
            return Err(
                DeviceError::transient("acib application command failed: acib_missing")
                    .with_ios_application_failure(actingcommand_device::IosApplicationFailure::of(
                        actingcommand_device::IosApplicationProblem::AcibMissing,
                    )),
            );
        };
        // Workflow #479 IOS-RUN (the coordinator's ruling: a press not known to have ended is
        // settled only by a restart of the application): a stop that succeeded, then a launch that
        // succeeded, settle it, whether as one restart or as two commands. A restart is sent as its
        // stop, then its launch, so its stop counts even when its launch fails.
        let key = binding.device_key().as_str();
        let application_id = self.application_id();
        let steps: &[ApplicationLifecycleAction] = match action {
            ApplicationLifecycleAction::Restart => &[
                ApplicationLifecycleAction::Stop,
                ApplicationLifecycleAction::Launch,
            ],
            ApplicationLifecycleAction::Launch => &[ApplicationLifecycleAction::Launch],
            ApplicationLifecycleAction::Stop => &[ApplicationLifecycleAction::Stop],
        };
        for step in steps {
            actingcommand_device::control_acib_application(
                source,
                witness,
                key,
                &application_id,
                *step,
            )?;
            match step {
                ApplicationLifecycleAction::Stop => self.ios_touch.application_stopped(),
                ApplicationLifecycleAction::Launch => self.ios_touch.application_launched(),
                ApplicationLifecycleAction::Restart => {}
            }
        }
        Ok(())
    }

    /// The ADB baseline probe: the bound endpoint's `ensure_device` with a connect attempt
    /// allowed (a freshly started emulator answers `adb connect` a few seconds after the
    /// vendor reports it running). A handset on USB has no `adb connect` (Workflow #398 RD-1b,
    /// model-398 §3.1): its probe never attempts one. No session is opened.
    fn probe_adb_baseline(&self) -> DeviceResult<()> {
        // Workflow #479 IOS-RUN: an iOS handset has no ADB baseline, so a bound one has nothing to
        // wait for (as a provider without one); its captures and its gate reach it through `acib`.
        if let Some(binding) = self.endpoint().ios_binding() {
            return ios_no_adb_baseline(binding.as_ref());
        }
        let (application_target, connect_allowed) = {
            let endpoint = self.endpoint();
            endpoint.require_bound(HostLocation::ProbeAdbBaseline)?;
            (
                endpoint.application_target.clone(),
                endpoint.handset().is_none(),
            )
        };
        Adb::new(self.application_adb.clone())
            .ensure_device(&application_target.adb_arg(), connect_allowed)
            .map(|_| ())
    }

    fn probe_adb_baseline_until(
        &self,
        deadline: std::time::Instant,
        stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<()> {
        // Workflow #479 IOS-RUN: as `probe_adb_baseline`.
        if let Some(binding) = self.endpoint().ios_binding() {
            return ios_no_adb_baseline(binding.as_ref());
        }
        let (application_target, connect_allowed) = {
            let endpoint = self.endpoint();
            endpoint.require_bound(HostLocation::ProbeAdbBaseline)?;
            (
                endpoint.application_target.clone(),
                endpoint.handset().is_none(),
            )
        };
        Adb::new(self.application_adb.clone())
            .ensure_device_until(
                &application_target.adb_arg(),
                connect_allowed,
                deadline,
                stopped,
            )
            .map(|_| ())
    }

    /// Since 0.12.205: the same probe of a discovery-bound entry at `adb_port`, the port the vendor's
    /// tool reports for its emulator, on the entry's own host and adb, whether the entry is bound to
    /// that port, to another or to none. The entry is not changed.
    fn probe_reported_adb_until(
        &self,
        adb_port: u16,
        deadline: std::time::Instant,
        stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<()> {
        let application_target = {
            let endpoint = self.endpoint();
            if endpoint.state.discovered_binding().is_none() {
                return Err(DeviceError::fatal(
                    "reported ADB port probe unavailable: the instance was registered explicitly, without MuMuManager discovery",
                )
                .with_diagnostic(
                    DeviceErrorCategory::Protocol,
                    HostLocation::EmulatorControlBinding,
                )
                .with_diagnostic_context(
                    "execution_backend_registry",
                    HostLocation::ProbeAdbBaseline,
                    DeviceErrorSensitivity::Sensitive,
                ));
            }
            DeviceTarget {
                port: adb_port,
                ..endpoint.application_target.clone()
            }
        };
        Adb::new(self.application_adb.clone())
            .ensure_device_until(&application_target.adb_arg(), true, deadline, stopped)
            .map(|_| ())
    }

    /// The ADB baseline query of the application in front (the switch before a run, the idle
    /// check, an external step, `ForegroundView`; no input since 0.12.185): same bound-endpoint
    /// guard as `control_application`, then one read-only `dumpsys` query; only a failed query
    /// re-checks the transport (Workflow #191 E1). No session is opened; a Nemu paired
    /// session, when one is open, is not consulted.
    fn observe_foreground_application(&self) -> DeviceResult<ForegroundApplicationObservation> {
        // Workflow #479 G3 (`contracts/device-binding.md`, "An iOS handset", "The application in
        // front"): an iOS handset has no Android foreground; a bound one answers its assigned
        // application in front when `acib front` answers `in_front` of it, of either shape
        // (`observe_acib_application_front`), and none otherwise (`not_in_front`,
        // `unknown`, a press not known to have ended, no `acib` known), so the switch before a run
        // takes the front as unknown then. A child whose end cannot be confirmed is the error.
        // Workflow #437 LADDER-FRONT: who must tell those answers apart asks
        // `observe_ios_application_front` itself.
        let ios = self.endpoint().ios_binding();
        if let Some(binding) = ios {
            ios_no_adb_baseline(binding.as_ref())?;
            let application_id = self.application_id();
            let in_front = match binding {
                Some(binding) => matches!(
                    self.ios_application_front(&binding, &application_id)?,
                    actingcommand_device::IosFront::InFront(_)
                ),
                None => false,
            };
            return Ok(ForegroundApplicationObservation {
                foreground: in_front.then(|| application_id.clone()),
                foreground_user: None,
                assigned: application_id,
                assigned_user: None,
            });
        }
        let application_target = {
            let endpoint = self.endpoint();
            endpoint.require_bound(ContractLocation::ObserveForegroundApplication)?;
            endpoint.application_target.clone()
        };
        let serial = application_target.adb_arg();
        let adb = Adb::new(self.application_adb.clone());
        let foreground = adb.foreground_package(&serial, application_target.connect)?;
        Ok(android_foreground_observation(
            foreground,
            &self.application_id(),
            self.android_handset_application(),
        ))
    }

    /// Workflow #515 FOCUS-READ (`contracts/application-lifecycle.md`, "The foreground gate"): the
    /// window focus of each display, through the bound endpoint and the adb of
    /// [`Self::observe_foreground_application`] (an emulator's `HOST:PORT`, one connect allowed when
    /// the query fails; a bound handset's serial, never a connect), one read-only `dumpsys` query.
    /// No session is opened and nothing is written. An iOS handset, an unbound handset and a
    /// pending endpoint are refused as every adb operation of the entry is (`require_bound`).
    fn observe_window_focus(&self) -> DeviceResult<Vec<actingcommand_contract::DisplayFocusView>> {
        let application_target = {
            let endpoint = self.endpoint();
            endpoint.require_bound(ContractLocation::ObserveWindowFocus)?;
            endpoint.application_target.clone()
        };
        Adb::new(self.application_adb.clone())
            .window_focus(&application_target.adb_arg(), application_target.connect)
    }

    /// Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"): the adb and the target the
    /// entry's own application commands use, which an external runner is handed: the adb's path
    /// as the registration gives it and the target's adb argument (the serial, else
    /// `HOST:PORT`). `None` while the endpoint is pending, and for an iOS handset and an unbound
    /// handset, which no adb reaches.
    fn external_runner_device(
        &self,
    ) -> Option<actingcommand_execution_kernel::ExternalRunnerDevice> {
        let endpoint = self.endpoint();
        if endpoint.state.bound().is_none()
            || matches!(
                endpoint.handset(),
                Some(HandsetEndpoint::Unbound | HandsetEndpoint::Ios(_))
            )
        {
            return None;
        }
        Some(actingcommand_execution_kernel::ExternalRunnerDevice {
            adb_path: self.application_adb.adb_path.clone(),
            address: endpoint.application_target.adb_arg(),
        })
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.1): the serial of a bound handset and the adb it
    /// is reached through; `None` for an emulator and for a handset the private binding file
    /// binds no device to.
    fn bound_handset(&self) -> Option<(DeviceSerial, AdbConfig)> {
        let endpoint = self.endpoint();
        match endpoint.handset() {
            Some(HandsetEndpoint::Bound(binding)) => {
                Some((binding.serial().clone(), self.application_adb.clone()))
            }
            // Workflow #479 F-2: an iOS handset has no serial, and no adb reaches it.
            Some(HandsetEndpoint::Unbound | HandsetEndpoint::Ios(_)) | None => None,
        }
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.3): one `adb -s <serial> reconnect` of a bound
    /// handset's transport. Any other instance is refused before adb runs.
    fn reconnect_handset(&self) -> DeviceResult<()> {
        let Some((serial, _)) = self.bound_handset() else {
            return Err(DeviceError::fatal(
                "only a bound handset's transport is reconnected",
            ));
        };
        Adb::new(self.application_adb.clone()).reconnect(serial.adb_arg())
    }

    /// Workflow #398 RD-5b (model-398 v1.1 §7.1-§7.3): `work` with the device-state shell of a
    /// bound handset (`adb -s <serial> shell ...` through the entry's adb, RD-5a's closed sets
    /// only) and the entry's application id; `false` for an emulator and for a handset the
    /// private binding file binds no device to, which get no command.
    fn with_handset_state(
        &self,
        work: &mut dyn FnMut(&mut dyn DeviceStateShell, &str),
    ) -> DeviceResult<bool> {
        let target = {
            let endpoint = self.endpoint();
            match endpoint.handset() {
                Some(HandsetEndpoint::Bound(_)) => endpoint.application_target.clone(),
                // Workflow #479 F-2: an iOS handset gets no adb device-state command.
                Some(HandsetEndpoint::Unbound | HandsetEndpoint::Ios(_)) | None => {
                    return Ok(false);
                }
            }
        };
        let adb = Adb::new(self.application_adb.clone());
        let mut shell = AdbDeviceStateShell::new(&adb, &target);
        work(&mut shell, &self.application_id());
        Ok(true)
    }
}

/// Workflow #398 RD-2 (model-398 v1.1 §4.1): the registry's device-link watch, one
/// `adb track-devices` process read as the link state of each bound handset by its alias. The
/// serials stay here; the watch's events name aliases only.
struct RegistryLinkWatch {
    process: AdbTrackDevices,
    lists: HandsetLists,
    /// The time the handsets' adb has for one command (its `command_timeout`).
    first_list_within: Duration,
}

/// The watched handsets, and what one watch's lists say of them.
struct HandsetLists {
    handsets: Vec<(String, DeviceSerial)>,
    /// How many lines the last list left out.
    skipped_lines: usize,
    /// The list whose left-out lines were told first.
    told: Option<DeviceLinkWatchEvent>,
}

impl HandsetLists {
    fn new(handsets: Vec<(String, DeviceSerial)>) -> Self {
        Self {
            handsets,
            skipped_lines: 0,
            told: None,
        }
    }

    /// The next event of `list`: its links; or, when it leaves out more lines than the list before
    /// it, how many, its links then being the next event ([`Self::told`]). A device adb lists oddly
    /// is in every list, so it is told once and not with each.
    fn event_of(&mut self, list: &TrackedDevices) -> DeviceLinkWatchEvent {
        let links = DeviceLinkWatchEvent::Links(
            self.handsets
                .iter()
                .map(|(alias, serial)| (alias.clone(), list.state_of(serial)))
                .collect(),
        );
        let before = std::mem::replace(&mut self.skipped_lines, list.skipped_lines());
        if self.skipped_lines <= before {
            return links;
        }
        self.told = Some(links);
        DeviceLinkWatchEvent::LinesSkipped(self.skipped_lines)
    }
}

impl DeviceLinkWatch for RegistryLinkWatch {
    fn next_event(&mut self) -> DeviceLinkWatchEvent {
        if let Some(links) = self.lists.told.take() {
            return links;
        }
        match self.process.next_event() {
            TrackDevicesEvent::List(list) => self.lists.event_of(&list),
            TrackDevicesEvent::Ended => DeviceLinkWatchEvent::Ended,
            TrackDevicesEvent::ProtocolInvalid => DeviceLinkWatchEvent::ProtocolInvalid,
        }
    }

    fn first_list_within(&self) -> Duration {
        self.first_list_within
    }

    fn stopper(&self) -> Arc<dyn DeviceLinkWatchStop> {
        Arc::new(RegistryLinkWatchStop(self.process.stopper()))
    }
}

/// Ends the registry's `adb track-devices` process.
struct RegistryLinkWatchStop(Arc<TrackDevicesStopper>);

impl DeviceLinkWatchStop for RegistryLinkWatchStop {
    fn stop(&self) -> DeviceResult<()> {
        self.0.stop()
    }
}

/// The only [`ExecutionBackendProvider`]: every instance the daemon configured, real or
/// fixture, behind one alias set, one vision provider and one discovery surface.
///
/// Workflow #513 B1-0 (the coordinator's shape): the alias map is behind its own lock and each
/// entry is shared (`Arc`). A reader takes the lock only to take its entry (or the entries) and
/// lets it go before it uses one, so no device work, and no entry's own endpoint lock, is ever
/// taken under it: the map's lock is a leaf. The registry's assembly (`&mut self`) changes the
/// map, and (Workflow #513 B1-1b) [`InstanceRegistry::register_staged`] adds one entry built
/// outside the lock; since 0.12.200 [`InstanceRegistry::replace_registered`] puts one in another's
/// place.
pub struct ExecutionBackendRegistry {
    entries: Mutex<BTreeMap<String, Arc<RegistryEntry>>>,
    vision_provider: Option<Arc<dyn RecognitionVisionProvider>>,
    discovery: Option<DiscoverySpec>,
    /// The bounded `info -v <index>` read: `read_instance_state` and the CAP-IDX port check.
    instance_state_reader: InstanceStateReader,
    /// The start and the stop of an emulator (`control_instance`).
    emulator_controller: EmulatorController,
    /// #402 HS-3: the bounded `app info -pkg` read of a paired open without a configured index.
    application_state_reader: ApplicationStateReader,
    /// #503 NEMU-VER: the bounded `version` read of a paired open of a binding that read none.
    manager_version_reader: ManagerVersionReader,
    /// #503 NEMU-VER: the Runtime clock the waits between those reads run on (the system's until
    /// the host's is handed over, `with_runtime_clock`).
    clock: Arc<dyn RuntimeClock>,
    /// #402 HS-3: the paired Nemu open.
    nemu_session_opener: NemuSessionOpener,
}

/// The production `info -v <index>` read.
fn mumu_instance_state_reader() -> InstanceStateReader {
    Arc::new(actingcommand_device::read_instance_state)
}

/// The production start and stop of an emulator.
fn mumu_emulator_controller() -> EmulatorController {
    Arc::new(actingcommand_device::control_instance)
}

/// #402 HS-3: the production `control -v <index> app info -pkg <package>` read.
fn mumu_application_state_reader() -> ApplicationStateReader {
    Arc::new(actingcommand_device::read_application_state)
}

/// #503 NEMU-VER: the production `MuMuManager version` read of the Nemu input.
fn nemu_manager_version_reader() -> ManagerVersionReader {
    Arc::new(actingcommand_device::read_nemu_input_version)
}

/// #402 HS-3: the production paired Nemu open.
fn nemu_session_opener() -> NemuSessionOpener {
    Arc::new(NemuIpcSession::open)
}

impl ExecutionBackendRegistry {
    /// A registry of real instances only, without vision or discovery; it must not be empty.
    pub fn new(
        registrations: impl IntoIterator<Item = ExecutionBackendRegistration>,
    ) -> RuntimeHostResult<Self> {
        let mut registry = Self {
            entries: Mutex::new(BTreeMap::new()),
            vision_provider: None,
            discovery: None,
            instance_state_reader: mumu_instance_state_reader(),
            emulator_controller: mumu_emulator_controller(),
            application_state_reader: mumu_application_state_reader(),
            manager_version_reader: nemu_manager_version_reader(),
            clock: Arc::new(SystemRuntimeClock::new()),
            nemu_session_opener: nemu_session_opener(),
        };
        for registration in registrations {
            registry.register(registration)?;
        }
        if registry.entries_mut().is_empty() {
            return Err(RuntimeHostError::fatal(
                HostCode::EmptyExecutionBackendRegistry,
                HostLocation::BuildExecutionBackendRegistry,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(registry)
    }

    /// The single owner of backend assembly: registers every instance once under one
    /// alias / instance-id rule (`duplicate_instance_alias` / `duplicate_instance_id`),
    /// routes real and fixture instances, injects the vision provider once and keeps the
    /// discovery surface. Opens are wrapped once, with `observe_open_failure`.
    pub fn from_assembly(assembly: ProviderAssembly) -> RuntimeHostResult<Self> {
        let ProviderAssembly {
            instances,
            vision,
            discovery,
        } = assembly;
        let mut registry = Self {
            entries: Mutex::new(BTreeMap::new()),
            vision_provider: vision.map(|spec| spec.provider),
            discovery,
            instance_state_reader: mumu_instance_state_reader(),
            emulator_controller: mumu_emulator_controller(),
            application_state_reader: mumu_application_state_reader(),
            manager_version_reader: nemu_manager_version_reader(),
            clock: Arc::new(SystemRuntimeClock::new()),
            nemu_session_opener: nemu_session_opener(),
        };
        for spec in instances {
            registry.register_spec(spec)?;
        }
        Ok(registry)
    }

    /// Adds one real registration under the same duplicate-alias and duplicate-id rules as
    /// `from_assembly`.
    pub fn register(
        &mut self,
        registration: ExecutionBackendRegistration,
    ) -> RuntimeHostResult<()> {
        self.register_spec(InstanceSpec::real(registration))
    }

    fn register_spec(&mut self, spec: InstanceSpec) -> RuntimeHostResult<()> {
        // #402 HS-3: Nemu touch without `nemu_app_index` registers; its paired open resolves the
        // index (`ExecutionBackendEntry::resolve_nemu_app_index`).
        let InstanceSpec {
            alias,
            instance_id,
            mode,
        } = spec;
        if self.entries_mut().contains_key(&alias) {
            return Err(RuntimeHostError::fatal(
                HostCode::DuplicateInstanceAlias,
                HostLocation::BuildExecutionBackendRegistry,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        if self
            .entries_mut()
            .values()
            .any(|entry| entry.instance_id() == instance_id)
        {
            return Err(RuntimeHostError::fatal(
                HostCode::DuplicateInstanceId,
                HostLocation::BuildExecutionBackendRegistry,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        let entry = match mode {
            InstanceMode::Real(registration) => {
                RegistryEntry::Real(Box::new(ExecutionBackendEntry::new(*registration)?))
            }
            #[cfg(feature = "fixture-backends")]
            InstanceMode::Fixture(fixture) => {
                RegistryEntry::Fixture(fixtures::FixtureEntry::new(instance_id, fixture))
            }
        };
        self.entries_mut().insert(alias, Arc::new(entry));
        Ok(())
    }

    /// The alias map while the registry is assembled (`&mut self`), with no lock to take. Every
    /// writer of the map is here and copies plain values in, so a panic cannot leave it
    /// half-changed: a poisoned map is used as it is.
    fn entries_mut(&mut self) -> &mut BTreeMap<String, Arc<RegistryEntry>> {
        self.entries
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The alias map under its lock, held only to copy out of it (the type's documentation). A
    /// reader never panics under it and no writer changes it but `&mut self`, so a poisoned map
    /// is read as it is.
    fn entries(&self) -> MutexGuard<'_, BTreeMap<String, Arc<RegistryEntry>>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The registered entry of `instance_alias`, if any; the map's lock is let go before it is
    /// used.
    fn registered(&self, instance_alias: &str) -> Option<Arc<RegistryEntry>> {
        self.entries().get(instance_alias).map(Arc::clone)
    }

    /// Every registered entry, in alias order; the map's lock is let go before any is used.
    fn registered_entries(&self) -> Vec<(String, Arc<RegistryEntry>)> {
        self.entries()
            .iter()
            .map(|(alias, entry)| (alias.clone(), Arc::clone(entry)))
            .collect()
    }

    pub fn with_vision_provider(
        mut self,
        vision_provider: Arc<dyn RecognitionVisionProvider>,
    ) -> Self {
        self.vision_provider = Some(vision_provider);
        self
    }

    /// #503 NEMU-VER: the Runtime clock the waits between a paired open's reads of `MuMuManager
    /// version` run on: the host's own, handed over at the provider startup
    /// (`ProviderStartup::runtime_clock`), or a test's.
    pub fn with_runtime_clock(mut self, clock: Arc<dyn RuntimeClock>) -> Self {
        self.clock = clock;
        self
    }

    /// #503 NEMU-VER tests: replaces the `MuMuManager version` read with a fake.
    #[cfg(test)]
    pub(crate) fn with_manager_version_reader(
        mut self,
        reader: impl Fn(&CaptureBackendConfig, Duration) -> DeviceResult<MumuManagerVersion>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.manager_version_reader = Arc::new(reader);
        self
    }

    /// CAP-IDX tests: replaces the `info -v <index>` read with a fake.
    #[cfg(test)]
    pub(crate) fn with_instance_state_reader(
        mut self,
        reader: impl Fn(&Path, u16) -> DeviceResult<InstanceState> + Send + Sync + 'static,
    ) -> Self {
        self.instance_state_reader = Arc::new(reader);
        self
    }

    /// Tests of an emulator renumbered: replaces the vendor tool's start and stop with a fake, which
    /// runs nothing.
    #[cfg(test)]
    pub(crate) fn with_emulator_controller(
        mut self,
        controller: impl Fn(
            &Path,
            u16,
            EmulatorInstanceAction,
            Duration,
        ) -> EmulatorControlResult<EmulatorControlOutcome>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.emulator_controller = Arc::new(controller);
        self
    }

    /// #402 HS-3 tests: replaces the `control -v <index> app info -pkg <package>` read with a
    /// fake.
    #[cfg(test)]
    pub(crate) fn with_application_state_reader(
        mut self,
        reader: impl Fn(&Path, u16, &str) -> DeviceResult<MumuApplicationState> + Send + Sync + 'static,
    ) -> Self {
        self.application_state_reader = Arc::new(reader);
        self
    }

    /// #402 HS-3 tests: replaces the paired Nemu open with a fake, which opens no device.
    #[cfg(test)]
    pub(crate) fn with_nemu_session_opener(
        mut self,
        opener: impl Fn(
            CaptureBackendConfig,
            NemuApplicationTarget,
            NemuInputConfig,
            Option<&actingcommand_device::FrameMemoryBudget>,
        )
            -> DeviceResult<actingcommand_device::OpenedBackend<NemuSessionBackends>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.nemu_session_opener = Arc::new(opener);
        self
    }

    /// CAP-IDX tests: the capture configuration `open_capture` would open a real entry with,
    /// after its port check; no backend is created.
    #[cfg(test)]
    pub(crate) fn capture_for_open(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<CaptureBackendConfig> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.capture_for_open(&self.instance_state_reader),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::fatal(
                "a fixture simulation instance has no capture configuration",
            )),
        }
    }

    fn entry(&self, instance_alias: &str) -> DeviceResult<Arc<RegistryEntry>> {
        self.registered(instance_alias)
            .ok_or_else(|| DeviceError::fatal("execution backend instance is not registered"))
    }

    /// #503 EMU-UNSTOP: the discovery binding of a real entry, which names its MuMu index and its
    /// installation's vendor command line; `None` for an entry without one (an explicit entry, a
    /// fixture, an alias not registered).
    fn emulator_binding(
        &self,
        instance_alias: &str,
    ) -> Option<actingcommand_execution_kernel::DiscoveredInstanceBinding> {
        match &*self.registered(instance_alias)? {
            RegistryEntry::Real(entry) => entry.endpoint().state.discovered_binding().cloned(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => None,
        }
    }
}

/// Workflow #513 B1-1b (the coordinator's shape: the interface is the host's, the
/// execution kernel's `ExecutionBackendProvider` is unchanged): the backend table's registration
/// of one instance while the Runtime runs, beside the kernel's view of the same table. The
/// daemon's provider offers it at its start (`ProviderStartup::offer_instance_registry`); a host
/// given none applies no change of an instance.
pub trait InstanceRegistry: Send + Sync {
    /// Builds `spec`'s entry under the start's registration rules (one alias, one instance id
    /// in the table; the registration's own checks) and resolves it as the kernel would resolve
    /// it, registering nothing: the instance is in no table until [`Self::register_staged`].
    fn stage_instance(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance>;

    /// Registers an instance [`Self::stage_instance`] built, under the same rules checked again.
    fn register_staged(&self, staged: StagedInstance) -> RuntimeHostResult<()>;

    /// One run of the table's own discovery surface (the start's `DiscoverySpec`): binds,
    /// rebinds, registers and records nothing.
    fn discover_for_change(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>>;

    /// Workflow #513 B1-3a: takes the entry of `alias`, whose instance id is `instance_id`, out
    /// of the table, as a start of a configuration without it never registers it; its session
    /// was closed before. An alias the table does not hold with that id is the Runtime's own
    /// failure.
    fn retire_registered(&self, alias: &str, instance_id: InstanceId) -> RuntimeHostResult<()>;

    /// Workflow #513 B1-4: the application of the entry of `alias`, whose instance id is
    /// `instance_id`, becomes `application_id`, as a start of a configuration that names it registers
    /// it; nothing else of the entry changes and nothing is opened. Its session was closed before, so
    /// the next one opens with the new application. An alias the table does not hold with that id,
    /// an entry that has no application (a fixture) and an application the registration refuses are
    /// the Runtime's own failures, as is every call on a table that takes no such change.
    fn set_application(
        &self,
        alias: &str,
        instance_id: InstanceId,
        application_id: &str,
    ) -> RuntimeHostResult<()> {
        let _ = (alias, instance_id, application_id);
        Err(entry_not_held())
    }

    /// Workflow #513, an emulator renumbered and (hot slice 6) a handset bound anew (since 0.12.200):
    /// [`Self::stage_instance`] of the entry a changed file, or a changed row of the private binding
    /// file, gives an instance the table holds under `spec`'s alias and id: built under the
    /// registration's own checks and resolved, nothing registered; the entry held stays the one in use
    /// until [`Self::replace_registered`]. An instance the table does not hold so is an error, as is
    /// every call on a table that takes no such change.
    fn stage_replacement(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        let _ = spec;
        Err(entry_not_held())
    }

    /// Since 0.12.200: the entry [`Self::stage_replacement`] built takes the whole place of the one the
    /// table holds under its alias and id, in one move: what a start of the file registers, nothing the
    /// entry before had read or held in memory of its device (the clone index and the vendor tool's
    /// version of its paired opens, the clock of its phone) kept. Its session was closed before and
    /// nothing is opened. An instance the table does not hold so, and one staged by another table, are
    /// the Runtime's own failures, as is every call on a table that takes no such change.
    fn replace_registered(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        let _ = staged;
        Err(entry_not_held())
    }

    /// Check all replacements in alias order, or commit all of them under one table lock.
    /// A registry that cannot do both refuses the preview as well as the apply.
    fn replace_registered_group(
        &self,
        staged: &[StagedInstance],
        dry_run: bool,
    ) -> RuntimeHostResult<()> {
        let _ = (staged, dry_run);
        Err(entry_not_held())
    }
}

/// The failure of a change of an entry the table does not hold as the caller names it.
fn entry_not_held() -> RuntimeHostError {
    RuntimeHostError::fatal(
        SharedCode::ExecutionBackendRegistryIncomplete,
        HostLocation::BuildExecutionBackendRegistry,
        RuntimeErrorCode::RuntimeHalted,
    )
}

/// Workflow #513 B1-1b: an instance [`InstanceRegistry::stage_instance`] built and did not
/// register: its alias, its id, the kernel's resolution of it and the entry to register.
pub struct StagedInstance {
    alias: String,
    instance_id: InstanceId,
    resolved: ResolvedExecutionInstance,
    entry: Option<Arc<RegistryEntry>>,
}

impl StagedInstance {
    pub fn alias(&self) -> &str {
        &self.alias
    }

    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    /// The kernel's resolution of the instance once it is registered.
    pub fn resolved(&self) -> &ResolvedExecutionInstance {
        &self.resolved
    }

    /// Tests: an instance a test's table staged, which holds no entry of this registry.
    #[cfg(test)]
    pub(crate) fn for_test(
        alias: impl Into<String>,
        instance_id: InstanceId,
        resolved: ResolvedExecutionInstance,
    ) -> Self {
        Self {
            alias: alias.into(),
            instance_id,
            resolved,
            entry: None,
        }
    }
}

/// Workflow #513 B1-1b: the start's registration rules for one more entry of `entries`: its
/// alias and its instance id in no entry yet (`duplicate_instance_alias`,
/// `duplicate_instance_id`, as `ExecutionBackendRegistry::from_assembly` refuses them).
fn refuse_registered(
    entries: &BTreeMap<String, Arc<RegistryEntry>>,
    alias: &str,
    instance_id: InstanceId,
) -> RuntimeHostResult<()> {
    if entries.contains_key(alias) {
        return Err(RuntimeHostError::fatal(
            HostCode::DuplicateInstanceAlias,
            HostLocation::BuildExecutionBackendRegistry,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    if entries
        .values()
        .any(|entry| entry.instance_id() == instance_id)
    {
        return Err(RuntimeHostError::fatal(
            HostCode::DuplicateInstanceId,
            HostLocation::BuildExecutionBackendRegistry,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    Ok(())
}

/// The refusal of a discovery on a registry without a discovery surface.
fn discovery_unsupported() -> Box<InstanceDiscoveryFailure> {
    Box::new(InstanceDiscoveryFailure {
        code: SharedCode::InstanceDiscoveryUnavailable.as_str(),
        error: DeviceError::fatal("instance discovery unsupported by this provider")
            .with_diagnostic(
                DeviceErrorCategory::Protocol,
                ContractLocation::InstanceDiscoveryUnsupported,
            )
            .with_diagnostic_context(
                "execution_backend_registry",
                ContractLocation::DiscoverInstances,
                DeviceErrorSensitivity::Sensitive,
            ),
    })
}

/// The entry of `spec`, built under the registration's own checks and resolved, in no table yet.
fn build_staged(spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
    let InstanceSpec {
        alias,
        instance_id,
        mode,
    } = spec;
    let entry = match mode {
        InstanceMode::Real(registration) => {
            RegistryEntry::Real(Box::new(ExecutionBackendEntry::new(*registration)?))
        }
        #[cfg(feature = "fixture-backends")]
        InstanceMode::Fixture(fixture) => {
            RegistryEntry::Fixture(fixtures::FixtureEntry::new(instance_id, fixture))
        }
    };
    let resolved = match &entry {
        RegistryEntry::Real(entry) => entry.resolve(),
        #[cfg(feature = "fixture-backends")]
        RegistryEntry::Fixture(fixture) => fixture.resolve(),
    };
    Ok(StagedInstance {
        alias,
        instance_id,
        resolved,
        entry: Some(Arc::new(entry)),
    })
}

/// Whether `entries` hold the instance `instance_id` as `alias`.
fn holds(
    entries: &BTreeMap<String, Arc<RegistryEntry>>,
    alias: &str,
    instance_id: InstanceId,
) -> bool {
    entries
        .get(alias)
        .is_some_and(|entry| entry.instance_id() == instance_id)
}

impl InstanceRegistry for ExecutionBackendRegistry {
    fn stage_instance(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        refuse_registered(&self.entries(), spec.alias(), spec.instance_id())?;
        build_staged(spec)
    }

    fn register_staged(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        let StagedInstance {
            alias,
            instance_id,
            entry,
            ..
        } = staged;
        // A staged instance of another table holds no entry of this one.
        let entry = entry.ok_or_else(entry_not_held)?;
        let mut entries = self.entries();
        refuse_registered(&entries, &alias, instance_id)?;
        entries.insert(alias, entry);
        Ok(())
    }

    fn discover_for_change(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        match &self.discovery {
            Some(discovery) => discovery.discover(),
            None => Err(discovery_unsupported()),
        }
    }

    fn retire_registered(&self, alias: &str, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let mut entries = self.entries();
        if !holds(&entries, alias, instance_id) {
            return Err(entry_not_held());
        }
        entries.remove(alias);
        Ok(())
    }

    fn stage_replacement(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        if !holds(&self.entries(), spec.alias(), spec.instance_id()) {
            return Err(entry_not_held());
        }
        build_staged(spec)
    }

    fn replace_registered(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        let StagedInstance {
            alias,
            instance_id,
            entry,
            ..
        } = staged;
        // A staged instance of another table holds no entry of this one.
        let entry = entry.ok_or_else(entry_not_held)?;
        let mut entries = self.entries();
        if !holds(&entries, &alias, instance_id) {
            return Err(entry_not_held());
        }
        entries.insert(alias, entry);
        Ok(())
    }

    fn replace_registered_group(
        &self,
        staged: &[StagedInstance],
        dry_run: bool,
    ) -> RuntimeHostResult<()> {
        if staged.is_empty() || staged.windows(2).any(|pair| pair[0].alias >= pair[1].alias) {
            return Err(entry_not_held());
        }
        let mut entries = self.entries();
        let mut replacements = Vec::with_capacity(staged.len());
        for member in staged {
            let entry = member.entry.as_ref().ok_or_else(entry_not_held)?;
            if entry.instance_id() != member.instance_id
                || !holds(&entries, member.alias(), member.instance_id)
            {
                return Err(entry_not_held());
            }
            replacements.push((member.alias.clone(), Arc::clone(entry)));
        }
        if !dry_run {
            for (alias, entry) in replacements {
                entries.insert(alias, entry);
            }
        }
        Ok(())
    }

    fn set_application(
        &self,
        alias: &str,
        instance_id: InstanceId,
        application_id: &str,
    ) -> RuntimeHostResult<()> {
        match self.registered(alias).as_deref() {
            Some(RegistryEntry::Real(entry)) if entry.instance_id == instance_id => {
                entry.set_application(application_id)
            }
            _ => Err(entry_not_held()),
        }
    }
}

/// The capability table of an entry with these backends: the registry's own rows of `input`
/// and `capture`, merged with the provider's rows when the entry has an admitted profile. #402
/// HS-2: computed at registration and again at every backend switch.
fn entry_capability_profile(
    input: TouchBackendChoice,
    capture: CaptureBackendChoice,
    provider: Option<&EmulatorCapabilityProfile>,
    handset: Option<&HandsetEndpoint>,
) -> RuntimeHostResult<EmulatorCapabilityProfile> {
    // Workflow #479 F-2 fix round 1: a handset whose device system has no backend in this build
    // has the table of no backend, whatever stand-ins its registration holds.
    let capabilities = match handset
        .map(HandsetEndpoint::system)
        .filter(|system| *system == actingcommand_contract::DeviceSystem::Ios)
    {
        Some(system) => device_system_capability_profile(system)?,
        None => capability_profile(input, capture)?,
    };
    match provider {
        Some(provider) => merge_capability_profile(&capabilities, provider),
        None => Ok(capabilities),
    }
}

/// Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): the capability
/// table of a handset of the device system `system`: every row this build has no backend of
/// unsupported and unavailable, its source the device system (`device_system:<system>`) and its
/// failure semantics why. Workflow #479 F-3a: an iOS handset's frame row is implemented by
/// `acib_screen_capture`, not verified, as every implemented row of the registry's own. Workflow
/// #479 IOS-APP: and its three application rows by `acib_application_lifecycle`, not verified.
fn device_system_capability_profile(
    system: actingcommand_contract::DeviceSystem,
) -> RuntimeHostResult<EmulatorCapabilityProfile> {
    let invalid = |_| {
        RuntimeHostError::fatal(
            HostCode::ExecutionCapabilityProfileInvalid,
            HostLocation::BuildExecutionBackendRegistry,
            RuntimeErrorCode::RuntimeHalted,
        )
    };
    let source = format!("device_system:{}", system.as_str());
    let evidence = EmulatorCapability::ALL
        .into_iter()
        .map(|capability| {
            if capability == EmulatorCapability::CaptureFrame
                && system == actingcommand_contract::DeviceSystem::Ios
            {
                return EmulatorCapabilityEvidence::new(
                    capability,
                    EmulatorCapabilityAvailability::Unverified,
                    "Implementation selected: one acib screenshot child per frame, from the install root's tools\\acib.exe, for the observations and a run's frames, each frame carrying its geometry (a monitor is refused). Version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.",
                    actingcommand_device::CaptureBackendName::AcibScreenCapture.as_str(),
                )?
                .with_implementation(EmulatorCapabilityImplementation::Supported);
            }
            // Workflow #479 IOS-RUN: its coordinate inputs and its reset, one acib child each.
            if matches!(
                capability,
                EmulatorCapability::InputTap
                    | EmulatorCapability::InputLongTap
                    | EmulatorCapability::InputSwipe
                    | EmulatorCapability::InputSegmentedSwipe
                    | EmulatorCapability::InputReset
            ) && system == actingcommand_contract::DeviceSystem::Ios
            {
                return EmulatorCapabilityEvidence::new(
                    capability,
                    EmulatorCapabilityAvailability::Unverified,
                    "Implementation selected: one acib child per input from the install root's tools\\acib.exe (tap, long-tap, swipe, drag; the reset release), on the frame and the interface orientation acib orientation read right before it; opened by a read-only acib hid-probe; no key or text. Version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.",
                    actingcommand_contract::ACIB_TOUCH_BACKEND,
                )?
                .with_implementation(EmulatorCapabilityImplementation::Supported);
            }
            if matches!(
                capability,
                EmulatorCapability::ApplicationLaunch
                    | EmulatorCapability::ApplicationStop
                    | EmulatorCapability::ApplicationRestart
            ) && system == actingcommand_contract::DeviceSystem::Ios
            {
                return EmulatorCapabilityEvidence::new(
                    capability,
                    EmulatorCapabilityAvailability::Unverified,
                    "Implementation selected: one acib child per command, from the install root's tools\\acib.exe: acib launch --via appservice, acib stop --via appservice --signal kill, a restart a stop then a launch (a stop that leaves the application running fails). Version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.",
                    IOS_APPLICATION_LIFECYCLE,
                )?
                .with_implementation(EmulatorCapabilityImplementation::Supported);
            }
            EmulatorCapabilityEvidence::new(
                capability,
                EmulatorCapabilityAvailability::Unavailable,
                "This build has no backend of this operation for the instance's device system: it is refused before anything is opened (device_system_backend_missing).",
                source.as_str(),
            )?
            .with_implementation(EmulatorCapabilityImplementation::Unsupported)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(invalid)?;
    EmulatorCapabilityProfile::new(
        "runtime.execution_backend_registry",
        EmulatorVersionEvidence::Unavailable {
            reason: EmulatorVersionUnavailableReason::NotProbed,
        },
        evidence,
    )
    .map_err(invalid)
}

/// Records implementation/configuration only; this path never opens or probes a backend.
///
/// HS-4 (#402, design §4.4): the Nemu input performs the tap, the long tap, the swipe, the
/// segmented drags and the reset (`NemuInputSupport`). Workflow #463 KB-1 (0.12.69): `input.key` is
/// supported on `maatouch`, which sends every key it is given, and on `adb_shell_input` and `acipb`,
/// which send the back key alone (`DeviceKey`), as their row's failure semantics say; `minitouch`
/// sends none. The key train's second round: the row reads the inputs that send the key vocabulary
/// alone from `DeviceKey::sent_alone_by`, the list the host's refusal of another key reads, so the
/// two cannot disagree. Since 0.12.190 `nemu_ipc` sends keys and texts through the instance's adb:
/// both rows are supported there and on `maatouch`, and on no other input `input.text`.
fn capability_profile(
    input: TouchBackendChoice,
    capture: CaptureBackendChoice,
) -> RuntimeHostResult<EmulatorCapabilityProfile> {
    let invalid = |_| {
        RuntimeHostError::fatal(
            HostCode::ExecutionCapabilityProfileInvalid,
            HostLocation::BuildExecutionBackendRegistry,
            RuntimeErrorCode::RuntimeHalted,
        )
    };
    let evidence = EmulatorCapability::ALL.into_iter().map(|capability| {
        let (supported, source) = match capability {
            EmulatorCapability::InputTap | EmulatorCapability::InputLongTap
            | EmulatorCapability::InputSwipe | EmulatorCapability::InputReset =>
                (true, input.as_str()),
            EmulatorCapability::InputSegmentedSwipe => (
                matches!(
                    input,
                    TouchBackendChoice::MaaTouch | TouchBackendChoice::Minitouch
                        | TouchBackendChoice::NemuIpc | TouchBackendChoice::Acipb
                ),
                input.as_str(),
            ),
            EmulatorCapability::InputKey => (
                matches!(input, TouchBackendChoice::MaaTouch | TouchBackendChoice::NemuIpc)
                    || actingcommand_device::DeviceKey::sent_alone_by(input),
                input.as_str(),
            ),
            EmulatorCapability::InputText => (
                matches!(input, TouchBackendChoice::MaaTouch | TouchBackendChoice::NemuIpc),
                input.as_str(),
            ),
            EmulatorCapability::CaptureFrame => (true, capture.as_str()),
            EmulatorCapability::ApplicationLaunch | EmulatorCapability::ApplicationStop
            | EmulatorCapability::ApplicationRestart => (true, "adb_application_lifecycle"),
            EmulatorCapability::InventoryRead | EmulatorCapability::InstanceStatusRead
            | EmulatorCapability::InstanceStart | EmulatorCapability::InstanceStop
            | EmulatorCapability::InstanceRestart | EmulatorCapability::InstanceCreate
            | EmulatorCapability::InstanceClone | EmulatorCapability::InstanceDelete
            | EmulatorCapability::InstanceConfigure | EmulatorCapability::ApplicationControl
            | EmulatorCapability::AdbBridge | EmulatorCapability::SnapshotManage =>
                (false, "execution_backend_registry"),
        };
        let (implementation, availability, refusal) = if supported {
            (EmulatorCapabilityImplementation::Supported, EmulatorCapabilityAvailability::Unverified,
             "Implementation selected; version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.")
        } else {
            (EmulatorCapabilityImplementation::Unsupported, EmulatorCapabilityAvailability::Unavailable,
             "The registered backend does not implement this capability; it must not be executed through this capability claim.")
        };
        // Workflow #463 KB-1: an input that sends the back key alone says which key it sends.
        // Since 0.12.190 the Nemu input says what it sends through adb.
        let refusal = match (capability, input) {
            (EmulatorCapability::InputKey, TouchBackendChoice::NemuIpc) =>
                "Implementation selected: one input keyevent through the instance's adb shell, for the back key (back, on a frame the Runtime captured) and every key given by Android's key code; any other spelling is refused before it is sent (nemu_input_capability_unsupported). Version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.",
            (EmulatorCapability::InputText, TouchBackendChoice::NemuIpc) =>
                "Implementation selected: one input text through the instance's adb shell, for a text of printable ASCII characters; one with any other character, or with the two characters %s, is refused before it is sent (nemu_input_capability_unsupported). Version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.",
            (EmulatorCapability::InputKey, TouchBackendChoice::AdbShellInput) =>
                "Implementation selected for the back key alone (back), as one input keyevent KEYCODE_BACK through adb shell; every other key is refused before it is sent (input_key_unsupported). Version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.",
            // Workflow #515 ACIPB-WIRE: the back key goes the system's way, not ACIPB's session.
            (EmulatorCapability::InputKey, TouchBackendChoice::Acipb) =>
                "Implementation selected for the back key alone (back), as one input keyevent KEYCODE_BACK through adb shell, as adb_shell_input sends it; not yet verified on a phone whose touch is ACIPB. Every other key is refused before it is sent (input_key_unsupported). Version, assets, connection and device availability have not been verified. Execution requires the existing Runtime admission and backend checks.",
            _ => refusal,
        };
        EmulatorCapabilityEvidence::new(capability, availability, refusal, source)?
            .with_implementation(implementation)
    }).collect::<Result<Vec<_>, _>>().map_err(invalid)?;
    EmulatorCapabilityProfile::new(
        "runtime.execution_backend_registry",
        EmulatorVersionEvidence::Unavailable {
            reason: EmulatorVersionUnavailableReason::NotProbed,
        },
        evidence,
    )
    .map_err(invalid)
}

/// Provider id, version and the provider-owned rows (inventory, instance status and
/// lifecycle, instance management, snapshots, ADB bridge) come from the admitted provider
/// profile; input, capture, application lifecycle and application control keep the
/// registry-derived evidence. The result is re-validated as a complete profile.
fn merge_capability_profile(
    registry: &EmulatorCapabilityProfile,
    provider: &EmulatorCapabilityProfile,
) -> RuntimeHostResult<EmulatorCapabilityProfile> {
    let evidence = EmulatorCapability::ALL
        .into_iter()
        .map(|capability| {
            let source = match capability {
                EmulatorCapability::InventoryRead
                | EmulatorCapability::InstanceStatusRead
                | EmulatorCapability::InstanceStart
                | EmulatorCapability::InstanceStop
                | EmulatorCapability::InstanceRestart
                | EmulatorCapability::InstanceCreate
                | EmulatorCapability::InstanceClone
                | EmulatorCapability::InstanceDelete
                | EmulatorCapability::InstanceConfigure
                | EmulatorCapability::SnapshotManage
                | EmulatorCapability::AdbBridge => provider,
                EmulatorCapability::ApplicationControl
                | EmulatorCapability::InputTap
                | EmulatorCapability::InputLongTap
                | EmulatorCapability::InputSwipe
                | EmulatorCapability::InputSegmentedSwipe
                | EmulatorCapability::InputKey
                | EmulatorCapability::InputText
                | EmulatorCapability::InputReset
                | EmulatorCapability::CaptureFrame
                | EmulatorCapability::ApplicationLaunch
                | EmulatorCapability::ApplicationStop
                | EmulatorCapability::ApplicationRestart => registry,
            };
            source.evidence(capability).clone()
        })
        .collect();
    EmulatorCapabilityProfile::new(provider.provider_id(), provider.version().clone(), evidence)
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::ExecutionCapabilityProfileMergeInvalid,
                HostLocation::BuildExecutionBackendRegistry,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
}

impl fmt::Debug for ExecutionBackendRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Workflow #513 B1-1a: the count is read and the map's lock let go before anything is
        // written to the formatter, so the lock is held only to read (the type's rule).
        let instance_count = self.entries().len();
        formatter
            .debug_struct("ExecutionBackendRegistry")
            .field("instance_count", &instance_count)
            .field("vision_provider", &self.vision_provider.is_some())
            .field("discovery", &self.discovery.is_some())
            .finish()
    }
}

impl ExecutionBackendProvider for ExecutionBackendRegistry {
    fn instance_aliases(&self) -> Vec<String> {
        self.entries().keys().cloned().collect()
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        let entry = self.registered(instance_alias)?;
        Some(match &*entry {
            RegistryEntry::Real(entry) => entry.resolve(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(fixture) => fixture.resolve(),
        })
    }

    fn open_input(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.open_input(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(fixture) => Ok(fixture.open_input()),
        }
    }

    fn open_capture(
        &self,
        instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.open_capture(_memory, &self.instance_state_reader),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(fixture) => fixture.open_capture(),
        }
    }

    /// The console's live view, S6: a real entry's stream for the live views; a fixture has none.
    fn open_display_stream(
        &self,
        instance_alias: &str,
        expected: Option<&ResolvedAdbEndpoint>,
        settings: &DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<OpenedDisplayStream>, DisplayStreamOpenFailure> {
        let Some(entry) = self.registered(instance_alias) else {
            return Ok(None);
        };
        match &*entry {
            RegistryEntry::Real(entry) => entry.open_display_stream(expected, settings, stopped),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Ok(None),
        }
    }

    fn open_nemu_session(
        &self,
        instance_alias: &str,
        memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<Option<actingcommand_device::OpenedBackend<NemuSessionBackends>>> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.open_nemu_session(
                memory,
                &NemuOpenReads {
                    instance_state: &self.instance_state_reader,
                    application_state: &self.application_state_reader,
                    manager_version: &self.manager_version_reader,
                    clock: self.clock.as_ref(),
                    open: &self.nemu_session_opener,
                },
            ),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Ok(None),
        }
    }

    /// #402 HS-3: the index a real entry's last paired open resolved (a fixture has no Nemu).
    fn resolved_nemu_app_index(&self, instance_alias: &str) -> Option<u32> {
        match &*self.registered(instance_alias)? {
            RegistryEntry::Real(entry) => entry.resolved_nemu_app_index(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => None,
        }
    }

    /// Workflow #437 MAPP-2a: a real entry's configured `application_id`, from memory (a fixture
    /// has no assigned application).
    fn assigned_application_id(&self, instance_alias: &str) -> Option<String> {
        match &*self.registered(instance_alias)? {
            RegistryEntry::Real(entry) => Some(entry.application_id()),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => None,
        }
    }

    /// Workflow #515 T3: an Android handset entry's Android user, from memory; `None` for an
    /// emulator, an iOS handset and a fixture.
    fn assigned_android_user(&self, instance_alias: &str) -> Option<u32> {
        match &*self.registered(instance_alias)? {
            RegistryEntry::Real(entry) => entry
                .android_handset_application()
                .map(|application| application.user),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => None,
        }
    }

    /// Workflow #515 ACIPB-WIRE fix round 1: a real entry's idle time of its last ACIPB touch
    /// open, from memory; `None` for a fixture and before any such open.
    fn acipb_idle_timeout(&self, instance_alias: &str) -> Option<Duration> {
        match &*self.registered(instance_alias)? {
            RegistryEntry::Real(entry) => entry.acipb_idle_timeout(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => None,
        }
    }

    /// Since 0.12.206: how much of its command's time a real entry's Nemu input keeps for the final
    /// lift, from memory; `None` for another touch and for a fixture.
    fn nemu_lift_reserve(&self, instance_alias: &str) -> Option<Duration> {
        match &*self.registered(instance_alias)? {
            RegistryEntry::Real(entry) => entry.nemu_lift_reserve(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => None,
        }
    }

    fn control_application(
        &self,
        witness: &FencedWrite,
        instance_alias: &str,
        action: ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.control_application(witness, action),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => fixtures::FixtureEntry::control_application(),
        }
    }

    /// Workflow #398 RD-2 (model-398 v1.1 §4.1): one `adb track-devices` process for every
    /// bound handset, through the first one's adb (the installation's); none when the registry
    /// has no bound handset, so an emulator-only configuration runs no watch process. Its first
    /// list may take the time that adb has for one command.
    fn open_device_link_watch(&self) -> DeviceResult<Option<Box<dyn DeviceLinkWatch>>> {
        let mut first_adb = None;
        let mut handsets = Vec::new();
        for (alias, entry) in self.registered_entries() {
            if let Some((serial, adb)) = entry.bound_handset() {
                first_adb.get_or_insert(adb);
                handsets.push((alias, serial));
            }
        }
        let Some(adb) = first_adb else {
            return Ok(None);
        };
        Ok(Some(Box::new(RegistryLinkWatch {
            process: AdbTrackDevices::spawn(&adb.adb_path)?,
            lists: HandsetLists::new(handsets),
            first_list_within: adb.command_timeout,
        })))
    }

    fn reconnect_handset(&self, instance_alias: &str) -> DeviceResult<()> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.reconnect_handset(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::fatal(
                "a fixture instance has no handset transport to reconnect",
            )),
        }
    }

    fn with_handset_state(
        &self,
        instance_alias: &str,
        work: &mut dyn FnMut(&mut dyn DeviceStateShell, &str),
    ) -> DeviceResult<bool> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.with_handset_state(work),
            // A fixture instance is no handset: it gets no device-state command.
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Ok(false),
        }
    }

    /// Workflow #501 S4: a real entry's adb and target (a fixture gives none).
    fn external_runner_device(
        &self,
        instance_alias: &str,
    ) -> Option<actingcommand_execution_kernel::ExternalRunnerDevice> {
        match &*self.registered(instance_alias)? {
            RegistryEntry::Real(entry) => entry.external_runner_device(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => None,
        }
    }

    fn probe_adb_baseline(&self, instance_alias: &str) -> DeviceResult<()> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.probe_adb_baseline(),
            // A fixture has no ADB baseline to wait for.
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Ok(()),
        }
    }

    fn probe_adb_baseline_until(
        &self,
        instance_alias: &str,
        deadline: std::time::Instant,
        stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<()> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.probe_adb_baseline_until(deadline, stopped),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => {
                fixtures::FixtureEntry::probe_adb_baseline_until(deadline, stopped)
            }
        }
    }

    fn probe_reported_adb_until(
        &self,
        instance_alias: &str,
        adb_port: u16,
        deadline: std::time::Instant,
        stopped: &dyn Fn() -> bool,
    ) -> DeviceResult<()> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => {
                entry.probe_reported_adb_until(adb_port, deadline, stopped)
            }
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::fatal(
                "a fixture simulation instance has no emulator whose ADB port could be probed",
            )),
        }
    }

    fn observe_ios_orientation(
        &self,
        instance_alias: &str,
        width: u32,
        height: u32,
        usb_only: bool,
    ) -> DeviceResult<actingcommand_device::IosFrameOrientation> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.observe_ios_orientation(width, height, usb_only),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::transient(
                "a fixture simulation instance has no iOS screen",
            )),
        }
    }

    fn observe_ios_front(
        &self,
        instance_alias: &str,
        width: u32,
        height: u32,
    ) -> DeviceResult<actingcommand_device::IosFront> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.observe_ios_front(width, height),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::transient(
                "a fixture simulation instance has no iOS screen",
            )),
        }
    }

    fn observe_ios_application_front(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::IosFront> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.observe_ios_application_front(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::transient(
                "a fixture simulation instance has no iOS screen",
            )),
        }
    }

    fn observe_ios_cable(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::IosCable> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.observe_ios_cable(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::transient(
                "a fixture simulation instance has no iOS cable",
            )),
        }
    }

    fn observe_ios_screen_stream(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::IosScreenStream> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.observe_ios_screen_stream(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => Err(DeviceError::transient(
                "a fixture simulation instance has no iOS screen",
            )),
        }
    }

    fn observe_foreground_application(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<ForegroundApplicationObservation> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.observe_foreground_application(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => fixtures::FixtureEntry::observe_foreground_application(),
        }
    }

    fn observe_window_focus(
        &self,
        instance_alias: &str,
    ) -> DeviceResult<Vec<actingcommand_contract::DisplayFocusView>> {
        match &*self.entry(instance_alias)? {
            RegistryEntry::Real(entry) => entry.observe_window_focus(),
            #[cfg(feature = "fixture-backends")]
            RegistryEntry::Fixture(_) => fixtures::FixtureEntry::observe_window_focus(),
        }
    }

    /// Drives `MuMuManager control` for a discovery-bound entry only. Explicit (non-discovered)
    /// entries carry no `MuMuManager` path and are refused with `emulator_control_binding`.
    /// No device session is opened or touched here.
    fn control_instance(
        &self,
        instance_alias: &str,
        action: EmulatorInstanceAction,
    ) -> EmulatorControlResult<EmulatorControlOutcome> {
        let refused = |message: &str, stage: Location| {
            EmulatorControlFailure::without_output(
                DeviceError::fatal(message)
                    .with_diagnostic(DeviceErrorCategory::Protocol, stage)
                    .with_diagnostic_context(
                        "execution_backend_registry",
                        ContractLocation::ControlInstance,
                        DeviceErrorSensitivity::Sensitive,
                    ),
                0,
            )
        };
        let registered = self.registered(instance_alias);
        let entry = match registered.as_deref() {
            Some(RegistryEntry::Real(entry)) => entry,
            #[cfg(feature = "fixture-backends")]
            Some(RegistryEntry::Fixture(_)) => {
                return Err(refused(
                    "emulator control unavailable: a fixture simulation instance has no emulator",
                    HostLocation::EmulatorControlBinding.location(),
                ));
            }
            None => {
                return Err(refused(
                    "execution backend instance is not registered",
                    HostLocation::EmulatorControlRegistration.location(),
                ));
            }
        };
        let Some(discovered) = entry.endpoint().state.discovered_binding().cloned() else {
            return Err(refused(
                "emulator control unavailable: the instance was registered explicitly, without MuMuManager discovery, so no MuMuManager executable is bound to it",
                HostLocation::EmulatorControlBinding.location(),
            ));
        };
        (self.emulator_controller)(
            discovered.mumu_manager_path(),
            discovered.instance_index(),
            action,
            mumu_state_wait(action),
        )
    }

    /// Workflow #381 B (review M3): one `info -v <index>` read (bounded by
    /// `MUMU_MANAGER_COMMAND_TIMEOUT`) of a discovery-bound entry, with the same refusals as
    /// `control_instance`. No device session is opened or touched here.
    fn read_instance_state(&self, instance_alias: &str) -> DeviceResult<InstanceState> {
        let refused = |message: &str, stage: Location| {
            DeviceError::fatal(message)
                .with_diagnostic(DeviceErrorCategory::Protocol, stage)
                .with_diagnostic_context(
                    "execution_backend_registry",
                    ContractLocation::ReadInstanceState,
                    DeviceErrorSensitivity::Sensitive,
                )
        };
        let registered = self.registered(instance_alias);
        let entry = match registered.as_deref() {
            Some(RegistryEntry::Real(entry)) => entry,
            #[cfg(feature = "fixture-backends")]
            Some(RegistryEntry::Fixture(_)) => {
                return Err(refused(
                    "emulator state unavailable: a fixture simulation instance has no emulator",
                    HostLocation::EmulatorControlBinding.location(),
                ));
            }
            None => {
                return Err(refused(
                    "execution backend instance is not registered",
                    HostLocation::EmulatorControlRegistration.location(),
                ));
            }
        };
        let Some(discovered) = entry.endpoint().state.discovered_binding().cloned() else {
            return Err(refused(
                "emulator state unavailable: the instance was registered explicitly, without MuMuManager discovery",
                HostLocation::EmulatorControlBinding.location(),
            ));
        };
        (self.instance_state_reader)(discovered.mumu_manager_path(), discovered.instance_index())
    }

    /// Binds a discovery-bound entry to the port the started instance reported (its host is
    /// the one the entry was registered with) or returns it to pending after a stop.
    fn rebind_discovered_endpoint(
        &self,
        instance_alias: &str,
        adb_port: Option<u16>,
    ) -> DeviceResult<()> {
        let refused = |message: &str, stage: Location| {
            DeviceError::fatal(message)
                .with_diagnostic(DeviceErrorCategory::Protocol, stage)
                .with_diagnostic_context(
                    "execution_backend_registry",
                    ContractLocation::RebindDiscoveredEndpoint,
                    DeviceErrorSensitivity::Sensitive,
                )
        };
        let registered = self.registered(instance_alias);
        let entry = match registered.as_deref() {
            Some(RegistryEntry::Real(entry)) => entry,
            #[cfg(feature = "fixture-backends")]
            Some(RegistryEntry::Fixture(_)) => {
                return Err(refused(
                    "endpoint rebinding unavailable: a fixture simulation instance has no emulator",
                    HostLocation::EmulatorControlBinding.location(),
                ));
            }
            None => {
                return Err(refused(
                    "execution backend instance is not registered",
                    HostLocation::EmulatorControlRegistration.location(),
                ));
            }
        };
        let mut endpoint = entry.endpoint();
        let Some(discovered) = endpoint.state.discovered_binding().cloned() else {
            return Err(refused(
                "endpoint rebinding unavailable: the instance was registered explicitly, without MuMuManager discovery",
                HostLocation::EmulatorControlBinding.location(),
            ));
        };
        let host = endpoint.application_target.host.clone();
        match adb_port {
            Some(PENDING_ADB_PORT) => {
                return Err(refused(
                    "endpoint rebinding refused: the started instance reported ADB port 0",
                    HostLocation::AdbEndpointUnresolved.location(),
                ));
            }
            Some(port) => {
                endpoint.set_target(&host, port);
                endpoint.state = ResolvedInstanceEndpoint::Bound(
                    ResolvedAdbEndpoint::new(host, port, false).with_discovered_binding(discovered),
                );
            }
            None => {
                endpoint.set_target(&host, PENDING_ADB_PORT);
                endpoint.state =
                    ResolvedInstanceEndpoint::Pending(PendingAdbEndpoint::new(host, discovered));
            }
        }
        endpoint.bind_capture_index();
        // #402 HS-3 (design HS-M §4.1): a rebinding drops the resolved Nemu application index;
        // the next paired open (the start's preparation) reads it again. #503 NEMU-VER: so it
        // does the `MuMuManager version` the binding's paired open read.
        endpoint.resolved_nemu_app_index = None;
        endpoint.nemu_manager_version = None;
        Ok(())
    }

    /// #402 HS-2 (design HS-M §3.2 step 3.3): a real entry switches its backends under its own
    /// lock (`ExecutionBackendEntry::switch_backends`); a fixture has no device backend to
    /// switch. A refusal of the registration's checks names its code in the device error.
    fn switch_instance_backends(
        &self,
        instance_alias: &str,
        touch: TouchBackendChoice,
        capture: CaptureBackendChoice,
    ) -> DeviceResult<Option<u32>> {
        match self.registered(instance_alias).as_deref() {
            Some(RegistryEntry::Real(entry)) => {
                entry.switch_backends(touch, capture).map_err(|error| {
                    DeviceError::fatal(format!(
                        "backend switch refused by the registration's checks: {}",
                        error.code()
                    ))
                    .with_diagnostic(
                        DeviceErrorCategory::Protocol,
                        HostLocation::SwitchInstanceBackends,
                    )
                })
            }
            #[cfg(feature = "fixture-backends")]
            Some(RegistryEntry::Fixture(_)) => Err(DeviceError::fatal(
                "backend switch unavailable: a fixture simulation instance has no device backends",
            )),
            None => Err(DeviceError::fatal(
                "execution backend instance is not registered",
            )),
        }
    }

    /// On-demand discovery: the same `MuMuManager` resolution as startup, mapped to the
    /// provider view. Binds, rebinds, registers and records nothing.
    fn discover_instances(
        &self,
    ) -> Result<ProviderInstanceDiscovery, Box<InstanceDiscoveryFailure>> {
        let Some(discovery) = &self.discovery else {
            return Err(discovery_unsupported());
        };
        let report = discovery.discover()?;
        Ok(ProviderInstanceDiscovery {
            provider_version: report.version.to_string(),
            instances: report
                .instances
                .into_iter()
                .map(|instance| ProviderDiscoveredInstance {
                    denied_although_started: instance.denied_although_started(),
                    instance_index: instance.instance_index,
                    instance_name: instance.instance_name,
                    adb_host: instance.adb_host,
                    adb_port: instance.adb_port,
                    running: instance.running,
                    android_version: instance.android_version,
                })
                .collect(),
        })
    }

    fn vision_provider(&self) -> Option<Arc<dyn RecognitionVisionProvider>> {
        self.vision_provider.as_ref().map(Arc::clone)
    }

    /// Workflow #511 HOSTDESK-1: where MuMu's host program runs, read only when the registry
    /// holds an instance bound by MuMu discovery (the instances its emulator control drives);
    /// a registry of handsets and fixtures alone has no emulator host and answers `None`.
    fn read_emulator_host(&self) -> Option<actingcommand_contract::EmulatorHostPlacement> {
        let emulator_bound = self
            .registered_entries()
            .iter()
            .any(|(_, entry)| match &**entry {
                RegistryEntry::Real(entry) => entry.endpoint().state.discovered_binding().is_some(),
                #[cfg(feature = "fixture-backends")]
                RegistryEntry::Fixture(_) => false,
            });
        if !emulator_bound {
            return None;
        }
        actingcommand_device::read_mumu_host_placement()
    }

    /// Workflow #511 HOSTDESK-3: one placement of the vendor's host program, for the installation
    /// the registry's discovery-bound instances were discovered through (the vendor command line
    /// their binding names); `None` while the registry holds none, or instances of two
    /// installations (which one's host program to place cannot be told).
    fn place_emulator_host(
        &self,
        request: &actingcommand_device::HostPlacementRequest,
    ) -> Option<actingcommand_device::HostPlacementReport> {
        let installations = self
            .registered_entries()
            .iter()
            .filter_map(|(_, entry)| match &**entry {
                RegistryEntry::Real(entry) => entry
                    .endpoint()
                    .state
                    .discovered_binding()
                    .map(|binding| binding.mumu_manager_path().to_path_buf()),
                #[cfg(feature = "fixture-backends")]
                RegistryEntry::Fixture(_) => None,
            })
            .collect::<std::collections::BTreeSet<PathBuf>>();
        let mut installations = installations.into_iter();
        let (Some(installation), None) = (installations.next(), installations.next()) else {
            return None;
        };
        actingcommand_device::place_mumu_host(&installation, request)
    }

    /// Workflow #511 HOSTDESK-4 (fix round 2): the rule of the withdrawal of the vendor's host
    /// program, while the registry holds an instance bound by the vendor's discovery (as for the
    /// read); `None` without one.
    fn withdraw_emulator_host(&self) -> Option<actingcommand_device::HostWithdrawal> {
        let emulator_bound = self
            .registered_entries()
            .iter()
            .any(|(_, entry)| match &**entry {
                RegistryEntry::Real(entry) => entry.endpoint().state.discovered_binding().is_some(),
                #[cfg(feature = "fixture-backends")]
                RegistryEntry::Fixture(_) => false,
            });
        if !emulator_bound {
            return None;
        }
        actingcommand_device::withdraw_mumu_host()
    }

    /// #503 EMU-UNSTOP: one read of the processes of a discovery-bound entry's MuMu instance, by
    /// the index and the installation (its vendor command line) its binding names; `None` for an
    /// entry without one.
    fn read_instance_processes(
        &self,
        instance_alias: &str,
        stop_sent_unix_ms: Option<u64>,
    ) -> Option<actingcommand_device::InstanceProcessRead> {
        let discovered = self.emulator_binding(instance_alias)?;
        actingcommand_device::read_mumu_instance_processes(
            &actingcommand_device::SystemDesktop,
            discovered.mumu_manager_path(),
            discovered.instance_index(),
            stop_sent_unix_ms,
        )
    }

    /// #503 EMU-UNSTOP: the end of the one emulator process of a discovery-bound entry's MuMu
    /// instance, as the read finds it; `None` for an entry without a discovery binding.
    fn end_instance_process(
        &self,
        instance_alias: &str,
        stop_sent_unix_ms: u64,
    ) -> Option<actingcommand_device::InstanceProcessEnd> {
        let discovered = self.emulator_binding(instance_alias)?;
        actingcommand_device::end_mumu_instance_process(
            &actingcommand_device::SystemDesktop,
            &actingcommand_device::SystemDesktop,
            discovered.mumu_manager_path(),
            discovered.instance_index(),
            stop_sent_unix_ms,
        )
    }
}

/// Completes the diagnostic of every input operation failure a real backend reports without
/// one (Workflow #257 DEVICE-DIAGNOSTIC-v1): category, stage, backend, operation and the
/// registry summary are added only where the producer left them absent.
struct DeviceRegistryInputDiagnosticBackend {
    backend: Box<dyn InputBackend>,
    requested_backend: TouchBackendChoice,
}

impl DeviceRegistryInputDiagnosticBackend {
    fn new(backend: Box<dyn InputBackend>, requested_backend: TouchBackendChoice) -> Self {
        Self {
            backend,
            requested_backend,
        }
    }

    fn run<T>(
        &mut self,
        operation: DeviceLocation,
        execute: impl FnOnce(&mut dyn InputBackend) -> DeviceResult<T>,
    ) -> DeviceResult<T> {
        match execute(self.backend.as_mut()) {
            Ok(value) => Ok(value),
            Err(error) => {
                let producer_complete =
                    error.diagnostic().is_some() && error.diagnostic_context().is_some();
                let error = error
                    .with_diagnostic_if_absent(
                        DeviceErrorCategory::Native,
                        HostLocation::DeviceRegistryInputOperation,
                    )
                    .with_diagnostic_context_if_absent(
                        self.requested_backend.as_str(),
                        operation,
                        DeviceErrorSensitivity::Sensitive,
                    );
                let error = if producer_complete {
                    error
                } else {
                    error.with_diagnostic_message(
                        DeviceErrorDiagnosticMessage::DeviceRegistryInputOperationFailed,
                    )
                };
                Err(error)
            }
        }
    }
}

impl InputBackend for DeviceRegistryInputDiagnosticBackend {
    fn take_backend_open_observations(
        &mut self,
    ) -> Vec<actingcommand_device::BackendOpenObservation> {
        self.backend.take_backend_open_observations()
    }

    fn selection_context(&self) -> Option<actingcommand_device::InputSelectionContext> {
        self.backend.selection_context()
    }

    // Workflow #515 ACIPB-WIRE: the frame the next input rests on reaches the backend it wraps.
    fn rest_on(&mut self, frame: Option<actingcommand_device::InputFrameShape>) {
        self.backend.rest_on(frame);
    }

    // Since 0.12.206: the screen read, and a gesture on the screen it is told, reach the backend it
    // wraps as such; by the trait's own answer both would be refused.
    fn read_screen(&mut self) -> DeviceResult<actingcommand_device::InputScreenState> {
        self.run(DeviceLocation::InputScreen, |backend| backend.read_screen())
    }

    fn press_on_screen(
        &mut self,
        witness: &FencedWrite,
        action: &actingcommand_contract::InputAction,
        screen: actingcommand_device::InputScreen,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        use actingcommand_contract::InputAction;
        let operation = match action {
            InputAction::Tap { .. } => DeviceLocation::InputTap,
            InputAction::LongTap { .. } => DeviceLocation::InputLongTap,
            InputAction::Swipe { .. } => DeviceLocation::InputSwipe,
            InputAction::SingleTouchDragWithVerticalBrakeV1 { .. }
            | InputAction::SingleTouchDragWithPauseAndBrakeV1 { .. }
            | InputAction::SingleTouchPathDragV1 { .. } => DeviceLocation::SegmentedSwipe,
            InputAction::Key { .. } => DeviceLocation::InputKey,
            InputAction::Text { .. } => DeviceLocation::InputText,
            InputAction::Reset => DeviceLocation::InputReset,
        };
        self.run(operation, |backend| {
            backend.press_on_screen(witness, action, screen, context)
        })
    }

    fn tap(&mut self, witness: &FencedWrite, x: i32, y: i32) -> DeviceResult<()> {
        self.run(DeviceLocation::InputTap, |backend| {
            backend.tap(witness, x, y)
        })
    }

    fn tap_in_frame(
        &mut self,
        witness: &FencedWrite,
        x: i32,
        y: i32,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputTap, |backend| {
            backend.tap_in_frame(witness, x, y, context)
        })
    }

    fn long_tap(
        &mut self,
        witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputLongTap, |backend| {
            backend.long_tap(witness, x, y, duration_ms)
        })
    }

    fn long_tap_in_frame(
        &mut self,
        witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputLongTap, |backend| {
            backend.long_tap_in_frame(witness, x, y, duration_ms, context)
        })
    }

    fn swipe_in_frame(
        &mut self,
        witness: &FencedWrite,
        from: (i32, i32),
        to: (i32, i32),
        duration_ms: u64,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputSwipe, |backend| {
            backend.swipe_in_frame(witness, from, to, duration_ms, context)
        })
    }

    fn swipe(
        &mut self,
        witness: &FencedWrite,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputSwipe, |backend| {
            backend.swipe(witness, x1, y1, x2, y2, duration_ms)
        })
    }

    fn supports_segmented_swipe(&self) -> bool {
        self.backend.supports_segmented_swipe()
    }

    fn segmented_swipe_prepared(
        &mut self,
        witness: &FencedWrite,
        plan: &PreparedSegmentedSwipePlan,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::SegmentedSwipe, |backend| {
            backend.segmented_swipe_prepared(witness, plan)
        })
    }

    fn segmented_swipe_prepared_in_frame(
        &mut self,
        witness: &FencedWrite,
        plan: &PreparedSegmentedSwipePlan,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::SegmentedSwipe, |backend| {
            backend.segmented_swipe_prepared_in_frame(witness, plan, context)
        })
    }

    fn key(&mut self, witness: &FencedWrite, key: &str) -> DeviceResult<()> {
        self.run(DeviceLocation::InputKey, |backend| {
            backend.key(witness, key)
        })
    }

    /// Workflow #463 KB-1: the key with its step's context, as the Nemu input takes it.
    fn key_in_frame(
        &mut self,
        witness: &FencedWrite,
        key: &str,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputKey, |backend| {
            backend.key_in_frame(witness, key, context)
        })
    }

    fn text(&mut self, witness: &FencedWrite, text: &str) -> DeviceResult<()> {
        self.run(DeviceLocation::InputText, |backend| {
            backend.text(witness, text)
        })
    }

    /// Since 0.12.190: the text with its step's context, as the Nemu input takes it.
    fn text_with_check(
        &mut self,
        witness: &FencedWrite,
        text: &str,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputText, |backend| {
            backend.text_with_check(witness, text, context)
        })
    }

    fn reset(&mut self, witness: &FencedWrite) -> DeviceResult<()> {
        self.run(DeviceLocation::InputReset, |backend| backend.reset(witness))
    }

    fn reset_with_check(
        &mut self,
        witness: &FencedWrite,
        context: &actingcommand_device::InputExecutionContext,
    ) -> DeviceResult<()> {
        self.run(DeviceLocation::InputReset, |backend| {
            backend.reset_with_check(witness, context)
        })
    }

    fn close_once(
        &mut self,
        authority: actingcommand_device::DeviceCloseAuthority,
    ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
        self.run(DeviceLocation::InputClose, |backend| {
            backend.close_once(authority)
        })
    }
}

fn validate_alias(alias: &str) -> RuntimeHostResult<()> {
    if actingcommand_contract::validate_instance_alias(alias).is_err() {
        return Err(RuntimeHostError::fatal(
            SharedCode::InvalidInstanceAlias,
            HostLocation::BuildExecutionBackendRegistry,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    Ok(())
}

/// Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
/// handset"): the foreground observation of an instance reached through adb from what the device
/// reported in front (`foreground`). On an Android handset (`handset`) both sides carry their
/// Android user, so the same package under another user is not the instance's application; an
/// emulator's carries none and compares the package alone, as before.
fn android_foreground_observation(
    foreground: Option<actingcommand_device::ForegroundActivity>,
    application_id: &str,
    handset: Option<&HandsetApplication>,
) -> ForegroundApplicationObservation {
    let foreground_user = handset.and(foreground.as_ref().map(|activity| activity.user));
    ForegroundApplicationObservation {
        foreground: foreground.map(|activity| activity.package),
        foreground_user,
        assigned: application_id.to_owned(),
        assigned_user: handset.map(|application| application.user),
    }
}

fn validate_application_id(application_id: &str) -> RuntimeHostResult<()> {
    if application_id.trim().is_empty()
        || application_id.len() > MAX_INSTANCE_ALIAS_BYTES
        || application_id.chars().any(char::is_control)
    {
        return Err(RuntimeHostError::fatal(
            HostCode::InvalidApplicationIdentity,
            HostLocation::BuildExecutionBackendRegistry,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    Ok(())
}

// The input-operation diagnostic wrapper's own criteria, moved here with the wrapper from the
// daemon (Workflow #257 DEVICE-DIAGNOSTIC-v1 / #241 segmented swipe v2).
#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_device::{SegmentedDragAction, SegmentedSwipeAction};

    /// A scheduler-shaped step witness for driving a write method directly.
    fn step_witness() -> FencedWrite {
        let issuer = actingcommand_contract::IdentifierIssuer::new().expect("ids");
        actingcommand_contract::issue_fenced_write(
            actingcommand_contract::LeaseToken::new(
                *issuer.mint_owner_epoch().expect("epoch").transport(),
                *issuer.mint_lease_id().expect("lease").transport(),
                *issuer.mint_instance_id().expect("instance").transport(),
                *issuer.mint_holder_id().expect("holder").transport(),
                100,
            )
            .expect("test step token"),
            1,
            std::num::NonZeroU64::new(1).expect("step"),
            actingcommand_contract::FencedWritePurpose::Business,
        )
    }

    #[derive(Debug, Clone, Copy)]
    enum TestInputOperation {
        Tap,
        LongTap,
        Swipe,
        Key,
        Text,
        Reset,
        Close,
    }

    const TEST_INPUT_OPERATIONS: [TestInputOperation; 7] = [
        TestInputOperation::Tap,
        TestInputOperation::LongTap,
        TestInputOperation::Swipe,
        TestInputOperation::Key,
        TestInputOperation::Text,
        TestInputOperation::Reset,
        TestInputOperation::Close,
    ];

    impl TestInputOperation {
        const fn name(self) -> &'static str {
            match self {
                Self::Tap => "tap",
                Self::LongTap => "long_tap",
                Self::Swipe => "swipe",
                Self::Key => "key",
                Self::Text => "text",
                Self::Reset => "reset",
                Self::Close => "close",
            }
        }

        /// The operation the diagnostic wrapper names for this input (Workflow #378 A2-P).
        const fn location(self) -> DeviceLocation {
            match self {
                Self::Tap => DeviceLocation::InputTap,
                Self::LongTap => DeviceLocation::InputLongTap,
                Self::Swipe => DeviceLocation::InputSwipe,
                Self::Key => DeviceLocation::InputKey,
                Self::Text => DeviceLocation::InputText,
                Self::Reset => DeviceLocation::InputReset,
                Self::Close => DeviceLocation::InputClose,
            }
        }

        fn invoke(self, backend: &mut dyn InputBackend) -> DeviceResult<()> {
            let witness = step_witness();
            match self {
                Self::Tap => backend.tap(&witness, 10, 20),
                Self::LongTap => backend.long_tap(&witness, 10, 20, 30),
                Self::Swipe => backend.swipe(&witness, 10, 20, 30, 40, 50),
                Self::Key => backend.key(&witness, "KEYCODE_HOME"),
                Self::Text => backend.text(&witness, "neutral fixture"),
                Self::Reset => backend.reset(&witness),
                Self::Close => backend.close(),
            }
        }
    }

    struct RecordingInputBackend {
        result: DeviceResult<()>,
        calls: Arc<Mutex<Vec<&'static str>>>,
        segmented_swipe_actions: Arc<Mutex<Vec<SegmentedDragAction>>>,
        supports_segmented_swipe: bool,
    }

    impl RecordingInputBackend {
        fn invoke(&self, operation: &'static str) -> DeviceResult<()> {
            self.calls.lock().expect("input calls").push(operation);
            self.result.clone()
        }
    }

    impl InputBackend for RecordingInputBackend {
        fn tap(&mut self, _witness: &FencedWrite, _x: i32, _y: i32) -> DeviceResult<()> {
            self.invoke("tap")
        }

        fn long_tap(
            &mut self,
            _witness: &FencedWrite,
            _x: i32,
            _y: i32,
            _duration_ms: u64,
        ) -> DeviceResult<()> {
            self.invoke("long_tap")
        }

        fn swipe(
            &mut self,
            _witness: &FencedWrite,
            _x1: i32,
            _y1: i32,
            _x2: i32,
            _y2: i32,
            _duration_ms: u64,
        ) -> DeviceResult<()> {
            self.invoke("swipe")
        }

        fn supports_segmented_swipe(&self) -> bool {
            self.supports_segmented_swipe
        }

        fn segmented_swipe_prepared(
            &mut self,
            _witness: &FencedWrite,
            plan: &PreparedSegmentedSwipePlan,
        ) -> DeviceResult<()> {
            self.segmented_swipe_actions
                .lock()
                .expect("segmented swipe actions")
                .push(plan.action());
            self.invoke("segmented_swipe")
        }

        fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
            self.invoke("key")
        }

        fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
            self.invoke("text")
        }

        fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
            self.invoke("reset")
        }

        fn close_once(
            &mut self,
            _authority: actingcommand_device::DeviceCloseAuthority,
        ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
            self.invoke("close")?;
            Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
                1,
            ))
        }
    }

    struct DiagnosticInputBackendFixture {
        backend: DeviceRegistryInputDiagnosticBackend,
        calls: Arc<Mutex<Vec<&'static str>>>,
        segmented_swipe_actions: Arc<Mutex<Vec<SegmentedDragAction>>>,
    }

    fn diagnostic_input_backend(result: DeviceResult<()>) -> DiagnosticInputBackendFixture {
        diagnostic_input_backend_with(result, TouchBackendChoice::AdbShellInput, false)
    }

    fn diagnostic_input_backend_with(
        result: DeviceResult<()>,
        requested_backend: TouchBackendChoice,
        supports_segmented_swipe: bool,
    ) -> DiagnosticInputBackendFixture {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let segmented_swipe_actions = Arc::new(Mutex::new(Vec::new()));
        DiagnosticInputBackendFixture {
            backend: DeviceRegistryInputDiagnosticBackend::new(
                Box::new(RecordingInputBackend {
                    result,
                    calls: Arc::clone(&calls),
                    segmented_swipe_actions: Arc::clone(&segmented_swipe_actions),
                    supports_segmented_swipe,
                }),
                requested_backend,
            ),
            calls,
            segmented_swipe_actions,
        }
    }

    fn test_segmented_swipe_action() -> SegmentedSwipeAction {
        SegmentedSwipeAction {
            points: [(1095, 355), (105, 357), (105, 257)],
            horizontal_duration_ms: 200,
            corner_hold_ms: 150,
            brake_distance_px: 100,
            brake_duration_ms: 200,
            slope_in: 2,
            slope_out: 0,
        }
    }

    fn native_style_operation_error() -> DeviceError {
        DeviceError::transient(
            "command=\"adb -s 127.0.0.1:16384 shell input tap 10 20\" \
             exit_status=Some(1) stdout=\"fixture stdout line 1\nfixture stdout line 2\" \
             stderr=\"fixture stderr\"",
        )
    }

    // Workflow #257 DEVICE-DIAGNOSTIC-v1: specification criteria for the device wrapper.
    #[test]
    fn device_registry_input_operation_failure_matrix_preserves_error_and_context() {
        for operation in TEST_INPUT_OPERATIONS {
            let original = native_style_operation_error();
            let DiagnosticInputBackendFixture {
                mut backend, calls, ..
            } = diagnostic_input_backend(Err(original.clone()));
            let returned = operation
                .invoke(&mut backend)
                .expect_err("configured operation failure");
            assert_eq!(returned.severity(), original.severity());
            assert_eq!(returned.message(), original.message());
            assert_eq!(
                returned.diagnostic_message(),
                Some("device registry input operation failed")
            );
            assert_eq!(
                returned.is_fallback_eligible(),
                original.is_fallback_eligible()
            );
            let diagnostic = returned.diagnostic().expect("adapter diagnostic");
            assert_eq!(diagnostic.category(), DeviceErrorCategory::Native);
            assert_eq!(
                diagnostic.stage().as_str(),
                "device_registry_input_operation"
            );
            let context = returned
                .diagnostic_context()
                .expect("adapter diagnostic context");
            assert_eq!(context.backend(), "adb_shell_input");
            assert_eq!(context.operation(), operation.location().location());
            assert_eq!(
                context.declared_sensitivity(),
                DeviceErrorSensitivity::Sensitive
            );
            assert_eq!(*calls.lock().expect("input calls"), [operation.name()]);
        }

        let original = DeviceError::transient("producer-owned private input failure")
            .with_diagnostic(
                DeviceErrorCategory::CommandWrite,
                actingcommand_device::codes::DeviceStage::MaatouchStdinWrite.location(),
            )
            .with_diagnostic_context(
                "maatouch",
                actingcommand_device::codes::DeviceLocation::InputSwipe,
                DeviceErrorSensitivity::Internal,
            );
        let DiagnosticInputBackendFixture {
            mut backend, calls, ..
        } = diagnostic_input_backend(Err(original.clone()));
        let returned = TestInputOperation::Reset
            .invoke(&mut backend)
            .expect_err("producer-classified operation failure");
        assert_eq!(returned, original);
        assert_eq!(returned.message(), original.message());
        assert_eq!(returned.diagnostic_message(), None);
        let diagnostic = returned.diagnostic().expect("producer diagnostic");
        assert_eq!(diagnostic.category(), DeviceErrorCategory::CommandWrite);
        assert_eq!(diagnostic.stage().as_str(), "maatouch_stdin_write");
        let context = returned
            .diagnostic_context()
            .expect("producer diagnostic context");
        assert_eq!(context.backend(), "maatouch");
        assert_eq!(context.operation().as_str(), "input_swipe");
        assert_eq!(
            context.declared_sensitivity(),
            DeviceErrorSensitivity::Internal
        );
        assert_eq!(*calls.lock().expect("input calls"), ["reset"]);
    }

    // Test class: specification criterion.
    #[test]
    fn maatouch_write_failure_preserves_typed_diagnostic() {
        let original = DeviceError::transient("Broken pipe (os error 232)").with_diagnostic(
            DeviceErrorCategory::CommandWrite,
            actingcommand_device::codes::DeviceStage::MaatouchStdinWrite.location(),
        );
        let DiagnosticInputBackendFixture {
            mut backend, calls, ..
        } = diagnostic_input_backend_with(
            Err(original.clone()),
            TouchBackendChoice::MaaTouch,
            true,
        );
        let returned = backend
            .swipe(&step_witness(), 10, 20, 30, 40, 50)
            .expect_err("controlled MaaTouch write failure");
        assert_eq!(returned, original);
        assert_eq!(returned.message(), original.message());
        assert_eq!(
            returned.diagnostic().expect("diagnostic").category(),
            DeviceErrorCategory::CommandWrite
        );
        assert_eq!(
            returned.diagnostic().expect("diagnostic").stage().as_str(),
            "maatouch_stdin_write"
        );
        let context = returned.diagnostic_context().expect("context");
        assert_eq!(context.backend(), "maatouch");
        assert_eq!(context.operation().as_str(), "input_swipe");
        assert_eq!(
            context.declared_sensitivity(),
            DeviceErrorSensitivity::Sensitive
        );
        assert_eq!(*calls.lock().expect("input calls"), ["swipe"]);
    }

    // Workflow #241 / DeviceRegistry segmented swipe v2. Specification criterion.
    #[test]
    fn device_registry_input_segmented_capability_matches_inner_backend() {
        for supported in [false, true] {
            let DiagnosticInputBackendFixture { backend, calls, .. } =
                diagnostic_input_backend_with(Ok(()), TouchBackendChoice::MaaTouch, supported);
            assert_eq!(backend.supports_segmented_swipe(), supported);
            assert!(calls.lock().expect("input calls").is_empty());
        }
    }

    // Workflow #241 / DeviceRegistry segmented swipe v2. Specification criterion.
    #[test]
    fn device_registry_input_segmented_swipe_forwards_exact_action() {
        let action = test_segmented_swipe_action();
        let DiagnosticInputBackendFixture {
            mut backend,
            calls,
            segmented_swipe_actions,
        } = diagnostic_input_backend_with(Ok(()), TouchBackendChoice::MaaTouch, true);
        backend
            .segmented_swipe(&step_witness(), action)
            .expect("segmented swipe succeeds");
        assert_eq!(*calls.lock().expect("input calls"), ["segmented_swipe"]);
        assert_eq!(
            *segmented_swipe_actions
                .lock()
                .expect("segmented swipe actions"),
            [SegmentedDragAction::VerticalBrake(action)]
        );
    }

    // Workflow #241 / DeviceRegistry segmented swipe v2. Specification criterion.
    #[test]
    fn device_registry_input_segmented_swipe_failure_preserves_error() {
        let action = test_segmented_swipe_action();
        let original = DeviceError::transient(
            "failed to write segmented swipe to fixture.device:16384: Broken pipe",
        )
        .with_diagnostic(
            DeviceErrorCategory::CommandWrite,
            actingcommand_device::codes::DeviceStage::MaatouchStdinWrite.location(),
        );
        let DiagnosticInputBackendFixture {
            mut backend,
            calls,
            segmented_swipe_actions,
        } = diagnostic_input_backend_with(
            Err(original.clone()),
            TouchBackendChoice::MaaTouch,
            true,
        );
        let returned = backend
            .segmented_swipe(&step_witness(), action)
            .expect_err("segmented swipe failure");
        assert_eq!(returned, original);
        assert_eq!(returned.message(), original.message());
        assert_eq!(
            returned.diagnostic().expect("diagnostic").category(),
            DeviceErrorCategory::CommandWrite
        );
        assert_eq!(
            returned.diagnostic().expect("diagnostic").stage().as_str(),
            "maatouch_stdin_write"
        );
        assert_eq!(
            returned
                .diagnostic_context()
                .expect("context")
                .operation()
                .as_str(),
            "segmented_swipe"
        );
        assert_eq!(*calls.lock().expect("input calls"), ["segmented_swipe"]);
        assert_eq!(
            *segmented_swipe_actions
                .lock()
                .expect("segmented swipe actions"),
            [SegmentedDragAction::VerticalBrake(action)]
        );
    }

    // Since 0.12.198 (`contracts/runtime-config.md`, "The `device_link` section"): what the
    // registry's watch gives of the decoder's lists. A list that leaves out more lines than the one
    // before it is told first by how many, and its links are the next event; one that leaves out as
    // many, fewer or none gives its links alone.
    #[test]
    fn rd2_t1_lines_left_out_of_a_list_are_told_before_its_links_and_not_with_each_list() {
        use actingcommand_contract::DeviceLinkState;
        const PHONE: &str = "neutral.lines-phone";
        const SERIAL: &str = "TESTSERIAL0398";
        let mut lists = HandsetLists::new(vec![(
            PHONE.to_owned(),
            DeviceSerial::handset(SERIAL, PHONE),
        )]);
        for (step, (odd_lines, word, state, told)) in [
            (0, "device", DeviceLinkState::Device, None),
            (1, "device", DeviceLinkState::Device, Some(1)),
            (1, "offline", DeviceLinkState::Offline, None),
            (3, "device", DeviceLinkState::Device, Some(3)),
            (2, "device", DeviceLinkState::Device, None),
            (0, "offline", DeviceLinkState::Offline, None),
            (1, "device", DeviceLinkState::Device, Some(1)),
        ]
        .into_iter()
        .enumerate()
        {
            let payload = format!("{SERIAL}\t{word}\n{}", "no device\n".repeat(odd_lines));
            let list = actingcommand_device::TrackDevicesDecoder::new()
                .push(format!("{:04x}{payload}", payload.len()).as_bytes())
                .expect("a known output")
                .remove(0);
            let links = DeviceLinkWatchEvent::Links(BTreeMap::from([(PHONE.to_owned(), state)]));
            let event = lists.event_of(&list);
            match told {
                Some(lines) => {
                    assert_eq!(event, DeviceLinkWatchEvent::LinesSkipped(lines), "{step}");
                    assert_eq!(lists.told.take(), Some(links), "{step}");
                }
                None => {
                    assert_eq!(event, links, "{step}");
                    assert_eq!(lists.told.take(), None, "{step}");
                }
            }
        }
    }

    #[test]
    fn device_registry_input_operation_success_matrix_delegates_once() {
        for operation in TEST_INPUT_OPERATIONS {
            let DiagnosticInputBackendFixture {
                mut backend, calls, ..
            } = diagnostic_input_backend(Ok(()));
            operation
                .invoke(&mut backend)
                .expect("configured operation success");
            assert_eq!(*calls.lock().expect("input calls"), [operation.name()]);
        }
    }
}
