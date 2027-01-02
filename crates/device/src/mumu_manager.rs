// SPDX-License-Identifier: AGPL-3.0-only

//! MuMu instance discovery and control through the vendor's documented `MuMuManager.exe`
//! command line.
//!
//! Discovery dispatches only the read-only subcommands `version` and `info -v all`.
//! `control_instance` is the single place that dispatches the documented
//! `control -v <index> launch|shutdown`, then reads readiness back through `info -v <index>`
//! (and, for a Stop, the process listing). Workflow #381 B: the vendor's `control ... restart`
//! is never dispatched; a restart is a shutdown and then a launch, composed by the Runtime
//! host, and a Restart reaching this module is refused before any vendor command. #402 HS-3:
//! `read_application_state` dispatches `control -v <index> app info -pkg <package>`, which the
//! vendor documents as a query of one application's `state` (`running`, `stopped`,
//! `not_installed`); the Runtime reads it once before a paired Nemu session opens without a
//! configured `nemu_app_index`. No other `control ... app` subcommand is dispatched. The hidden
//! `api` subcommand and every other mutating subcommand (`setting`, `launch`, `shutdown`,
//! `restart`, ...) are never used. No vendor-private file is read.

use crate::adb::{CommandProgram, decode_adb_text, run_raw_with_timeout};
use crate::discovery::{DeviceDiscoveryProcess, is_mumu_device_process, mumu_instance_id};
use crate::emulator::{
    EmulatorCapability, EmulatorCapabilityAvailability, EmulatorCapabilityBackend,
    EmulatorCapabilityEvidence, EmulatorCapabilityImplementation, EmulatorCapabilityProfile,
    EmulatorVersionEvidence,
};
use crate::mumu::{
    MumuInstallSource, MumuInstallation, canonicalize_backend_file, canonicalize_install_root,
    display_paths, known_vendor_parent_dirs, path_is_within_mumu_root, resolve_mumu_adb,
    resolve_mumu_installation_from_sources, select_unique_installation,
};
use crate::{
    DeviceError, DeviceErrorCategory, DeviceErrorDiagnosticMessage, DeviceErrorSensitivity,
    DeviceResult, NemuResolutionContext, NemuResolutionCountKind, NemuResolutionReason,
};
use actingcommand_contract::EmulatorInstanceAction;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::Location;
use std::cmp::Ordering;
use std::fmt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// Runtime policy floor for `MuMuManager version`. The vendor documents only V4.0.0.3179 as
/// the `MuMuManager` baseline and states no minimum for the `info` JSON shape this module
/// parses; 6.3.2.0 is the oldest line the Runtime chooses to support, not a vendor fact.
pub const MUMU_MANAGER_MINIMUM_VERSION: MumuManagerVersion = MumuManagerVersion([6, 3, 2, 0]);
pub const MUMU_MANAGER_COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// Bound for one `control -v <index> ...` dispatch. The vendor documents neither a return
/// value nor whether the command blocks, so the bound is a Runtime policy, not a vendor fact.
pub const MUMU_MANAGER_CONTROL_TIMEOUT: Duration = Duration::from_secs(60);
/// Default readiness wait after `launch` (running state through `info`).
pub const MUMU_MANAGER_STATE_WAIT_START: Duration = Duration::from_secs(120);
/// Default readiness wait after `shutdown` (process gone through `info`). Observed on
/// MuMuManager 6.5.7.0: while `player_state` is `stopping`, `info -v <index>` did not answer
/// for more than 30 s, so every poll in that phase expires its bound and counts as no
/// observation; the wait must outlast that phase.
pub const MUMU_MANAGER_STATE_WAIT_STOP: Duration = Duration::from_secs(120);
/// Workflow #381 B F2 (review M2): a Stop lists the running processes only after `info`
/// reported the instance's process stopped, and at most once per this interval.
pub const MUMU_MANAGER_PROCESS_LIST_INTERVAL: Duration = Duration::from_secs(5);
/// Workflow #381 B F2 (review M2): the bound of one process listing, equal to
/// `MUMU_MANAGER_COMMAND_TIMEOUT`. A listing past it is a failed listing
/// (`device_process_present=unknown`), never a timeout of the Stop. A Stop's worst case is
/// 60 s (`control`) + 120 s (`MUMU_MANAGER_STATE_WAIT_STOP`) + 10 s (the last `info` poll) +
/// 10 s (the last listing) = 200 s.
pub const MUMU_MANAGER_PROCESS_LIST_TIMEOUT: Duration = Duration::from_secs(10);
const MUMU_MANAGER_STATE_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Since 0.12.205: the code the vendor's tool notes, in `launch_err_code` or `error_code`
/// ([`launch_error_of`]), when a launch passed the tool's own bound of about 30 s. It ends no launch:
/// the virtual machine goes on coming up. So a Start goes on waiting too, to the end of its one wait
/// (`MUMU_MANAGER_STATE_WAIT_START`), which leaves it about 90 s after the tool's bound. Every other
/// launch error ends a Start at once.
const MUMU_LAUNCH_TIMEOUT_ERR_CODE: i64 = -30105;
/// Since 0.12.205: the `player_state` of an instance whose start finished.
const MUMU_PLAYER_STATE_START_FINISHED: &str = "start_finished";
/// Diagnostic stage of a `MuMuManager` run whose bound expired (distinct from
/// `mumu_manager_run`, a spawn or poll failure). Tolerated by the readiness wait.
pub(crate) const MUMU_MANAGER_TIMEOUT_STAGE: Location =
    crate::codes::DeviceStage::MumuManagerTimeout.location();
/// Bound of the retained `control` stdout+stderr summary (the ledger native-detail bound).
const MAX_EMULATOR_CONTROL_SUMMARY_BYTES: usize = 1024;
pub const MAX_MUMU_INSTANCE_NAME_BYTES: usize = 256;
const MAX_MUMU_PLAYER_STATE_BYTES: usize = 64;
const MAX_MUMU_ADB_HOST_BYTES: usize = 64;
const MAX_MUMU_MANAGER_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(not(windows))]
const CREATE_NO_WINDOW: u32 = 0;

const MUMU_MANAGER_PROGRAM: CommandProgram = CommandProgram {
    name: "MuMuManager",
    stdout_reader: "mumu_manager_stdout",
    stderr_reader: "mumu_manager_stderr",
    windows_creation_flags: CREATE_NO_WINDOW,
    timeout_stage: Some(MUMU_MANAGER_TIMEOUT_STAGE),
    null_stdin: false,
};

/// Where the `MuMuManager.exe` install root came from, in resolution priority order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MumuManagerSource {
    ExplicitRoot,
    RunningProcess,
    RegistryUninstall,
    VendorEnumeration,
}

impl MumuManagerSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExplicitRoot => "explicit_root",
            Self::RunningProcess => "mumu_running_process",
            Self::RegistryUninstall => "mumu_registry_uninstall",
            Self::VendorEnumeration => "mumu_vendor_enumeration",
        }
    }

    const fn install_source(self) -> MumuInstallSource {
        match self {
            Self::ExplicitRoot => MumuInstallSource::ExplicitFolder,
            Self::RunningProcess => MumuInstallSource::RunningProcess,
            Self::RegistryUninstall => MumuInstallSource::RegistryUninstall,
            Self::VendorEnumeration => MumuInstallSource::VendorEnumeration,
        }
    }
}

/// A four-part `MuMuManager version` value, ordered part by part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MumuManagerVersion([u32; 4]);

impl MumuManagerVersion {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = [0_u32; 4];
        let mut count = 0;
        for part in text.split('.') {
            if count == 4 || part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            parts[count] = part.parse().ok()?;
            count += 1;
        }
        (count == 4).then_some(Self(parts))
    }

    pub const fn parts(self) -> [u32; 4] {
        self.0
    }
}

impl PartialOrd for MumuManagerVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for MumuManagerVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        for (left, right) in self.0.iter().zip(other.0.iter()) {
            match left.cmp(right) {
                Ordering::Equal => continue,
                unequal => return unequal,
            }
        }
        Ordering::Equal
    }
}

impl fmt::Display for MumuManagerVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch, build] = self.0;
        write!(formatter, "{major}.{minor}.{patch}.{build}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMumuManager {
    pub install_root: PathBuf,
    pub mumu_manager_path: PathBuf,
    pub adb_path: PathBuf,
    pub source: MumuManagerSource,
    /// `DisplayVersion` of the uninstall entry, advisory only; `MuMuManager version` is authoritative.
    pub registry_display_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredMumuInstance {
    pub install_root: PathBuf,
    pub mumu_manager_path: PathBuf,
    pub adb_path: PathBuf,
    pub instance_index: u16,
    pub instance_name: String,
    /// `adb_host_ip`; required while `running`, otherwise present only when reported (observed:
    /// a stopped instance carries neither `adb_host_ip`, `adb_port` nor `player_state`).
    pub adb_host: Option<String>,
    /// `adb_port`; required non-zero while `running`, otherwise present only when reported.
    pub adb_port: Option<u16>,
    /// `is_process_started && is_android_started`.
    pub running: bool,
    /// Undocumented vendor field, recorded opaquely; absent for a stopped instance.
    pub player_state: Option<String>,
    /// `android_version`, trimmed and otherwise opaque; `None` when absent, not a string or blank.
    pub android_version: Option<String>,
    pub mumu_version: MumuManagerVersion,
}

impl DiscoveredMumuInstance {
    /// Since 0.12.205: the tool denies that Android started although its own `player_state` says that
    /// the start finished and the ADB port is there: what a listing tells of
    /// [`InstanceState::started_despite_launch_error`]. The launch error itself is read from the answer
    /// for one index alone, so this says nothing of whether the instance runs: who reads it goes by
    /// what ADB answered for such a status.
    pub fn denied_although_started(&self) -> bool {
        !self.running
            && self.adb_port.is_some()
            && self.player_state.as_deref() == Some(MUMU_PLAYER_STATE_START_FINISHED)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MumuDiscoveryReport {
    pub source: MumuManagerSource,
    pub mumu_manager_path: PathBuf,
    pub version: MumuManagerVersion,
    pub registry_display_version: Option<String>,
    pub instances: Vec<DiscoveredMumuInstance>,
}

/// The arguments of `MuMuManager version`, the first of discovery's two reads.
const VERSION_ARGS: [&str; 1] = ["version"];
/// The arguments of `MuMuManager info -v all`, the second of discovery's two reads.
const INSTANCES_ARGS: [&str; 3] = ["info", "-v", "all"];

/// Workflow #453 S10: the reads that discovery runs: the vendor tool's two read-only reads,
/// `version` and `info -v all`, and nothing else of it (a discovery can ask no other subcommand
/// through it), and (fix 1) the resolver's process listing, which only a discovery that names no
/// folder makes. The start's and check-config's reads are [`SystemMumuManagerReads`], `actingd
/// discover`'s [`BoundedMumuManagerReads`]; a test injects its own.
pub trait MumuManagerReads {
    /// The JSON document `MuMuManager version` answers.
    fn version(&mut self, mumu_manager_path: &Path) -> DeviceResult<serde_json::Value>;
    /// The JSON document `MuMuManager info -v all` answers.
    fn instances(&mut self, mumu_manager_path: &Path) -> DeviceResult<serde_json::Value>;
    /// Workflow #453 S10 fix 1: the running processes, listed once (the resolver's running-process
    /// rung, reached only when no folder is named).
    fn processes(&mut self) -> DeviceResult<Vec<DeviceDiscoveryProcess>>;
}

/// The vendor tool itself: each read runs `MuMuManager.exe` once, bounded by
/// `MUMU_MANAGER_COMMAND_TIMEOUT`, and requires exit 0, strict UTF-8 JSON and the output bound.
/// Workflow #503 NOISE-B: the process listing, the start's discovery's and check-config's, is
/// bounded by the listing's own bound of 60 s (`discovery.rs`, `SYSTEM_PROCESS_LISTING_TIMEOUT`):
/// at the bound only the PowerShell process it started is ended, and the listing fails.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemMumuManagerReads;

impl MumuManagerReads for SystemMumuManagerReads {
    fn version(&mut self, mumu_manager_path: &Path) -> DeviceResult<serde_json::Value> {
        run_json(mumu_manager_path, &VERSION_ARGS)
    }

    fn instances(&mut self, mumu_manager_path: &Path) -> DeviceResult<serde_json::Value> {
        run_json(mumu_manager_path, &INSTANCES_ARGS)
    }

    fn processes(&mut self) -> DeviceResult<Vec<DeviceDiscoveryProcess>> {
        crate::discovery::system_processes()
    }
}

/// Workflow #453 S10 fix 1 (review): `actingd discover`'s reads, the vendor tool's two as
/// [`SystemMumuManagerReads`] runs them, and the process listing bounded by
/// `MUMU_MANAGER_PROCESS_LIST_TIMEOUT` (10 s), as a Stop's process check lists: at the bound only
/// the PowerShell process the listing started is ended, and the listing fails.
#[derive(Debug, Clone, Copy, Default)]
pub struct BoundedMumuManagerReads;

impl MumuManagerReads for BoundedMumuManagerReads {
    fn version(&mut self, mumu_manager_path: &Path) -> DeviceResult<serde_json::Value> {
        run_json(mumu_manager_path, &VERSION_ARGS)
    }

    fn instances(&mut self, mumu_manager_path: &Path) -> DeviceResult<serde_json::Value> {
        run_json(mumu_manager_path, &INSTANCES_ARGS)
    }

    fn processes(&mut self) -> DeviceResult<Vec<DeviceDiscoveryProcess>> {
        crate::discovery::system_processes_within(MUMU_MANAGER_PROCESS_LIST_TIMEOUT)
    }
}

/// Workflow #453 S10: one discovery, and the installation root its resolver chose (canonical).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MumuInstallationDiscovery {
    pub install_root: PathBuf,
    pub report: MumuDiscoveryReport,
}

/// The single discovery entry, used by the daemon.
pub fn discover_mumu_instances(explicit_root: Option<&Path>) -> DeviceResult<MumuDiscoveryReport> {
    discover_mumu_installation(explicit_root, &mut SystemMumuManagerReads)
        .map(|discovered| discovered.report)
}

/// Workflow #453 S10: the one function that composes discovery, the daemon's and `actingd
/// discover`'s: [`resolve_mumu_manager`] (its process listing, only when no folder is named, is
/// `reads`' `processes`: fix 1), then `reads`' `version` (the policy floor enforced) and
/// `info -v all`, each once and in that order; nothing else is run or written. Its failures are
/// those of [`discover_mumu_instances`].
pub fn discover_mumu_installation(
    explicit_root: Option<&Path>,
    reads: &mut dyn MumuManagerReads,
) -> DeviceResult<MumuInstallationDiscovery> {
    discover_mumu_installation_inner(explicit_root, reads)
        .map_err(with_mumu_manager_discovery_detail)
}

fn discover_mumu_installation_inner(
    explicit_root: Option<&Path>,
    reads: &mut dyn MumuManagerReads,
) -> DeviceResult<MumuInstallationDiscovery> {
    let manager = resolve_mumu_manager_with(explicit_root, reads)?;
    let version = query_version_with(&manager.mumu_manager_path, reads)?;
    let instances = query_instances_with(&manager, version, reads)?;
    Ok(MumuInstallationDiscovery {
        install_root: manager.install_root,
        report: MumuDiscoveryReport {
            source: manager.source,
            mumu_manager_path: manager.mumu_manager_path,
            version,
            registry_display_version: manager.registry_display_version,
            instances,
        },
    })
}

/// Provider id of the profile derived from a `MuMuManager` discovery report.
pub const MUMU_CAPABILITY_PROVIDER_ID: &str = "mumu.manager";

/// Derives the MuMu capability profile from one discovery report. Pure: nothing is dispatched.
///
/// `inventory.read` and `instance.status.read` are available because `info -v all` answered;
/// `instance.start|stop|restart` are available through `control_instance` (documented
/// `control -v <index> launch|shutdown`, executed only by the Runtime's emulator control
/// operation, which composes a restart as a shutdown and then a launch); every other
/// capability is unsupported and unavailable through this provider.
pub fn mumu_capability_profile(
    report: &MumuDiscoveryReport,
) -> DeviceResult<EmulatorCapabilityProfile> {
    let evidence = EmulatorCapability::ALL
        .into_iter()
        .map(|capability| {
            let (implementation, availability, failure_semantics, evidence_ref) = match capability {
                EmulatorCapability::InventoryRead | EmulatorCapability::InstanceStatusRead => (
                    EmulatorCapabilityImplementation::Supported,
                    EmulatorCapabilityAvailability::Available,
                    "MuMuManager info -v all answered with exit 0 and a parseable instance map at discovery. A refusal surfaces as a fatal typed device error (mumu_manager_run, _timeout, _exit, _decode, _json, _errcode, _shape, _output_bound), never as an empty inventory.",
                    "mumu_manager.info",
                ),
                EmulatorCapability::InstanceStart
                | EmulatorCapability::InstanceStop
                | EmulatorCapability::InstanceRestart => (
                    EmulatorCapabilityImplementation::Supported,
                    EmulatorCapabilityAvailability::Available,
                    "MuMuManager control -v <index> launch|shutdown, only for an explicit User+Ui or Cli emulator control request after the lease fence and session close; a restart is a shutdown then a launch, never the vendor restart verb. Typed refusals: emulator_control_busy (fence), emulator_control_unavailable (no discovery binding), emulator_control_unsupported (provider), mumu_manager_control_exit / _control_errcode, mumu_manager_launch_error (launch_err_code != 0), mumu_manager_wait_timeout (readiness deadline).",
                    "mumu_manager.control",
                ),
                EmulatorCapability::InstanceCreate
                | EmulatorCapability::InstanceClone
                | EmulatorCapability::InstanceDelete
                | EmulatorCapability::InstanceConfigure
                | EmulatorCapability::SnapshotManage => (
                    EmulatorCapabilityImplementation::Unsupported,
                    EmulatorCapabilityAvailability::Unavailable,
                    "Instance creation, cloning, deletion, configuration and snapshots are not driven by this Runtime; MuMuManager is never asked to perform them.",
                    MUMU_CAPABILITY_PROVIDER_ID,
                ),
                EmulatorCapability::ApplicationControl | EmulatorCapability::AdbBridge => (
                    EmulatorCapabilityImplementation::Unsupported,
                    EmulatorCapabilityAvailability::Unavailable,
                    "Application control and the ADB bridge are not driven through MuMuManager; the instance is reached through its discovered ADB target, not through this provider claim.",
                    MUMU_CAPABILITY_PROVIDER_ID,
                ),
                EmulatorCapability::InputTap
                | EmulatorCapability::InputLongTap
                | EmulatorCapability::InputSwipe
                | EmulatorCapability::InputSegmentedSwipe
                | EmulatorCapability::InputKey
                | EmulatorCapability::InputText
                | EmulatorCapability::InputReset
                | EmulatorCapability::CaptureFrame
                | EmulatorCapability::ApplicationLaunch
                | EmulatorCapability::ApplicationStop
                | EmulatorCapability::ApplicationRestart => (
                    EmulatorCapabilityImplementation::Unsupported,
                    EmulatorCapabilityAvailability::Unavailable,
                    "Input, capture and application lifecycle belong to the touch/capture backend registry and the ADB application lifecycle path, not to MuMuManager.",
                    MUMU_CAPABILITY_PROVIDER_ID,
                ),
            };
            EmulatorCapabilityEvidence::new(capability, availability, failure_semantics, evidence_ref)?
                .with_implementation(implementation)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(EmulatorCapabilityProfile::new(
        MUMU_CAPABILITY_PROVIDER_ID,
        EmulatorVersionEvidence::Exact {
            value: report.version.to_string(),
        },
        evidence,
    )?)
}

/// Capability backend over one already obtained discovery report; probing dispatches nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MumuEmulatorCapabilityBackend {
    report: MumuDiscoveryReport,
}

impl MumuEmulatorCapabilityBackend {
    pub const fn new(report: MumuDiscoveryReport) -> Self {
        Self { report }
    }

    /// Runs `discover_mumu_instances` once (`version` and `info -v all` only) and keeps the report.
    pub fn from_discovery(explicit_root: Option<&Path>) -> DeviceResult<Self> {
        discover_mumu_instances(explicit_root).map(Self::new)
    }

    pub const fn report(&self) -> &MumuDiscoveryReport {
        &self.report
    }
}

impl EmulatorCapabilityBackend for MumuEmulatorCapabilityBackend {
    fn probe_capabilities(&mut self) -> DeviceResult<EmulatorCapabilityProfile> {
        mumu_capability_profile(&self.report)
    }
}

fn with_mumu_manager_discovery_detail(error: DeviceError) -> DeviceError {
    let producer_complete = error.diagnostic().is_some() && error.diagnostic_context().is_some();
    let producer_message = error.diagnostic_message().is_some();
    let error = error
        .with_diagnostic_if_absent(
            DeviceErrorCategory::Protocol,
            crate::codes::DeviceStage::MumuManagerDiscover.location(),
        )
        .with_diagnostic_context_if_absent(
            "mumu_manager",
            ContractLocation::DiscoverInstances,
            DeviceErrorSensitivity::Sensitive,
        );
    if producer_complete || producer_message {
        error
    } else {
        error.with_diagnostic_message(DeviceErrorDiagnosticMessage::MumuManagerDiscoveryFailed)
    }
}

/// Resolves `MuMuManager.exe` in priority order: explicit root, a running MuMu process, the
/// Windows uninstall registry entry, then vendor folder enumeration. The environment is never
/// read here.
pub fn resolve_mumu_manager(explicit_root: Option<&Path>) -> DeviceResult<ResolvedMumuManager> {
    resolve_mumu_manager_with(explicit_root, &mut SystemMumuManagerReads)
}

/// [`resolve_mumu_manager`] with the running-process rung's listing through `reads`' `processes`
/// (Workflow #453 S10 fix 1); [`SystemMumuManagerReads`] lists as the resolver always has.
/// Workflow #503 NOISE-B: public, so that check-config's report of the installation takes its
/// reads as discovery does (a test injects its own).
pub fn resolve_mumu_manager_with(
    explicit_root: Option<&Path>,
    reads: &mut dyn MumuManagerReads,
) -> DeviceResult<ResolvedMumuManager> {
    if let Some(root) = explicit_root {
        return manager_in_root(root, MumuManagerSource::ExplicitRoot, None);
    }
    let running = crate::discovery::mumu_executable_paths(reads.processes()?);
    if let Some(installation) = resolve_mumu_installation_from_sources(None, &running, &[])? {
        return manager_in_root(&installation.root, MumuManagerSource::RunningProcess, None);
    }
    let entries = registry::mumu_uninstall_entries()?;
    if !entries.is_empty() {
        let mut roots = Vec::with_capacity(entries.len());
        for entry in &entries {
            let root = canonicalize_install_root(
                &entry.install_root,
                MumuInstallSource::RegistryUninstall,
            )
            .map_err(|error| {
                let message = format!("{} (registry key {})", error.message(), entry.key_path);
                error.with_message(message)
            })?;
            let candidates = mumu_manager_candidates(&root);
            if !candidates.iter().any(|path| path.is_file()) {
                return Err(DeviceError::fatal(format!(
                    "registry key {} names MuMu install root {} but no MuMuManager.exe candidate exists; checked: {}",
                    entry.key_path,
                    root.display(),
                    display_paths(&candidates)
                ))
                .with_nemu_resolution_context_if_absent(
                    NemuResolutionContext::new(NemuResolutionReason::CandidateAbsent)
                        .with_count(NemuResolutionCountKind::ManagerExecutables, 0, false)
                        .with_source(MumuInstallSource::RegistryUninstall),
                ));
            }
            roots.push(root);
        }
        let installation = select_unique_installation(roots, MumuInstallSource::RegistryUninstall)?;
        let advisory = entries
            .into_iter()
            .next()
            .and_then(|entry| entry.display_version);
        return manager_in_root(
            &installation.root,
            MumuManagerSource::RegistryUninstall,
            advisory,
        );
    }
    let vendor_parents = known_vendor_parent_dirs();
    let Some(installation) = resolve_mumu_installation_from_sources(None, &[], &vendor_parents)?
    else {
        return Err(DeviceError::fatal(
            "no MuMu installation was found: configure mumu_root, start MuMu, or install it at a registered or vendor path",
        )
        .with_nemu_resolution_context_if_absent(
            NemuResolutionContext::new(NemuResolutionReason::InstallationAbsent)
                .with_count(NemuResolutionCountKind::InstallationRoots, 0, false)
                .with_source(MumuInstallSource::VendorEnumeration),
        ));
    };
    manager_in_root(
        &installation.root,
        MumuManagerSource::VendorEnumeration,
        None,
    )
}

/// The only `MuMuManager.exe` locations in an install: `nx_main` (v5/v6) or legacy `shell`.
fn mumu_manager_candidates(root: &Path) -> Vec<PathBuf> {
    vec![
        root.join("nx_main").join("MuMuManager.exe"),
        root.join("shell").join("MuMuManager.exe"),
    ]
}

fn manager_in_root(
    root: &Path,
    source: MumuManagerSource,
    registry_display_version: Option<String>,
) -> DeviceResult<ResolvedMumuManager> {
    let install_source = source.install_source();
    let root = canonicalize_install_root(root, install_source)?;
    let candidates = mumu_manager_candidates(&root);
    let Some(candidate) = candidates.iter().find(|path| path.is_file()) else {
        return Err(DeviceError::fatal(format!(
            "MuMuManager.exe discovery selected source={} install_root={} but no candidate file exists; checked: {}",
            source.as_str(),
            root.display(),
            display_paths(&candidates)
        ))
        .with_nemu_resolution_context_if_absent(
            NemuResolutionContext::new(NemuResolutionReason::CandidateAbsent)
                .with_count(NemuResolutionCountKind::ManagerExecutables, 0, false)
                .with_source(install_source),
        ));
    };
    let mumu_manager_path = canonicalize_backend_file(candidate, "MuMuManager executable")?;
    if !path_is_within_mumu_root(&mumu_manager_path, &root) {
        return Err(DeviceError::fatal(format!(
            "MuMuManager executable resolved outside selected installation root {}: {}",
            root.display(),
            mumu_manager_path.display()
        ))
        .with_nemu_resolution_context_if_absent(
            NemuResolutionContext::new(NemuResolutionReason::CandidateOutsideRoot)
                .with_source(install_source),
        ));
    }
    let installation = MumuInstallation {
        root: root.clone(),
        source: install_source,
    };
    let adb_path = resolve_mumu_adb(&installation)?;
    Ok(ResolvedMumuManager {
        install_root: root,
        mumu_manager_path,
        adb_path,
        source,
        registry_display_version,
    })
}

/// Runs `MuMuManager version` and enforces `MUMU_MANAGER_MINIMUM_VERSION`.
pub fn query_version(mumu_manager_path: &Path) -> DeviceResult<MumuManagerVersion> {
    query_version_with(mumu_manager_path, &mut SystemMumuManagerReads)
}

/// [`query_version`] through `reads` (Workflow #453 S10).
fn query_version_with(
    mumu_manager_path: &Path,
    reads: &mut dyn MumuManagerReads,
) -> DeviceResult<MumuManagerVersion> {
    let args = VERSION_ARGS;
    let document = reads.version(mumu_manager_path)?;
    let observed = document
        .as_object()
        .and_then(|object| object.get("version"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            shape_error(
                &args,
                "top-level object with a string \"version\" field",
                &document,
            )
        })?;
    let version = MumuManagerVersion::parse(observed).ok_or_else(|| {
        DeviceError::fatal(format!(
            "MuMuManager version {observed:?} is not a four-part numeric version; required at least {MUMU_MANAGER_MINIMUM_VERSION} (Runtime policy floor; the vendor documents no minimum for this interface)"
        ))
        .with_diagnostic(DeviceErrorCategory::Response, crate::codes::DeviceStage::MumuManagerVersion.location())
        .with_nemu_resolution_context_if_absent(NemuResolutionContext::new(
            NemuResolutionReason::ProviderVersionUnparseable,
        ))
    })?;
    if version < MUMU_MANAGER_MINIMUM_VERSION {
        return Err(DeviceError::fatal(format!(
            "MuMuManager version {version} is below the Runtime policy floor {MUMU_MANAGER_MINIMUM_VERSION} (observed={version} required={MUMU_MANAGER_MINIMUM_VERSION}); the floor is a Runtime policy, not a vendor-documented minimum"
        ))
        .with_diagnostic(DeviceErrorCategory::Response, crate::codes::DeviceStage::MumuManagerVersionFloor.location())
        .with_nemu_resolution_context_if_absent(NemuResolutionContext::new(
            NemuResolutionReason::ProviderVersionBelowMinimum,
        )));
    }
    Ok(version)
}

/// Runs `MuMuManager info -v all` and parses every instance entry.
pub fn query_instances(
    manager: &ResolvedMumuManager,
    mumu_version: MumuManagerVersion,
) -> DeviceResult<Vec<DiscoveredMumuInstance>> {
    query_instances_with(manager, mumu_version, &mut SystemMumuManagerReads)
}

/// [`query_instances`] through `reads` (Workflow #453 S10).
fn query_instances_with(
    manager: &ResolvedMumuManager,
    mumu_version: MumuManagerVersion,
    reads: &mut dyn MumuManagerReads,
) -> DeviceResult<Vec<DiscoveredMumuInstance>> {
    let args = INSTANCES_ARGS;
    let document = reads.instances(&manager.mumu_manager_path)?;
    let Some(object) = document.as_object() else {
        return Err(shape_error(
            &args,
            "top-level object keyed by instance index",
            &document,
        ));
    };
    if let Some(envelope) = errcode_envelope(object) {
        return Err(DeviceError::fatal(format!(
            "MuMuManager {} returned an error envelope with exit 0: {envelope}",
            args.join(" ")
        ))
        .with_diagnostic(
            DeviceErrorCategory::Response,
            crate::codes::DeviceStage::MumuManagerErrcode.location(),
        ));
    }
    let mut instances = Vec::new();
    if object.contains_key("index") {
        // `info -v <single>` shape: one flat instance object instead of a map.
        instances.push(parse_instance(None, object, manager, mumu_version, &args)?);
    } else {
        for (key, value) in object {
            let Some(entry) = value.as_object() else {
                return Err(shape_error(
                    &args,
                    &format!("object for instance entry {key:?}"),
                    value,
                ));
            };
            if let Some(envelope) = errcode_envelope(entry) {
                return Err(DeviceError::fatal(format!(
                    "MuMuManager {} entry {key:?} carries an error envelope: {envelope}",
                    args.join(" ")
                ))
                .with_diagnostic(
                    DeviceErrorCategory::Response,
                    crate::codes::DeviceStage::MumuManagerEntry.location(),
                ));
            }
            instances.push(parse_instance(
                Some(key),
                entry,
                manager,
                mumu_version,
                &args,
            )?);
        }
    }
    instances.sort_by_key(|instance| instance.instance_index);
    Ok(instances)
}

/// The undocumented `{"errcode","errmsg"}` envelope, rendered for a message, when it reports a
/// failure: `errcode` present and not `0`. Observed on 6.5.7.0: `control` acknowledges success
/// with `{"errcode": 0, "errmsg": ""}` and exit 0, so `errcode == 0` is never a failure.
pub(crate) fn errcode_envelope(
    object: &serde_json::Map<String, serde_json::Value>,
) -> Option<String> {
    let errcode = object.get("errcode")?;
    if errcode.as_i64() == Some(0) {
        return None;
    }
    let errmsg = object
        .get("errmsg")
        .map_or_else(|| "<absent>".to_owned(), serde_json::Value::to_string);
    Some(format!("errcode={errcode} errmsg={errmsg}"))
}

pub(crate) fn parse_instance(
    key: Option<&str>,
    entry: &serde_json::Map<String, serde_json::Value>,
    manager: &ResolvedMumuManager,
    mumu_version: MumuManagerVersion,
    args: &[&str],
) -> DeviceResult<DiscoveredMumuInstance> {
    let entry_label = key.map_or_else(|| "<flat>".to_owned(), |key| format!("{key:?}"));
    let field = |name: &str| {
        entry.get(name).ok_or_else(|| {
            DeviceError::fatal(format!(
                "MuMuManager {} entry {entry_label} is missing field {name:?}",
                args.join(" ")
            ))
            .with_diagnostic(
                DeviceErrorCategory::Response,
                crate::codes::DeviceStage::MumuManagerShape.location(),
            )
        })
    };
    let invalid = |name: &str, expected: &str, value: &serde_json::Value| {
        DeviceError::fatal(format!(
            "MuMuManager {} entry {entry_label} field {name:?} is not {expected}: {value}",
            args.join(" ")
        ))
        .with_diagnostic(
            DeviceErrorCategory::Response,
            crate::codes::DeviceStage::MumuManagerShape.location(),
        )
    };
    let text = |name: &str, max_bytes: usize| -> DeviceResult<String> {
        let value = field(name)?;
        let text = value
            .as_str()
            .filter(|text| {
                !text.is_empty() && text.len() <= max_bytes && !text.chars().any(char::is_control)
            })
            .ok_or_else(|| {
                invalid(
                    name,
                    &format!("a non-empty control-free string of at most {max_bytes} bytes"),
                    value,
                )
            })?;
        Ok(text.to_owned())
    };
    let boolean = |name: &str| -> DeviceResult<bool> {
        let value = field(name)?;
        value
            .as_bool()
            .ok_or_else(|| invalid(name, "a boolean", value))
    };
    let index_value = field("index")?;
    let instance_index = index_value
        .as_str()
        .and_then(|text| text.parse::<u16>().ok())
        .ok_or_else(|| invalid("index", "a string holding a 16-bit index", index_value))?;
    if let Some(key) = key
        && key != instance_index.to_string()
    {
        return Err(invalid(
            "index",
            &format!("consistent with its map key {key:?}"),
            index_value,
        ));
    }
    let instance_name = text("name", MAX_MUMU_INSTANCE_NAME_BYTES)?;
    let process_started = boolean("is_process_started")?;
    let android_started = boolean("is_android_started")?;
    let running = process_started && android_started;
    // Observed on 6.5.7.0 (`info -v all` and `info -v <index>`): a stopped instance is a flat
    // object without `adb_host_ip`, `adb_port` or `player_state`. Those are required only
    // while running; otherwise each is read when reported and validated as usual.
    let reported = |name: &str| running || entry.get(name).is_some_and(|value| !value.is_null());
    let adb_host = reported("adb_host_ip")
        .then(|| text("adb_host_ip", MAX_MUMU_ADB_HOST_BYTES))
        .transpose()?;
    let adb_port = reported("adb_port")
        .then(|| {
            let port_value = field("adb_port")?;
            port_value
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port != 0)
                .ok_or_else(|| invalid("adb_port", "a non-zero 16-bit port number", port_value))
        })
        .transpose()?;
    let player_state = reported("player_state")
        .then(|| text("player_state", MAX_MUMU_PLAYER_STATE_BYTES))
        .transpose()?;
    let android_version = entry
        .get("android_version")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_owned);
    Ok(DiscoveredMumuInstance {
        install_root: manager.install_root.clone(),
        mumu_manager_path: manager.mumu_manager_path.clone(),
        adb_path: manager.adb_path.clone(),
        instance_index,
        instance_name,
        adb_host,
        adb_port,
        running,
        player_state,
        android_version,
        mumu_version,
    })
}

/// Lax readiness view of one instance from `info -v <index>`. A stopped instance carries no
/// `adb_port` / `player_state` (vendor doc: only a started instance has them), so both are
/// optional here; `player_state` is undocumented and recorded opaquely, read by
/// [`InstanceState::started_despite_launch_error`] alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceState {
    pub process_started: bool,
    pub android_started: bool,
    pub adb_port: Option<u16>,
    pub player_state: Option<String>,
    /// The launch error the answer carries, 0 for none: its `launch_err_code`, or, since 0.12.205, the
    /// tool's launch time-out when its `error_code` carries that instead.
    pub launch_err_code: i64,
    pub launch_err_msg: String,
    /// Since 0.12.200: the name the vendor tool gives the instance of the index, under the bounds a
    /// discovered name has; `None` when the answer carries none within them, which says nothing of
    /// which instance it is and is no failure of the read.
    pub instance_name: Option<String>,
}

impl InstanceState {
    /// `is_process_started && is_android_started && adb_port != 0`.
    pub const fn running(&self) -> bool {
        self.process_started && self.android_started && self.adb_port.is_some()
    }

    /// Since 0.12.205: the answer contradicts itself: it denies that Android started, but it still
    /// carries a launch error while the tool's own `player_state` says that the start finished and
    /// the ADB port is there. Observed: once a launch has passed the tool's own bound, the tool
    /// keeps its error and answers `is_android_started: false` until the instance is next shut
    /// down, however long it has been up. Such an answer alone says neither that the instance runs
    /// nor that it does not: who reads it asks ADB at the reported port, once the instance is known
    /// to be the right one.
    pub fn started_despite_launch_error(&self) -> bool {
        self.process_started
            && !self.android_started
            && self.launch_err_code != 0
            && self.adb_port.is_some()
            && self.player_state.as_deref() == Some(MUMU_PLAYER_STATE_START_FINISHED)
    }

    /// The `info` half of one control action's readiness criterion: running after `Start`,
    /// process gone after `Stop` (a Stop also needs its process check, Workflow #381 B F2). A
    /// `Restart` never reaches the wait.
    pub const fn satisfies(&self, action: EmulatorInstanceAction) -> bool {
        match action {
            EmulatorInstanceAction::Start | EmulatorInstanceAction::Restart => self.running(),
            EmulatorInstanceAction::Stop => !self.process_started,
        }
    }

    fn summary_line(&self) -> String {
        format!(
            "state: process_started={} android_started={} adb_port={} player_state={} launch_err_code={} launch_err_msg={:?}",
            self.process_started,
            self.android_started,
            self.adb_port
                .map_or_else(|| "absent".to_owned(), |port| port.to_string()),
            self.player_state.as_deref().unwrap_or("absent"),
            self.launch_err_code,
            self.launch_err_msg
        )
    }
}

/// Workflow #381 B F2: whether a vendor device process (`MuMuNxDevice.exe` carrying
/// `-v <index>`) still ran for the instance when a Stop's process listing last looked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceProcessPresence {
    /// The last listing still showed the instance's device process.
    Present,
    /// The last listing showed no device process of the instance.
    Absent,
    /// No listing answered: it failed or never ran.
    Unknown,
}

impl DeviceProcessPresence {
    /// The `device_process_present` token.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Present => "true",
            Self::Absent => "false",
            Self::Unknown => "unknown",
        }
    }
}

/// One completed `control` dispatch whose readiness criterion was met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulatorControlOutcome {
    /// Exit code of the `control` command (`None` when it ended by signal).
    pub exit_code: Option<i32>,
    /// Bounded (<= 1 KiB) `control` stdout+stderr with control characters other than
    /// `\n`, `\r`, `\t` stripped.
    pub output_summary: String,
    pub instance_index: u16,
    /// Actual process observation from the poll that satisfied this action.
    pub process_started: bool,
    /// `is_process_started && is_android_started && adb_port != 0` at the last poll; since 0.12.205
    /// also for an instance up despite a launch error, which `launch_err_code` then tells.
    pub running: bool,
    pub adb_port: Option<u16>,
    /// Since 0.12.205: 0, or the launch error the tool still carried for a Start it says finished
    /// ([`InstanceState::started_despite_launch_error`]): nothing but ADB at `adb_port` tells then
    /// whether the instance is usable, which the caller asks.
    pub launch_err_code: i64,
    /// Undocumented vendor field, recorded opaquely.
    pub player_state: Option<String>,
    pub elapsed_ms: u64,
    /// Workflow #381 B F2: a Stop's process check (`Absent`, or `Unknown` when the listing
    /// failed and `info` alone confirmed the Stop); `None` for a Start.
    pub device_process_present: Option<DeviceProcessPresence>,
    /// Since 0.12.200: the instance's name as the poll that satisfied this action read it
    /// ([`InstanceState::instance_name`]).
    pub instance_name: Option<String>,
}

/// Typed failure of one `control` dispatch or of the readiness wait that follows it.
///
/// `error` names the failing step through its diagnostic stage: `mumu_manager_path`,
/// `mumu_manager_run` (spawn), `mumu_manager_timeout` (the `control` bound expired),
/// `mumu_manager_control_exit` (non-zero exit), `mumu_manager_control_errcode` (envelope with
/// `errcode != 0` and exit 0), `mumu_manager_launch_error` (a Start's `launch_err_code != 0`; since
/// 0.12.205 the tool's launch time-out only at the readiness deadline, and never a Stop's),
/// `mumu_manager_wait_timeout` (readiness deadline) or one of the `info` reader stages while
/// polling (an expired `info` poll is tolerated, never a failure by itself). `DeviceError` has
/// no slot for the exit code or the retained output, which is why this is a separate type.
#[derive(Debug, Clone)]
pub struct EmulatorControlFailure {
    pub error: DeviceError,
    pub exit_code: Option<i32>,
    /// Non-empty, <= 1 KiB, control characters other than `\n`, `\r`, `\t` stripped.
    pub output_summary: String,
    /// The last `info` observation, present for launch errors and for the wait deadline when
    /// at least one poll answered.
    pub last_state: Option<InstanceState>,
    pub elapsed_ms: u64,
    /// Workflow #381 B F2: a Stop's process check when it failed (`Present` when the last
    /// listing still showed the device process, otherwise `Unknown`); `None` for a Start and
    /// for a failure without a dispatch.
    pub device_process_present: Option<DeviceProcessPresence>,
}

/// The failure is boxed: it carries the device error, the output summary and the last state.
pub type EmulatorControlResult<T> = Result<T, Box<EmulatorControlFailure>>;

impl EmulatorControlFailure {
    /// A refusal or spawn failure with no vendor output: the summary is the error message.
    pub fn without_output(error: DeviceError, elapsed_ms: u64) -> Box<Self> {
        let summary = bounded_control_summary(error.message().to_owned());
        Box::new(Self {
            error,
            exit_code: None,
            output_summary: summary,
            last_state: None,
            elapsed_ms,
            device_process_present: None,
        })
    }
}

/// The default readiness wait of one action (`MUMU_MANAGER_STATE_WAIT_*`).
pub const fn mumu_state_wait(action: EmulatorInstanceAction) -> Duration {
    match action {
        EmulatorInstanceAction::Start | EmulatorInstanceAction::Restart => {
            MUMU_MANAGER_STATE_WAIT_START
        }
        EmulatorInstanceAction::Stop => MUMU_MANAGER_STATE_WAIT_STOP,
    }
}

/// The vendor verb of one action; `None` for a Restart, which is never dispatched (Workflow
/// #381 B, coordinator answer D4).
const fn mumu_control_verb(action: EmulatorInstanceAction) -> Option<&'static str> {
    match action {
        EmulatorInstanceAction::Start => Some("launch"),
        EmulatorInstanceAction::Stop => Some("shutdown"),
        EmulatorInstanceAction::Restart => None,
    }
}

/// Workflow #381 B F2: whether the listing shows a vendor device process (`MuMuNxDevice.exe`)
/// that carries the instance's index.
fn device_process_listed(processes: &[DeviceDiscoveryProcess], instance_index: u16) -> bool {
    processes.iter().any(|process| {
        is_mumu_device_process(process)
            && mumu_instance_id(process).is_ok_and(|index| index == instance_index)
    })
}

/// A failed action's process check: a Stop's last listing, `Unknown` when none answered; none
/// for a Start.
fn failed_presence(
    action: EmulatorInstanceAction,
    listed: Option<DeviceProcessPresence>,
) -> Option<DeviceProcessPresence> {
    (action == EmulatorInstanceAction::Stop)
        .then(|| listed.unwrap_or(DeviceProcessPresence::Unknown))
}

/// One `control` dispatch as `control_instance` reads it (Workflow #381 B, EXEC-I1).
pub(crate) struct MumuControlOutput {
    /// Exit code of the command (`None` when it ended by signal).
    pub(crate) exit_code: Option<i32>,
    /// The exit status as the developer message names it.
    pub(crate) status: String,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

/// Workflow #381 B (test plan EXEC-I1): the vendor and system surface `control_instance`
/// drives: the `control` dispatch, the `info -v <index>` reader, the process listing and a
/// monotonic clock. The public entry drives the system through [`SystemMumuManagerRunner`];
/// tests inject a scripted runner.
pub(crate) trait MumuManagerRunner {
    /// Runs `MuMuManager <args>` once, bounded by `MUMU_MANAGER_CONTROL_TIMEOUT`.
    fn control(&mut self, args: &[&str]) -> DeviceResult<MumuControlOutput>;
    /// Runs `info -v <index>` once through [`read_instance_state`].
    fn read_state(&mut self, instance_index: u16) -> DeviceResult<InstanceState>;
    /// Lists the running processes once, within `bound`.
    fn list_processes(&mut self, bound: Duration) -> DeviceResult<Vec<DeviceDiscoveryProcess>>;
    /// Monotonic time since an arbitrary origin.
    fn now(&mut self) -> Duration;
    fn sleep(&mut self, duration: Duration);
}

/// The production runner: `MuMuManager.exe` itself, the system process listing and the
/// monotonic clock.
struct SystemMumuManagerRunner<'path> {
    mumu_manager_path: &'path Path,
    path: &'path str,
    origin: Instant,
}

impl MumuManagerRunner for SystemMumuManagerRunner<'_> {
    fn control(&mut self, args: &[&str]) -> DeviceResult<MumuControlOutput> {
        let output = run_raw_with_timeout(
            MUMU_MANAGER_PROGRAM,
            self.path,
            args,
            MUMU_MANAGER_CONTROL_TIMEOUT,
        )?;
        Ok(MumuControlOutput {
            exit_code: output.status.code(),
            status: output.status.to_string(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    fn read_state(&mut self, instance_index: u16) -> DeviceResult<InstanceState> {
        read_instance_state(self.mumu_manager_path, instance_index)
    }

    fn list_processes(&mut self, bound: Duration) -> DeviceResult<Vec<DeviceDiscoveryProcess>> {
        crate::discovery::system_processes_within(bound)
    }

    fn now(&mut self) -> Duration {
        self.origin.elapsed()
    }

    fn sleep(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
}

fn elapsed_ms_between(started: Duration, now: Duration) -> u64 {
    u64::try_from(now.saturating_sub(started).as_millis()).unwrap_or(u64::MAX)
}

fn control_failure_context(error: DeviceError) -> DeviceError {
    error.with_diagnostic_context_if_absent(
        "mumu_manager",
        ContractLocation::ControlInstance,
        DeviceErrorSensitivity::Sensitive,
    )
}

/// Dispatches `control -v <index> launch|shutdown` once, bounded by
/// `MUMU_MANAGER_CONTROL_TIMEOUT`, then polls `info -v <index>` every second (each poll bounded
/// by `MUMU_MANAGER_COMMAND_TIMEOUT`) until the action's readiness criterion holds or `wait`
/// elapses. Workflow #381 B F2 (review M2): a Stop is confirmed only when `info` reports the
/// process stopped and no `MuMuNxDevice.exe` carrying `-v <index>` is left; the process listing
/// runs only after `info` reported the process stopped, at most once per
/// `MUMU_MANAGER_PROCESS_LIST_INTERVAL`, each within `MUMU_MANAGER_PROCESS_LIST_TIMEOUT`, and a
/// failed listing accepts `info`'s answer with `device_process_present=unknown`. A Restart is
/// refused with `mumu_manager_restart_refused` before any vendor command (D4). The vendor documents no return value, exit code or blocking behaviour for
/// `control`; observed on 6.5.7.0, `launch` and `shutdown` return within about a second with
/// exit 0 and `{"errcode": 0, "errmsg": ""}` without blocking. A non-zero exit and an
/// `{"errcode","errmsg"}` envelope with `errcode != 0` are failures exactly like `info`;
/// `errcode == 0` is the success acknowledgment. A poll whose bound expires (observed while
/// `player_state` is `stopping`) is no observation yet and polling continues until `wait`
/// elapses; during a Start `launch_err_code != 0` ends the wait early. Since 0.12.205 the tool's own
/// launch time-out (`MUMU_LAUNCH_TIMEOUT_ERR_CODE`) does not: the wait goes on, an instance the tool
/// then says has started despite it ends the wait as running with that code in the outcome, and at
/// the deadline it is the failure. A Stop reads no launch error: what it waits for is the instance
/// gone, and the code is of a launch before it. EMU-BIND A (0.12.28): during a Start
/// every other failed read (an envelope with `errcode != 0`, a non-zero exit, a shape error or
/// another typed reader failure) is no observation yet either, and the deadline carries the last
/// one; during a Stop it ends the wait early, its own text after the control output (EMU-BIND
/// C). Never dispatches `api`.
pub fn control_instance(
    mumu_manager_path: &Path,
    instance_index: u16,
    action: EmulatorInstanceAction,
    wait: Duration,
) -> EmulatorControlResult<EmulatorControlOutcome> {
    let origin = Instant::now();
    let Some(path) = mumu_manager_path.to_str() else {
        return Err(EmulatorControlFailure::without_output(
            control_failure_context(
                DeviceError::fatal(format!(
                    "MuMuManager path is not valid UTF-8: {}",
                    mumu_manager_path.display()
                ))
                .with_diagnostic(
                    DeviceErrorCategory::BackendLaunch,
                    crate::codes::DeviceStage::MumuManagerPath.location(),
                ),
            ),
            elapsed_ms_between(Duration::ZERO, origin.elapsed()),
        ));
    };
    let mut runner = SystemMumuManagerRunner {
        mumu_manager_path,
        path,
        origin,
    };
    control_instance_with(&mut runner, instance_index, action, wait)
}

/// [`control_instance`] over an injected runner (Workflow #381 B, EXEC-I1).
pub(crate) fn control_instance_with(
    runner: &mut impl MumuManagerRunner,
    instance_index: u16,
    action: EmulatorInstanceAction,
    wait: Duration,
) -> EmulatorControlResult<EmulatorControlOutcome> {
    let started = runner.now();
    let Some(verb) = mumu_control_verb(action) else {
        return Err(EmulatorControlFailure::without_output(
            control_failure_context(
                DeviceError::fatal(
                    "MuMuManager control restart is never dispatched: a restart is a shutdown and then a launch, composed by the Runtime host",
                )
                .with_diagnostic(DeviceErrorCategory::Protocol, crate::codes::DeviceStage::MumuManagerRestartRefused.location()),
            ),
            elapsed_ms_between(started, runner.now()),
        ));
    };
    let index = instance_index.to_string();
    let args = ["control", "-v", index.as_str(), verb];
    let command = args.join(" ");
    let output = match runner.control(&args) {
        Ok(output) => output,
        Err(error) => {
            let mut failure = EmulatorControlFailure::without_output(
                control_failure_context(error.with_diagnostic_if_absent(
                    DeviceErrorCategory::BackendLaunch,
                    crate::codes::DeviceStage::MumuManagerRun.location(),
                )),
                elapsed_ms_between(started, runner.now()),
            );
            failure.device_process_present = failed_presence(action, None);
            return Err(failure);
        }
    };
    let exit_code = output.exit_code;
    let summary = control_output_summary(&output.stdout, &output.stderr);
    let envelope = serde_json::from_slice::<serde_json::Value>(trim_json_bytes(&output.stdout))
        .ok()
        .and_then(|value| value.as_object().and_then(errcode_envelope));
    let failure = |error: DeviceError,
                   output_summary: String,
                   last_state: Option<InstanceState>,
                   elapsed_ms: u64,
                   device_process_present: Option<DeviceProcessPresence>| {
        Box::new(EmulatorControlFailure {
            error: control_failure_context(error),
            exit_code,
            output_summary,
            last_state,
            elapsed_ms,
            device_process_present,
        })
    };
    if exit_code != Some(0) {
        return Err(failure(
            DeviceError::fatal(format!(
                "MuMuManager {command} failed with {} ({})",
                output.status,
                envelope.as_deref().unwrap_or("no errcode envelope")
            ))
            .with_diagnostic(
                DeviceErrorCategory::ChildExit,
                crate::codes::DeviceStage::MumuManagerControlExit.location(),
            ),
            summary,
            None,
            elapsed_ms_between(started, runner.now()),
            failed_presence(action, None),
        ));
    }
    if let Some(envelope) = envelope {
        return Err(failure(
            DeviceError::fatal(format!(
                "MuMuManager {command} returned an error envelope with exit 0: {envelope}"
            ))
            .with_diagnostic(
                DeviceErrorCategory::Response,
                crate::codes::DeviceStage::MumuManagerControlErrcode.location(),
            ),
            summary,
            None,
            elapsed_ms_between(started, runner.now()),
            failed_presence(action, None),
        ));
    }
    let deadline = runner.now() + wait;
    let mut last_state: Option<InstanceState> = None;
    let mut expired_polls: u32 = 0;
    // EMU-BIND A (0.12.28): a Start's `info` reads that failed, and the last failure's text.
    let mut failed_reads: u32 = 0;
    let mut last_read_failure: Option<String> = None;
    // Workflow #381 B F2: the last listing's answer and when the next one may run.
    let mut listed: Option<DeviceProcessPresence> = None;
    let mut next_listing: Option<Duration> = None;
    loop {
        match runner.read_state(instance_index) {
            Ok(state) => {
                // Since 0.12.205: a launch error is a Start's alone (a Stop's answers still carry the
                // one of the launch before it), and the tool's own time-out of a launch leaves the
                // virtual machine coming up, so only another launch error ends a Start's wait.
                let launching = action != EmulatorInstanceAction::Stop;
                let started_late = launching && state.started_despite_launch_error();
                if launching
                    && !started_late
                    && !matches!(state.launch_err_code, 0 | MUMU_LAUNCH_TIMEOUT_ERR_CODE)
                {
                    let summary =
                        bounded_control_summary(format!("{summary}\n{}", state.summary_line()));
                    return Err(failure(
                        launch_error(&command, &index, &state, None),
                        summary,
                        Some(state),
                        elapsed_ms_between(started, runner.now()),
                        failed_presence(action, listed),
                    ));
                }
                if started_late || state.satisfies(action) {
                    // Workflow #381 B F2 (review M2): a Stop also needs the device process gone.
                    // The listing runs only now that `info` reports the process stopped, at most
                    // once per interval; a failed listing accepts `info`'s answer.
                    let confirmed = if action == EmulatorInstanceAction::Stop {
                        let now = runner.now();
                        if next_listing.is_none_or(|at| now >= at) {
                            next_listing = Some(now + MUMU_MANAGER_PROCESS_LIST_INTERVAL);
                            match runner.list_processes(MUMU_MANAGER_PROCESS_LIST_TIMEOUT) {
                                Ok(processes)
                                    if device_process_listed(&processes, instance_index) =>
                                {
                                    listed = Some(DeviceProcessPresence::Present);
                                    None
                                }
                                Ok(_) => Some(Some(DeviceProcessPresence::Absent)),
                                Err(_) => Some(Some(DeviceProcessPresence::Unknown)),
                            }
                        } else {
                            None
                        }
                    } else {
                        Some(None)
                    };
                    if let Some(device_process_present) = confirmed {
                        return Ok(EmulatorControlOutcome {
                            exit_code,
                            output_summary: summary,
                            instance_index,
                            process_started: state.process_started,
                            running: started_late || state.running(),
                            adb_port: state.adb_port,
                            launch_err_code: if started_late {
                                state.launch_err_code
                            } else {
                                0
                            },
                            player_state: state.player_state,
                            elapsed_ms: elapsed_ms_between(started, runner.now()),
                            device_process_present,
                            instance_name: state.instance_name,
                        });
                    }
                }
                last_state = Some(state);
            }
            // The poll's bound expired: no observation yet, keep polling until the deadline.
            Err(error)
                if error
                    .diagnostic()
                    .is_some_and(|diagnostic| diagnostic.stage() == MUMU_MANAGER_TIMEOUT_STAGE) =>
            {
                expired_polls += 1;
            }
            // EMU-BIND A (0.12.28): during a Start's readiness wait a failed `info` read is no
            // observation yet (on 10-29, MuMuManager 6.8.4.0 exited non-zero once while the VM
            // of the first launch after a reboot came up): the wait goes on to its deadline,
            // which carries the last failure. A non-zero `launch_err_code` still fails at once
            // (since 0.12.205 but for the tool's own time-out).
            Err(error) if action != EmulatorInstanceAction::Stop => {
                failed_reads += 1;
                last_read_failure = Some(error.message().to_owned());
            }
            // A Stop's failed read still ends the wait. EMU-BIND C (Fail Loud): the failure
            // carries the read's own text (its exit status, stdout and stderr) after the
            // control command's output.
            Err(error) => {
                let summary =
                    bounded_control_summary(format!("{summary}\ninfo: {}", error.message()));
                return Err(failure(
                    error,
                    summary,
                    None,
                    elapsed_ms_between(started, runner.now()),
                    failed_presence(action, listed),
                ));
            }
        }
        if runner.now() >= deadline {
            let read_failure = last_read_failure
                .as_ref()
                .map_or_else(String::new, |failure| format!("\ninfo: {failure}"));
            let summary = bounded_control_summary(format!(
                "{summary}\n{}{read_failure}",
                last_state.as_ref().map_or_else(
                    || "state: no observation".to_owned(),
                    InstanceState::summary_line
                )
            ));
            // Since 0.12.205: a Start whose last answer still carries the tool's launch time-out fails
            // for it, the whole wait its time; a Stop's wait knows no launch error.
            let error = match &last_state {
                Some(state)
                    if action != EmulatorInstanceAction::Stop && state.launch_err_code != 0 =>
                {
                    launch_error(&command, &index, state, Some(wait))
                }
                _ => DeviceError::fatal(format!(
                    "MuMuManager {command}: instance {index} did not reach the {} state within {} ms ({})",
                    match action {
                        EmulatorInstanceAction::Start | EmulatorInstanceAction::Restart => "running",
                        EmulatorInstanceAction::Stop => match listed {
                            Some(DeviceProcessPresence::Present) => {
                                "stopped (its device process is still listed)"
                            }
                            _ => "stopped",
                        },
                    },
                    wait.as_millis(),
                    if last_state.is_some() {
                        format!("last observation carried; {expired_polls} info poll(s) expired, {failed_reads} failed")
                    } else {
                        format!("no observation; {expired_polls} info poll(s) expired, {failed_reads} failed")
                    }
                ))
                .with_diagnostic(DeviceErrorCategory::Response, crate::codes::DeviceStage::MumuManagerWaitTimeout.location()),
            };
            return Err(failure(
                error,
                summary,
                last_state,
                elapsed_ms_between(started, runner.now()),
                failed_presence(action, listed),
            ));
        }
        runner.sleep(MUMU_MANAGER_STATE_POLL_INTERVAL);
    }
}

/// `mumu_manager_launch_error`: the launch error `state` carries for instance `index` after
/// `command`, and, when the wait went on after it (since 0.12.205), for how long (`waited`).
fn launch_error(
    command: &str,
    index: &str,
    state: &InstanceState,
    waited: Option<Duration>,
) -> DeviceError {
    let waited = waited.map_or_else(String::new, |waited| {
        format!(" and did not come up within {} ms", waited.as_millis())
    });
    DeviceError::fatal(format!(
        "MuMuManager {command}: instance {index} reports launch_err_code={} launch_err_msg={:?}{waited}",
        state.launch_err_code, state.launch_err_msg
    ))
    .with_diagnostic(
        DeviceErrorCategory::Response,
        crate::codes::DeviceStage::MumuManagerLaunchError.location(),
    )
}

/// Runs `info -v <index>` and reads the instance leniently: the flat single-instance shape
/// and the map shape are both accepted, and `adb_port` / `player_state` may be absent (a
/// stopped instance), and (since 0.12.200) so may a usable `name`. The booleans and a consistent
/// `index` are still required.
pub fn read_instance_state(
    mumu_manager_path: &Path,
    instance_index: u16,
) -> DeviceResult<InstanceState> {
    let index = instance_index.to_string();
    let args = ["info", "-v", index.as_str()];
    let document = run_json(mumu_manager_path, &args)?;
    parse_instance_document(&document, instance_index)
}

/// The `info -v <index>` document as [`read_instance_state`] reads it (Workflow #381 B, E-2):
/// the flat shape or the map shape, an `{"errcode","errmsg"}` envelope with `errcode != 0` a
/// typed failure.
pub(crate) fn parse_instance_document(
    document: &serde_json::Value,
    instance_index: u16,
) -> DeviceResult<InstanceState> {
    let index = instance_index.to_string();
    let args = ["info", "-v", index.as_str()];
    let Some(object) = document.as_object() else {
        return Err(shape_error(
            &args,
            "top-level instance object or a map keyed by instance index",
            document,
        ));
    };
    if let Some(envelope) = errcode_envelope(object) {
        return Err(DeviceError::fatal(format!(
            "MuMuManager {} returned an error envelope with exit 0: {envelope}",
            args.join(" ")
        ))
        .with_diagnostic(
            DeviceErrorCategory::Response,
            crate::codes::DeviceStage::MumuManagerErrcode.location(),
        ));
    }
    let entry = if object.contains_key("index") {
        object
    } else {
        let value = object.get(index.as_str()).ok_or_else(|| {
            shape_error(
                &args,
                &format!("a flat instance object or a map holding entry {index:?}"),
                document,
            )
        })?;
        let entry = value.as_object().ok_or_else(|| {
            shape_error(
                &args,
                &format!("object for instance entry {index:?}"),
                value,
            )
        })?;
        if let Some(envelope) = errcode_envelope(entry) {
            return Err(DeviceError::fatal(format!(
                "MuMuManager {} entry {index:?} carries an error envelope: {envelope}",
                args.join(" ")
            ))
            .with_diagnostic(
                DeviceErrorCategory::Response,
                crate::codes::DeviceStage::MumuManagerEntry.location(),
            ));
        }
        entry
    };
    parse_instance_state(entry, instance_index, &args)
}

fn parse_instance_state(
    entry: &serde_json::Map<String, serde_json::Value>,
    instance_index: u16,
    args: &[&str],
) -> DeviceResult<InstanceState> {
    let invalid = |name: &str, expected: &str, value: &serde_json::Value| {
        DeviceError::fatal(format!(
            "MuMuManager {} entry {instance_index} field {name:?} is not {expected}: {value}",
            args.join(" ")
        ))
        .with_diagnostic(
            DeviceErrorCategory::Response,
            crate::codes::DeviceStage::MumuManagerShape.location(),
        )
    };
    let required = |name: &str| {
        entry.get(name).ok_or_else(|| {
            DeviceError::fatal(format!(
                "MuMuManager {} entry {instance_index} is missing field {name:?}",
                args.join(" ")
            ))
            .with_diagnostic(
                DeviceErrorCategory::Response,
                crate::codes::DeviceStage::MumuManagerShape.location(),
            )
        })
    };
    let boolean = |name: &str| -> DeviceResult<bool> {
        let value = required(name)?;
        value
            .as_bool()
            .ok_or_else(|| invalid(name, "a boolean", value))
    };
    let index_value = required("index")?;
    if index_value
        .as_str()
        .and_then(|text| text.parse::<u16>().ok())
        != Some(instance_index)
    {
        return Err(invalid(
            "index",
            &format!("a string holding the requested index {instance_index}"),
            index_value,
        ));
    }
    let process_started = boolean("is_process_started")?;
    let android_started = boolean("is_android_started")?;
    let adb_port = match entry.get("adb_port") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => value
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .map(|port| (port != 0).then_some(port))
            .ok_or_else(|| invalid("adb_port", "a 16-bit port number", value))?,
    };
    let player_state = match entry.get("player_state") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(
            value
                .as_str()
                .filter(|text| {
                    text.len() <= MAX_MUMU_PLAYER_STATE_BYTES && !text.chars().any(char::is_control)
                })
                .ok_or_else(|| {
                    invalid(
                        "player_state",
                        &format!(
                            "a control-free string of at most {MAX_MUMU_PLAYER_STATE_BYTES} bytes"
                        ),
                        value,
                    )
                })?
                .to_owned(),
        ),
    };
    let launch_err_code = match entry.get("launch_err_code") {
        None | Some(serde_json::Value::Null) => 0,
        Some(value) => value
            .as_i64()
            .ok_or_else(|| invalid("launch_err_code", "an integer", value))?,
    };
    let launch_err_code = launch_error_of(entry, launch_err_code);
    let launch_err_msg = match entry.get("launch_err_msg") {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(value) => value
            .as_str()
            .ok_or_else(|| invalid("launch_err_msg", "a string", value))?
            .to_owned(),
    };
    // Since 0.12.200: a name out of the discovery's bounds is no name here, never a failed read: the
    // status is what the callers of before asked for, and it stands without one.
    let instance_name = entry
        .get("name")
        .and_then(serde_json::Value::as_str)
        .filter(|name| {
            !name.is_empty()
                && name.len() <= MAX_MUMU_INSTANCE_NAME_BYTES
                && !name.chars().any(char::is_control)
        })
        .map(str::to_owned);
    Ok(InstanceState {
        process_started,
        android_started,
        adb_port,
        player_state,
        launch_err_code,
        launch_err_msg,
        instance_name,
    })
}

/// Since 0.12.205: the launch error of an instance's `entry`, whose `launch_err_code` is
/// `launch_err_code`. The answer for one index has two members for an error, `launch_err_code` and
/// `error_code` (both 0 while nothing is wrong), and which of them carries the tool's launch time-out
/// was not observed: either one does. Any other `error_code` is not read, as before.
fn launch_error_of(
    entry: &serde_json::Map<String, serde_json::Value>,
    launch_err_code: i64,
) -> i64 {
    let error_code = entry.get("error_code").and_then(serde_json::Value::as_i64);
    if error_code == Some(MUMU_LAUNCH_TIMEOUT_ERR_CODE) {
        MUMU_LAUNCH_TIMEOUT_ERR_CODE
    } else {
        launch_err_code
    }
}

/// #402 HS-3 (design HS-M §4.1): the `state` that `control -v <index> app info -pkg <package>`
/// reports for one application package, by the vendor's documented values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MumuApplicationState {
    /// `running`: the application runs.
    Running,
    /// `stopped`: the application is installed and not started.
    Stopped,
    /// `not_installed`: the application is not installed.
    NotInstalled,
}

/// The stages of a refused [`read_application_state`] that answered something other than the
/// documented document; every other refusal gave no answer.
const APPLICATION_STATE_MALFORMED_STAGES: [Location; 4] = [
    crate::codes::DeviceStage::MumuManagerDecode.location(),
    crate::codes::DeviceStage::MumuManagerJson.location(),
    crate::codes::DeviceStage::MumuManagerOutputBound.location(),
    crate::codes::DeviceStage::MumuManagerShape.location(),
];

/// #402 HS-3 (design HS-M §4.1): runs `control -v <index> app info -pkg <package>` once, bounded
/// by `MUMU_MANAGER_COMMAND_TIMEOUT`, requiring exit 0 and strict UTF-8 JSON as every read here
/// does, and reads the application's state ([`parse_application_state`]). A refusal keeps its
/// typed stage (`mumu_manager_run`, `_timeout`, `_exit`, `_decode`, `_json`, `_output_bound`,
/// `_errcode`, `_shape`); [`application_state_read_problem`] tells a read that gave no answer
/// from one that answered something else.
pub fn read_application_state(
    mumu_manager_path: &Path,
    instance_index: u16,
    package: &str,
) -> DeviceResult<MumuApplicationState> {
    let index = instance_index.to_string();
    let args = [
        "control",
        "-v",
        index.as_str(),
        "app",
        "info",
        "-pkg",
        package,
    ];
    let document = run_json(mumu_manager_path, &args)?;
    parse_application_state(&document, instance_index, package)
}

/// #402 HS-3: the document `control -v <index> app info -pkg <package>` answers, as the vendor
/// documents it: one object whose `state` is `running`, `stopped` or `not_installed`. An
/// `{"errcode","errmsg"}` envelope with `errcode != 0` is a typed failure
/// (`mumu_manager_errcode`); any other document, a `state` of another value included, is
/// `mumu_manager_shape`.
pub fn parse_application_state(
    document: &serde_json::Value,
    instance_index: u16,
    package: &str,
) -> DeviceResult<MumuApplicationState> {
    let index = instance_index.to_string();
    let args = [
        "control",
        "-v",
        index.as_str(),
        "app",
        "info",
        "-pkg",
        package,
    ];
    let Some(object) = document.as_object() else {
        return Err(shape_error(
            &args,
            "a top-level object with a string \"state\" field",
            document,
        ));
    };
    if let Some(envelope) = errcode_envelope(object) {
        return Err(DeviceError::fatal(format!(
            "MuMuManager {} returned an error envelope with exit 0: {envelope}",
            args.join(" ")
        ))
        .with_diagnostic(
            DeviceErrorCategory::Response,
            crate::codes::DeviceStage::MumuManagerErrcode.location(),
        ));
    }
    match object.get("state").and_then(serde_json::Value::as_str) {
        Some("running") => Ok(MumuApplicationState::Running),
        Some("stopped") => Ok(MumuApplicationState::Stopped),
        Some("not_installed") => Ok(MumuApplicationState::NotInstalled),
        _ => Err(shape_error(
            &args,
            "an object whose \"state\" is \"running\", \"stopped\" or \"not_installed\"",
            document,
        )),
    }
}

/// #402 HS-3: what a refused [`read_application_state`] means for the index it was to resolve:
/// [`crate::NemuAppIndexProblem::InfoMalformed`] when `MuMuManager` answered something other than
/// the documented document (not UTF-8, not JSON, over the output bound, another shape);
/// [`crate::NemuAppIndexProblem::InfoUnavailable`] otherwise (no run, an expired bound, a
/// non-zero exit, an error envelope, or a failure of the caller's own before the read).
pub fn application_state_read_problem(error: &DeviceError) -> crate::NemuAppIndexProblem {
    match error.diagnostic() {
        Some(diagnostic) if APPLICATION_STATE_MALFORMED_STAGES.contains(&diagnostic.stage()) => {
            crate::NemuAppIndexProblem::InfoMalformed
        }
        _ => crate::NemuAppIndexProblem::InfoUnavailable,
    }
}

fn trim_json_bytes(bytes: &[u8]) -> &[u8] {
    let text = bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(bytes);
    let start = text
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(text.len());
    let end = text
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map_or(start, |position| position + 1);
    &text[start..end.max(start)]
}

/// `control` stdout+stderr, lossily decoded, labelled, control characters other than `\n`,
/// `\r`, `\t` stripped and bounded to `MAX_EMULATOR_CONTROL_SUMMARY_BYTES`.
fn control_output_summary(stdout: &[u8], stderr: &[u8]) -> String {
    bounded_control_summary(format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(stdout).trim_end(),
        String::from_utf8_lossy(stderr).trim_end()
    ))
}

fn bounded_control_summary(mut text: String) -> String {
    text.retain(|character| !character.is_control() || matches!(character, '\n' | '\r' | '\t'));
    if text.trim().is_empty() {
        text = "no output".to_owned();
    }
    if text.len() > MAX_EMULATOR_CONTROL_SUMMARY_BYTES {
        let mut end = MAX_EMULATOR_CONTROL_SUMMARY_BYTES - 3;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("...");
    }
    text
}

fn shape_error(args: &[&str], expected: &str, value: &serde_json::Value) -> DeviceError {
    let mut rendered = value.to_string();
    if rendered.len() > 512 {
        let mut end = 512;
        while !rendered.is_char_boundary(end) {
            end -= 1;
        }
        rendered.truncate(end);
        rendered.push_str("...");
    }
    DeviceError::fatal(format!(
        "MuMuManager {} output is not {expected}: {rendered}",
        args.join(" ")
    ))
    .with_diagnostic(
        DeviceErrorCategory::Response,
        crate::codes::DeviceStage::MumuManagerShape.location(),
    )
}

/// Runs one read-only subcommand, requires exit 0 and strict UTF-8 stdout, and parses JSON.
fn run_json(mumu_manager_path: &Path, args: &[&str]) -> DeviceResult<serde_json::Value> {
    let path = mumu_manager_path.to_str().ok_or_else(|| {
        DeviceError::fatal(format!(
            "MuMuManager path is not valid UTF-8: {}",
            mumu_manager_path.display()
        ))
        .with_diagnostic(
            DeviceErrorCategory::BackendLaunch,
            crate::codes::DeviceStage::MumuManagerPath.location(),
        )
    })?;
    let output = run_raw_with_timeout(
        MUMU_MANAGER_PROGRAM,
        path,
        args,
        MUMU_MANAGER_COMMAND_TIMEOUT,
    )
    .map_err(|error| {
        error.with_diagnostic_if_absent(
            DeviceErrorCategory::BackendLaunch,
            crate::codes::DeviceStage::MumuManagerRun.location(),
        )
    })?;
    if output.stdout.len() > MAX_MUMU_MANAGER_OUTPUT_BYTES {
        return Err(DeviceError::fatal(format!(
            "MuMuManager {} produced {} stdout bytes, over the {MAX_MUMU_MANAGER_OUTPUT_BYTES} byte bound",
            args.join(" "),
            output.stdout.len()
        ))
        .with_diagnostic(DeviceErrorCategory::Response, crate::codes::DeviceStage::MumuManagerOutputBound.location()));
    }
    let stdout = decode_adb_text(output.stdout, "stdout", args);
    let stderr = decode_adb_text(output.stderr, "stderr", args);
    if !output.status.success() {
        let envelope = serde_json::from_str::<serde_json::Value>(stdout.text.trim())
            .ok()
            .and_then(|value| value.as_object().and_then(errcode_envelope))
            .unwrap_or_else(|| "no errcode envelope".to_owned());
        return Err(DeviceError::fatal(format!(
            "MuMuManager {} failed with {} ({envelope})\nstdout:\n{}\nstderr:\n{}",
            args.join(" "),
            output.status,
            stdout.diagnostic_text(),
            stderr.diagnostic_text()
        ))
        .with_diagnostic(
            DeviceErrorCategory::ChildExit,
            crate::codes::DeviceStage::MumuManagerExit.location(),
        ));
    }
    if stdout.lossy {
        return Err(DeviceError::fatal(format!(
            "MuMuManager {} stdout is not valid UTF-8: {}",
            args.join(" "),
            stdout.diagnostic_text()
        ))
        .with_diagnostic(
            DeviceErrorCategory::Response,
            crate::codes::DeviceStage::MumuManagerDecode.location(),
        ));
    }
    serde_json::from_str(stdout.text.trim_start_matches('\u{feff}').trim()).map_err(|error| {
        DeviceError::fatal(format!(
            "MuMuManager {} stdout is not JSON: {error}\nstdout:\n{}",
            args.join(" "),
            stdout.text
        ))
        .with_diagnostic(
            DeviceErrorCategory::Protocol,
            crate::codes::DeviceStage::MumuManagerJson.location(),
        )
    })
}

/// One `MuMuPlayer*` entry under the standard Windows uninstall keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegistryUninstallEntry {
    pub(crate) key_path: String,
    pub(crate) install_root: PathBuf,
    pub(crate) display_version: Option<String>,
}

/// Reads only the standard uninstall values `InstallLocation`, `DisplayIcon` and
/// `DisplayVersion` of `MuMuPlayer*` subkeys. `HKLM\SOFTWARE\Netease` and
/// `HKCU\SOFTWARE\Netease` carry per-user identifiers and are never opened.
#[cfg(windows)]
mod registry {
    use super::RegistryUninstallEntry;
    use crate::{
        DeviceError, DeviceErrorCategory, DeviceResult, MumuInstallSource, NemuResolutionContext,
        NemuResolutionReason,
    };
    use std::path::{Path, PathBuf};
    use std::ptr;
    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ,
        REG_VALUE_TYPE, RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };

    const UNINSTALL_KEYS: [(&str, &str); 3] = [
        (
            "HKLM",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            "HKLM",
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            "HKCU",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];
    const MAX_KEY_NAME_CHARS: usize = 256;
    const MAX_VALUE_BYTES: u32 = 32 * 1024;

    struct OpenKey(HKEY);

    impl Drop for OpenKey {
        fn drop(&mut self) {
            // SAFETY: the handle was returned by a successful RegOpenKeyExW and is closed once.
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn hive(label: &str) -> HKEY {
        if label == "HKLM" {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        }
    }

    fn registry_error(stage: &'static str, key_path: &str, code: WIN32_ERROR) -> DeviceError {
        DeviceError::fatal(format!(
            "Windows registry {stage} failed for {key_path}: win32 error {code}"
        ))
        .with_diagnostic(
            DeviceErrorCategory::Native,
            crate::codes::DeviceStage::MumuManagerRegistry.location(),
        )
    }

    fn entry_invalid(key_path: &str, detail: String) -> DeviceError {
        DeviceError::fatal(format!(
            "registry uninstall entry {key_path} is not usable: {detail}"
        ))
        .with_nemu_resolution_context_if_absent(
            NemuResolutionContext::new(NemuResolutionReason::RegistryEntryInvalid)
                .with_source(MumuInstallSource::RegistryUninstall),
        )
    }

    fn open(parent: HKEY, sub_key: &str, key_path: &str) -> DeviceResult<Option<OpenKey>> {
        let mut handle: HKEY = ptr::null_mut();
        // SAFETY: the subkey is NUL-terminated UTF-16 and the out pointer is valid.
        let status =
            unsafe { RegOpenKeyExW(parent, wide(sub_key).as_ptr(), 0, KEY_READ, &mut handle) };
        match status {
            ERROR_SUCCESS => Ok(Some(OpenKey(handle))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            code => Err(registry_error("open", key_path, code)),
        }
    }

    fn sub_key_names(key: &OpenKey, key_path: &str) -> DeviceResult<Vec<String>> {
        let mut names = Vec::new();
        let mut index = 0_u32;
        loop {
            let mut buffer = [0_u16; MAX_KEY_NAME_CHARS];
            let mut length = buffer.len() as u32;
            // SAFETY: the buffer and length pointer are valid for the call; unused outputs are null.
            let status = unsafe {
                RegEnumKeyExW(
                    key.0,
                    index,
                    buffer.as_mut_ptr(),
                    &mut length,
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            match status {
                ERROR_SUCCESS => {}
                ERROR_NO_MORE_ITEMS => return Ok(names),
                code => return Err(registry_error("enumerate", key_path, code)),
            }
            let name = String::from_utf16(&buffer[..length as usize]).map_err(|_| {
                registry_error(
                    "enumerate (non-UTF-16 subkey name)",
                    key_path,
                    ERROR_SUCCESS,
                )
            })?;
            names.push(name);
            index += 1;
        }
    }

    /// Reads one `REG_SZ`/`REG_EXPAND_SZ` value; any other type is a typed shape error.
    fn string_value(key: &OpenKey, key_path: &str, name: &str) -> DeviceResult<Option<String>> {
        let wide_name = wide(name);
        let mut value_type: REG_VALUE_TYPE = 0;
        let mut size = 0_u32;
        // SAFETY: a null data pointer requests the size only; the other pointers are valid.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                wide_name.as_ptr(),
                ptr::null(),
                &mut value_type,
                ptr::null_mut(),
                &mut size,
            )
        };
        match status {
            ERROR_SUCCESS => {}
            ERROR_FILE_NOT_FOUND => return Ok(None),
            code => return Err(registry_error("query", key_path, code)),
        }
        if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
            return Err(entry_invalid(
                key_path,
                format!(
                    "value {name:?} has registry type {value_type}, expected REG_SZ or REG_EXPAND_SZ"
                ),
            ));
        }
        if size > MAX_VALUE_BYTES {
            return Err(entry_invalid(
                key_path,
                format!("value {name:?} is {size} bytes, over the {MAX_VALUE_BYTES} byte bound"),
            ));
        }
        let mut buffer = vec![0_u16; (size as usize).div_ceil(2)];
        let mut written = size;
        // SAFETY: the buffer holds `size` bytes and `written` starts at that capacity.
        let status = unsafe {
            RegQueryValueExW(
                key.0,
                wide_name.as_ptr(),
                ptr::null(),
                &mut value_type,
                buffer.as_mut_ptr().cast::<u8>(),
                &mut written,
            )
        };
        if status != ERROR_SUCCESS || written > size {
            return Err(entry_invalid(
                key_path,
                format!("value {name:?} changed while being read (status {status})"),
            ));
        }
        buffer.truncate((written as usize) / 2);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        let text = String::from_utf16(&buffer)
            .map_err(|_| entry_invalid(key_path, format!("value {name:?} is not UTF-16")))?;
        Ok(Some(text))
    }

    fn install_root_from(entry: &OpenKey, key_path: &str) -> DeviceResult<PathBuf> {
        if let Some(location) = string_value(entry, key_path, "InstallLocation")?
            .map(|value| value.trim().trim_matches('"').to_owned())
            .filter(|value| !value.is_empty())
        {
            return Ok(PathBuf::from(location));
        }
        let icon = string_value(entry, key_path, "DisplayIcon")?
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                entry_invalid(
                    key_path,
                    "InstallLocation and DisplayIcon are both empty".into(),
                )
            })?;
        let icon = icon.trim_matches('"');
        let icon_path = match icon.rsplit_once(',') {
            Some((path, suffix)) if suffix.bytes().all(|byte| byte.is_ascii_digit()) => path,
            _ => icon,
        };
        Path::new(icon_path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .ok_or_else(|| {
                entry_invalid(
                    key_path,
                    format!("DisplayIcon {icon:?} has no parent directory"),
                )
            })
    }

    pub(super) fn mumu_uninstall_entries() -> DeviceResult<Vec<RegistryUninstallEntry>> {
        let mut entries = Vec::new();
        for (hive_label, uninstall) in UNINSTALL_KEYS {
            let uninstall_path = format!(r"{hive_label}\{uninstall}");
            let Some(parent) = open(hive(hive_label), uninstall, &uninstall_path)? else {
                continue;
            };
            for name in sub_key_names(&parent, &uninstall_path)? {
                if !name.to_ascii_lowercase().starts_with("mumuplayer") {
                    continue;
                }
                let key_path = format!(r"{uninstall_path}\{name}");
                let Some(entry) = open(parent.0, &name, &key_path)? else {
                    continue;
                };
                let install_root = install_root_from(&entry, &key_path)?;
                let display_version = string_value(&entry, &key_path, "DisplayVersion")?
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty());
                entries.push(RegistryUninstallEntry {
                    key_path,
                    install_root,
                    display_version,
                });
            }
        }
        Ok(entries)
    }
}

#[cfg(not(windows))]
mod registry {
    use super::RegistryUninstallEntry;
    use crate::{
        DeviceError, DeviceResult, MumuInstallSource, NemuResolutionContext, NemuResolutionReason,
    };

    pub(super) fn mumu_uninstall_entries() -> DeviceResult<Vec<RegistryUninstallEntry>> {
        Err(DeviceError::fatal(
            "the Windows uninstall registry source is unavailable on this platform",
        )
        .with_nemu_resolution_context_if_absent(
            NemuResolutionContext::new(NemuResolutionReason::RegistrySourceUnavailable)
                .with_source(MumuInstallSource::RegistryUninstall),
        ))
    }
}
