// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::ActingdCode;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::resource_declaration::{
    ProcedureBindingConfigFile, ScheduledExecutionConfigFile,
};
use actingcommand_contract::{
    ApprovalDecisionRecord, ApprovalDisposition, ApprovalTarget, ContainedTaskRequest,
    DeviceSystem, InstanceId, InstanceResourcePackage, InstanceResourcePackageKind,
    RuntimeConfigManifest,
};
use actingcommand_device::{
    AcibCaptureSource, AcibKeySalt, AdbConfig, CaptureBackendChoice, CaptureBackendConfig,
    CaptureBackendName, DeviceKind, DeviceSerial, DeviceTarget, EnvOverrides, Frame,
    HandsetApplication, MaaTouchConfig, MinitouchConfig, PixelFormat, TouchBackendChoice,
    TouchBackendConfig,
};
use actingcommand_execution_kernel::PreparedContainedTask;
use actingcommand_policy::{
    CatalogDocumentSource, CatalogSources, EvaluationFacts, EvaluationResources, MAX_APPROVAL_REFS,
    MAX_CATALOG_BYTES, MAX_DOCUMENT_BYTES, MAX_REFERENCES_PER_TASK, MAX_TASKS, compile_catalog,
};
use actingcommand_runtime_config::performance::{monitor, pacing};
use actingcommand_runtime_host::{
    AddedInstance, CatalogTransitionRequest, DiscoverySpec, ExecutionBackendProvider,
    ExecutionBackendRegistration, ExecutionBackendRegistry, FixtureInstanceSpec, GovernancePolicy,
    HandsetEndpoint, InstanceMode, InstanceSpec, PerformanceControlConfig,
    PerformanceMonitorConfig, PolicyCadence, PolicyInputSnapshot, ProcedureBinding,
    ProcedureManifest, ProviderAssembly, RecognitionVisionProvider, RuntimeHostConfig,
    RuntimeHostError, VisionFfiProvider, VisionSpec,
};
use actingcommand_vision_ffi::{
    AdapterSource, CudaDeviceSelector, DIRECTML_RUNTIME_PIN, DirectmlAdapterResolution,
    DirectmlDeviceSelector, DirectmlRuntimePin, GpuFallback, GpuUnavailableReason,
    OnnxExecutionProvider, PinnedFileCheck, SystemAdapterSource, VISION_MODELS_DIRECTORY,
    VISION_RUNTIME_DIRECTORY, VisionGpuCode, VisionListingCode, VisionModelListing,
    VisionRuntimeSpec, list_vision_models, resolve_directml_adapter,
};
use serde::{Deserialize, Deserializer};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) mod ac_adb;
mod device_binding;
// Workflow #437 MAPP-1: the device groups, derived at assembly.
mod device_group;
pub(crate) use device_group::DeviceGroups;
// Workflow #384 D2-S2.
pub(super) mod recognition_package;
pub(crate) use device_binding::DeviceRefusal;
// Test-only: Workflow #513 B1-H1, the private binding rows of the gate of the daemon's reader.
#[cfg(test)]
pub(crate) use device_binding::write_private_file_for_test;
mod manifest;
#[cfg(test)]
pub(crate) use manifest::env_overrides_subsystem;
mod provider_startup;
pub(crate) use provider_startup::device_failure_outcome;
// Test-only: Workflow #382 A-6 (test plan v2.2 §4 #13), the start's configuration refusals.
#[cfg(test)]
mod gate_382_a6;
// Test-only: Workflow #390 DISC-1 (host gate 99), the startup discovery's bounded retry.
#[cfg(test)]
mod gate_390_disc1;
// Test-only: Workflow #427-B, the heavy-dispatch limits and `performance.pacing.max_concurrent_runs`
// reach the controller in every pacing mode.
#[cfg(test)]
mod gate_427b;
// Test-only: RB-2, the `host` section's keys and the start's own priorities through a fake
// system.
#[cfg(test)]
mod gate_rb2;
// Test-only: the adb gate, S0, the port of the adb server the start's adb commands use.
#[cfg(test)]
mod gate_adb_port;
// Test-only: STORE-FG-2 (T10), the `store_foreground` section refuses a configured instance's
// own application.
#[cfg(test)]
mod gate_store_fg2;
// Test-only: the `named_tap` section of Workflow #515 NAMED-TAP is removed (0.12.185,
// `actingd-config` 64); a file that still names it is refused.
#[cfg(test)]
mod gate_515_named_tap;
// Test-only: Workflow #432 AGT-1a, the `agent_wake` section's keys, row and refusals.
#[cfg(test)]
mod gate_agt_1a;
// Test-only: Workflow #501 S2, the `external_runners` section's refusals, its files at assembly
// and the host's recheck of them.
#[cfg(test)]
mod gate_501_s2;
// Test-only: External runners R1, the application and the folder an external runner is attached by.
#[cfg(test)]
mod gate_external_r1;
// Test-only: #402 HS-1, the instances' backend rows and `nemu_app_index` as revision 26 reads it.
#[cfg(test)]
mod gate_hs1;
// Test-only: Workflow #407 GPU-1 D, the `directml` vision section (revision 27), its startup
// record and its check-config report, over a fake adapter source and a fixture runtime pin.
#[cfg(test)]
mod gate_407_gpu1d;
// Test-only: Workflow #437 MAPP-1, the device groups' form, rules and map at assembly and after a
// fake discovery.
#[cfg(test)]
mod gate_mapp1;
// Test-only: Workflow #453 S2, an entry's `start_paused` at assembly and in check-config.
#[cfg(test)]
mod gate_453_s2;
// Test-only: the console's live view, S6, check-config's notes of the entries of
// `live_view.display_stream.instances` that never get a stream.
#[cfg(test)]
mod gate_live_view_s6;
// Test-only: Workflow #479 F-2, an iOS handset's `device.system`, its binding by key and its
// registration, which opens nothing.
#[cfg(test)]
mod gate_479_f2;
// Test-only: Workflow #479 F-3a fix round 1, check-config's note `device_acib_missing`.
#[cfg(test)]
mod gate_479_f3a;
// Test-only: Workflow #479 G1, handsets of one device group bound to one device, and the group
// rules on the device each handset is bound to.
#[cfg(test)]
mod gate_479_g1;
// Test-only: Workflow #479 INST-H, check-config's `--device-bindings <file>` and the state the
// Lab's two swaps leave when stopped between them.
#[cfg(test)]
mod gate_479_insth;
// Test-only: Workflow #452, the real assembly judges the candidate the Lab's rescue module's
// `instance add` composes (its fixture, crates/lab-rescue/tests/fixtures/inst5-application-id.json).
#[cfg(test)]
mod gate_452_inst5;
// Test-only: #455 P1, adapted by #455 P2: this build names `pool_list_rows`, so it composes a
// `schedule.json` that requires it.
#[cfg(test)]
mod gate_455_p1;
// Test-only: Workflow #477 CV-2, this build names `catalog_business`, so it composes a
// `schedule.json` that requires it with the root's `pack-catalog.json`.
#[cfg(test)]
mod gate_477_cv2;
// Test-only: #455 B3-P, this build names `pool_target_defaults`, so it composes a `schedule.json`
// that requires it.
#[cfg(test)]
mod gate_455_b3p;

// Test-only: #477 CK-1, this build names `clock_monthly`, so it composes a `schedule.json` whose
// rule's clock is monthly.
#[cfg(test)]
mod gate_477_ck1;

// Test-only: #455 SL1, this build names `pool_spend_line`, so it composes a `schedule.json` whose
// pool writes `spend_line`.
#[cfg(test)]
mod gate_455_sl1;

// Test-only: #455 RR3b, this build names `pool_goal_tiers`, so it composes a `schedule.json` whose
// pool writes `goal_tiers`.
#[cfg(test)]
mod gate_455_rr3b;

// Test-only: #503 FIXV, this build names `fixed_value_any`, so it composes a `schedule.json` whose
// rule writes a negative fixed value beside a production of a priced pool.
#[cfg(test)]
mod gate_503_fixv;

// Test-only: Workflow #515 T3, an Android handset's `android_user_id` and `launch_component`, their
// refusal on every other kind, and one package under two Android users in one device group.
#[cfg(test)]
mod gate_515_t3;
// Test-only: Workflow #515 ACIPB-WIRE, the values `acipb` of `touch_backend` and
// `capture_backend`: an Android handset takes them, an emulator and an iOS handset do not.
#[cfg(test)]
mod gate_515_acipb_wire;
// Test-only: Workflow #515 CONFIG-PREFLIGHT, check-config's `--instructions` checks the records a
// start writes of the configuration in effect over them.
#[cfg(test)]
mod gate_515_preflight;

const CONFIG_SCHEMA_VERSION: &str = "actingcommand.actingd.config.v1";
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
const MAX_TIMEOUT_MS: u64 = 120_000;
const MAX_FIXTURE_FRAMES: usize = 32;
const MAX_FIXTURE_FRAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_FIXTURE_RESIDENT_BYTES: usize = 32 * 1024 * 1024;
const MAX_FIXTURE_INPUTS: u16 = 32;
/// Workflow #318 cfg4: the most `governance.allowed_clients` entries a file may name.
const MAX_GOVERNANCE_ALLOWED_CLIENTS: usize = 32;
/// Workflow #288: the admission deadline of one digest-named `resource_package` directory.
const RESOURCE_PACKAGE_DIRECTORY_DEADLINE: Duration = Duration::from_secs(60);
/// Workflow #360: the vision root's default name under the install root or the configuration
/// file's directory.
const DEFAULT_VISION_ROOT: &str = "vision";
/// The governance identity card `client` of the daemon's own policy driver connection; it is
/// always allowed, whatever `governance.allowed_clients` names.
pub(super) const GOVERNANCE_POLICY_DRIVER_CLIENT: &str = "actingd-policy-driver";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ActingdConfigFile {
    schema_version: String,
    state_root: PathBuf,
    bind_host: String,
    /// Defaulted scalars stay `Option` so the manifest can tell an explicit value
    /// from the library default; `assemble` applies the default.
    #[serde(default)]
    bind_port: Option<u16>,
    secret_fingerprint_salt: String,
    // Workflow #513 A1 (`actingd-config` revision 44): `device_diagnostic_mode` and
    // `frame_retention_enabled` are retired; a file that names either is refused as an unknown
    // member. The device diagnostic mode is always `shadow` and the frame cleaner always runs.
    #[serde(default)]
    capacity_thresholds: Option<actingcommand_contract::CapacityThresholds>,
    /// Workflow #375 R5c: whether each 30 s error window drops its interior near-duplicates
    /// (default `true`). Ordinary frames are always deduplicated and have no key.
    // Interface anchor `actingd-config` revision 4 (contracts/component-interfaces.md): a Runtime
    // up to v0.11.4 refuses a file that names either dedup switch; one that names neither keeps
    // its revision. Raise the revision in distribution/windows/component-interfaces.json.
    #[serde(default)]
    frame_retention_dedup_error: Option<bool>,
    /// Workflow #375 R5c: whether Lab output drops its interior near-duplicates (default
    /// `false`); Lab operation evidence is never deduplicated.
    #[serde(default)]
    frame_retention_dedup_lab: Option<bool>,
    /// #422 LN-7c Q (`crates/runtime-config`, `frame_retention`): the evidence-frame rule's age in
    /// days (default 15, `1..=3650`, settable); the configuration mechanism checks and reports it
    /// in `config.parameters.top_level`.
    // Interface anchor `actingd-config` revision 16 (contracts/component-interfaces.md): a Runtime
    // before LN-7c Q refuses a file that names it; a file that does not keeps its revision.
    #[serde(default)]
    frame_retention_evidence_max_age_days: Option<serde_json::Value>,
    /// The frame cleaner's age for the diagnostic JSON objects of ended runs, in days (`1..=3650`,
    /// settable, no default anywhere: a file that does not name it leaves every JSON object as it
    /// is); the configuration mechanism checks it and reports it in `config.parameters.top_level`
    /// only for a file that names it (`crates/runtime-config`, `frame_retention`).
    // Interface anchor `actingd-config` revision 50 (contracts/component-interfaces.md): a Runtime
    // before it refuses a file that names the key, because the file denies unknown members; a file
    // that does not name it keeps its revision.
    #[serde(default)]
    frame_retention_diagnostic_max_age_days: Option<serde_json::Value>,
    /// Workflow #389 U-2 (model §4.1): the Lab's two options, option one (authoring) and option
    /// two (debugging); absent means not installed. Read and reported only until U-6
    /// (`crates/runtime-config`, `lab_module`); only `actingctl install` writes them (acsetup
    /// through it; Workflow #429 R-0).
    // Interface anchor `actingd-config` revision 5 (contracts/component-interfaces.md): a Runtime
    // before v0.12.0 refuses a file that names either key; one that names neither keeps its
    // revision.
    #[serde(default)]
    lab_module_authoring: Option<bool>,
    #[serde(default)]
    lab_module_debugging: Option<bool>,
    /// Workflow #318 cfg4: the retired shared governance secret. Kept only so a file that
    /// still names the key, whatever its value, is refused with the precise
    /// `governance_capability_retired` instead of the generic decode failure.
    #[serde(
        default,
        rename = "governance_capability",
        deserialize_with = "retired_key_present"
    )]
    governance_capability_retired: bool,
    /// Workflow #318 cfg4: which governance identity cards the daemon accepts.
    #[serde(default)]
    governance: Option<GovernanceConfigFile>,
    // Workflow #513 A3 (`actingd-config` revision 46): the section `agent_dispatcher`
    // (`max_attempts`, `max_session_ms`, `max_projection_events`) is retired with the agent
    // dispatcher; a file that still names it is refused as an unknown member.
    #[serde(default)]
    policy: Option<PolicyConfigFile>,
    /// Workflow #360: the retired v0.3 provider manifest. Kept only so a file that still
    /// names the key, whatever its value, is refused with `vision_provider_manifest_retired`;
    /// the `vision` section replaces it.
    // Interface anchor `actingd-config` (contracts/component-interfaces.md): raise its revision
    // in distribution/windows/component-interfaces.json when older writers' files are refused.
    #[serde(
        default,
        rename = "vision_provider_manifest",
        deserialize_with = "retired_key_present"
    )]
    vision_provider_manifest_retired: bool,
    /// Workflow #360: the vision root and execution provider; absent means no vision.
    #[serde(default)]
    vision: Option<VisionConfigFile>,
    /// Explicit MuMu install root: the highest-priority `MuMuManager.exe` discovery source.
    #[serde(default)]
    mumu_root: Option<PathBuf>,
    /// Workflow #318 (cfg2): the pressure streaks; Workflow #385 P-c: the whole `performance`
    /// section (`crates/runtime-config`), the streaks keeping their members, each member
    /// optional; the defaults file holds every default.
    #[serde(default)]
    performance: Option<actingcommand_runtime_config::PerformanceFile>,
    /// Workflow #318 (cfg2): daemon-level device tool paths, applied to every device
    /// instance's backend configuration; absent fields keep today's env / discovery /
    /// bundled-tool behaviour.
    #[serde(default)]
    device_paths: Option<DevicePathsConfigFile>,
    /// Workflow #318 (cfg3): whether the `ACTINGCOMMAND_*` environment fallbacks
    /// (`EnvOverrides::VARIABLES`) are read at all (default `false`). Off, a set variable is
    /// ignored and named as `env_override_ignored:<VAR>`, never silently used.
    #[serde(default)]
    allow_env_overrides: Option<bool>,
    /// Workflow #373 NAV-6: the installed standard packs (`standard_packs.root`), read at
    /// startup. Workflow #387 D1c: the section's file is `crates/runtime-config`'s, and the key
    /// is reported in `config.parameters.standard_packs`. Workflow #373 NAV-3a (M-373 §4.3):
    /// every prerequisite and return-home package is found in its registries, so the retired
    /// `prerequisite_packages` and `return_home_packages` are unknown members
    /// (`config_decode_failed`).
    #[serde(default)]
    standard_packs: Option<actingcommand_runtime_config::StandardPacksFile>,
    /// Workflow #387 D1c: the recovery ladder (`recovery_ladder.*`) and the Runtime-held keys
    /// (`host_claims.*`), each member optional; the defaults file holds every default.
    #[serde(default)]
    recovery_ladder: Option<actingcommand_runtime_config::RecoveryLadderFile>,
    #[serde(default)]
    host_claims: Option<actingcommand_runtime_config::HostClaimsFile>,
    /// Workflow #386 SR-1: the scheduling rules (`scheduling.*`), each member optional; the
    /// defaults file holds every default.
    #[serde(default)]
    scheduling: Option<actingcommand_runtime_config::SchedulingFile>,
    /// Workflow #383 AO-1: the ledger observer (`ledger_observer.*`, `contracts/ledger-observer.md`
    /// §15), each member optional; the defaults file holds every default.
    #[serde(default)]
    ledger_observer: Option<actingcommand_runtime_config::LedgerObserverFile>,
    /// Workflow #398 RD-2: the wired device link of a handset (`device_link.*`, model-398 §4.6),
    /// each member optional; the defaults file holds every default.
    #[serde(default)]
    device_link: Option<actingcommand_runtime_config::DeviceLinkFile>,
    /// Workflow #398 RD-5b: a handset's device state (`device_state.*`, model-398 §7.8), each
    /// member optional; the defaults file holds every default.
    #[serde(default)]
    device_state: Option<actingcommand_runtime_config::DeviceStateFile>,
    /// Workflow #390 DISC-1: how often a start tries the instance discovery again while it is
    /// unavailable (`startup_discovery.*`), each member optional; the defaults file holds every
    /// default.
    #[serde(default)]
    startup_discovery: Option<actingcommand_runtime_config::StartupDiscoveryFile>,
    /// Workflow #406 T12: how a box press's point is drawn and how long its landing points are
    /// remembered (`touch.*`), each member optional; the defaults file holds every default.
    // Interface anchor `actingd-config` revision 7 (contracts/component-interfaces.md): a Runtime
    // before T12 refuses a file that names the section, because the file denies unknown members;
    // a file that does not name it keeps its revision.
    #[serde(default)]
    touch: Option<actingcommand_runtime_config::TouchFile>,
    /// #411 A50: how long a restart waits for its old VM to exit
    /// (`emulator_control.restart_exit_wait_ms`), optional; the defaults file holds the default.
    // Interface anchor `actingd-config` revision 8 (contracts/component-interfaces.md): a Runtime
    // before #411 A50 refuses a file that names the section, because the file denies unknown
    // members; a file that does not name it keeps its revision.
    #[serde(default)]
    emulator_control: Option<actingcommand_runtime_config::EmulatorControlFile>,
    /// Workflow #511 HOSTDESK-2: the desktop the emulator host program's next start belongs on,
    /// the background desktop's name and how long a second read takes to confirm a service
    /// running twice (`emulator_host.*`), each member optional; the defaults file holds every
    /// default. Interface anchor: see the type (`actingd-config` revision 38).
    #[serde(default)]
    emulator_host: Option<actingcommand_runtime_config::EmulatorHostFile>,
    /// #411 A66: how long a start may take before the watchdog and `actingctl start` call it
    /// `start_timeout` (`watchdog.start_window_ms`), optional; the defaults file holds the
    /// default. actingd checks it and never uses it.
    // Interface anchor `actingd-config` revision 11 (contracts/component-interfaces.md): a Runtime
    // before #411 A66 refuses a file that names the section, because the file denies unknown
    // members; a file that does not name it keeps its revision.
    #[serde(default)]
    watchdog: Option<actingcommand_runtime_config::watchdog::WatchdogFile>,
    /// PERF-B1 (Workflow #407 B1): the kernel's keys (`execution.*`), so far its capture cadence:
    /// the largest capture interval a package may declare and the back-off of a step's wait over
    /// unchanged frames (`execution.capture.*`), each member optional; the defaults file holds
    /// every default.
    // Interface anchor `actingd-config` revision 11 (contracts/component-interfaces.md): a Runtime
    // before PERF-B1 refuses a file that names the section, because the file denies unknown
    // members; a file that does not name it keeps its revision.
    #[serde(default)]
    execution: Option<actingcommand_runtime_config::ExecutionFile>,
    /// Workflow #407 PF-1: how many bytes of a stream one capacity decision covers
    /// (`artifact_store.stream_admit_chunk_bytes`); the defaults file holds the default.
    // Interface anchor `actingd-config` revision 24 (contracts/component-interfaces.md): a Runtime
    // before PF-1 refuses a file that names the section, because the file denies unknown members;
    // a file that does not name it keeps its revision.
    #[serde(default)]
    artifact_store: Option<actingcommand_runtime_config::artifact_store::ArtifactStoreFile>,
    /// IDLE-1 (Alice's ruling 41): what the Runtime does with an instance that has no task soon
    /// (`idle.*`), each member optional; the defaults file holds every default.
    // Interface anchor `actingd-config` revision 12 (contracts/component-interfaces.md): a Runtime
    // before IDLE-1 refuses a file that names the section, because the file denies unknown
    // members; a file that does not name it keeps its revision. Revision 28 (IDLE-2): the value
    // `auto` of `idle.action` and the members `return_home_min_gap_ms` and
    // `stop_emulator_min_gap_ms`, which a Runtime before IDLE-2 refuses. Revision 57 (Workflow #526
    // A1): the value `return_home` of `idle.action`, which a Runtime of revision 56 refuses.
    #[serde(default)]
    idle: Option<actingcommand_runtime_config::IdleFile>,
    /// Workflow #392 DA-4b-D (Alice's ruling 69): where the declared safe areas live and the
    /// model every instance declares unless it names its own (`display_safe_area.*`), each member
    /// optional; the defaults file holds every default.
    // Interface anchor `actingd-config` revision 15 (contracts/component-interfaces.md): a Runtime
    // before DA-4b-D refuses a file that names the section, because the file denies unknown
    // members; a file that does not name it keeps its revision.
    #[serde(default)]
    display_safe_area: Option<actingcommand_runtime_config::DisplaySafeAreaFile>,
    /// Workflow #421 INST-1: the waits, attempts, margins and guard values of `actingctl
    /// install` (`install.*`), each member optional; the defaults file holds every default.
    /// actingd checks the section and never uses it.
    // Interface anchor `actingd-config` revision 17 (contracts/component-interfaces.md): a Runtime
    // before Workflow #421 INST-1 refuses a file that names the section, because the file denies
    // unknown members; a file that does not name it keeps its revision.
    #[serde(default)]
    install: Option<actingcommand_runtime_config::install::InstallFile>,
    /// RB-2 (Alice's ruling of 2026-10-29 10:2x): the memory and I/O priority actingd gives its
    /// own process at start (`host.*`), each member optional; the defaults file holds both
    /// defaults (`normal`).
    // Interface anchor `actingd-config` revision 20 (contracts/component-interfaces.md): a Runtime
    // before RB-2 refuses a file that names the section, because the file denies unknown members;
    // a file that does not name it keeps its revision.
    #[serde(default)]
    host: Option<actingcommand_runtime_config::HostFile>,
    /// Since 0.12.195: the port of the adb server the Runtime and its programs use
    /// (`adb_gate.server_port`), optional; the defaults file holds adb's own.
    // Interface anchor `actingd-config` revision 72 (contracts/component-interfaces.md): a Runtime
    // before it refuses a file that names the section, because the file denies unknown members; a
    // file that does not name it keeps its revision.
    #[serde(default)]
    adb_gate: Option<actingcommand_runtime_config::AdbGateFile>,
    /// STORE-FG-2 (Alice's ruling of 2026-10-29 10:1x; design-store-fg §2.2): the store
    /// applications a store update package may tap in
    /// (`store_foreground.allowed_application_ids`); the defaults file holds `[]`.
    // Interface anchor `actingd-config` revision 21 (contracts/component-interfaces.md): a Runtime
    // before STORE-FG-2 refuses a file that names the section, because the file denies unknown
    // members; a file that does not name it keeps its revision.
    #[serde(default)]
    store_foreground: Option<actingcommand_runtime_config::StoreForegroundFile>,
    // Interface anchor `actingd-config` revision 64 (contracts/component-interfaces.md; 0.12.185;
    // the coordinator's rulings of 12-25 on the foreground gate): the section `named_tap`
    // (`allowed_application_ids`, revision 56) is removed with the named tap; a file that still
    // names it is refused as an unknown member.
    /// The console's live view, S2: how many views may be open, the frames a second each
    /// performance level allows them and the original tier's largest picture (`live_view.*`), and
    /// (S6) the stream the Runtime manages for them (`live_view.display_stream.*`), each member
    /// optional; the defaults file holds every default.
    // Interface anchor `actingd-config` revision 61 (contracts/component-interfaces.md): a Runtime
    // before it refuses a file that names the section, because the file denies unknown members; a
    // file that does not name it keeps its revision. Revision 63: the same for its member
    // `display_stream`, which the section denies before S6.
    #[serde(default)]
    live_view: Option<actingcommand_runtime_config::LiveViewFile>,
    /// Workflow #432 AGT-1a: the Runtime's messages to registered channels (`agent_wake.*`), whole
    /// or absent, with no default anywhere. Interface anchor: see the type.
    #[serde(default)]
    agent_wake: Option<actingcommand_runtime_config::AgentWakeFile>,
    /// Workflow #501 S2: the programs an external step may run on this machine, with their files
    /// and optional digests (`external_runners`), only from this file; no default. The
    /// configuration mechanism checks the value's shape, the assembly the files and (External
    /// runners R1) the application each entry is attached to and its folder on the disk.
    // Interface anchor `actingd-config` revision 49 (contracts/component-interfaces.md): a Runtime
    // before Workflow #501 S2 refuses a file that names the member, because the file denies unknown
    // members; a file that does not name it keeps its revision. The members of an entry are read by
    // `actingcommand_runtime_config::external_runners`, whose rows carry their revisions (71 the
    // last).
    #[serde(default)]
    external_runners: Option<serde_json::Value>,
    instances: Vec<InstanceConfig>,
    #[serde(skip)]
    source_root: PathBuf,
    /// Workflow #387 D1b (`config.selection`): the file's `sha256:<hex>` as `load_for` read it
    /// and, for an installed Runtime, the configuration generation acsetup committed.
    #[serde(skip)]
    config_sha256: Option<String>,
    #[serde(skip)]
    config_generation: Option<u64>,
    /// The install root the daemon runs from, when it runs from one (set by `load_for`).
    #[serde(skip)]
    install_root: Option<PathBuf>,
    /// Workflow #421 INST-1: the install root check-config's `--install-root` names, judged in
    /// place of the running executable's (the adb, the default vision root).
    #[serde(skip)]
    install_root_override: Option<PathBuf>,
    /// Workflow #479 INST-H: the binding file check-config's `--device-bindings <file>` names, read
    /// in place of the state root's private file; a start never sets it.
    #[serde(skip)]
    device_bindings_override: Option<PathBuf>,
    /// Workflow #513 B1-1a: the file `load_for` read, after the installation's selection.
    #[serde(skip)]
    config_path: PathBuf,
    /// Workflow #513 B1-1a (`instance_change.rs`): the file's canonical form, its bytes as one JSON
    /// value, as `load_for` read them; `None` for a file `load_for` did not read.
    #[serde(skip)]
    canonical: Option<serde_json::Value>,
}

/// Workflow #375 R5c: the frame classes' dedup switches the file names, else their defaults
/// (error windows on, Lab output off); a start and `ledger-maintenance` (#422 LN-7c V) read them
/// alike.
fn frame_retention_dedup(error: Option<bool>, lab: Option<bool>) -> (bool, bool) {
    (error.unwrap_or(true), lab.unwrap_or(false))
}

/// Workflow #387 D1c: one instance's stuck-recovery settings from the rows the configuration
/// mechanism resolved: its `stuck_recovery` and `stuck_recovery_cooldown_secs`, which take the
/// `recovery_ladder` section's values when the file names neither.
fn stuck_recovery_settings(
    parameters: &[actingcommand_contract::ConfigParameter],
    instance_id: &str,
) -> Result<actingcommand_contract::InstanceStuckRecovery, Code> {
    let value = |member: &str| {
        let key = actingcommand_runtime_config::instance_key(instance_id, member);
        parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .map(|parameter| parameter.value.clone())
    };
    match (
        value(actingcommand_runtime_config::STUCK_RECOVERY),
        value(actingcommand_runtime_config::STUCK_RECOVERY_COOLDOWN_SECS),
    ) {
        (
            Some(actingcommand_contract::FactScalar::Boolean(enabled)),
            Some(actingcommand_contract::FactScalar::Integer(cooldown_secs)),
        ) => Ok(actingcommand_contract::InstanceStuckRecovery {
            enabled,
            cooldown_secs: u32::try_from(cooldown_secs)
                .map_err(|_| ActingdCode::StuckRecoveryCooldownInvalid.code())?,
        }),
        _ => Err(ActingdCode::ConfigManifestInvalid.code()),
    }
}

/// Workflow #385 P-c: the values of the `performance` section the start-up assembly reads
/// (PERF §10.1, §10.3), from the rows the configuration mechanism resolved: every key of the
/// monitor's row (PM-CFG: through runtime-config; a value that breaks a rule is refused there,
/// naming its key, into `refused`), and the controller's clock jump and heavy-dispatch limits,
/// which the host took from code constants until now.
fn performance_settings(
    parameters: &[actingcommand_contract::ConfigParameter],
    refused: &mut Option<Outcome>,
) -> Result<(PerformanceMonitorConfig, PerformanceControlConfig), Code> {
    let value = |key: &str| {
        parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .map(|parameter| &parameter.value)
    };
    let small = |key: &str| match value(key) {
        Some(actingcommand_contract::FactScalar::Integer(number)) => {
            u16::try_from(*number).map_err(|_| ActingdCode::ConfigManifestInvalid.code())
        }
        _ => Err(ActingdCode::ConfigManifestInvalid.code()),
    };
    let clock_jump = match value(pacing::CLOCK_JUMP_MS) {
        Some(actingcommand_contract::FactScalar::DurationMs(ms)) => Duration::from_millis(*ms),
        _ => return Err(ActingdCode::ConfigManifestInvalid.code()),
    };
    // Workflow #427-B: optional, no default; a configuration that does not name it has no row.
    let max_concurrent_runs = match value(pacing::MAX_CONCURRENT_RUNS) {
        None => None,
        Some(_) => Some(small(pacing::MAX_CONCURRENT_RUNS)?),
    };
    // Workflow #385 PM-CFG (PERF §10.1; register §5 "Read by P-m"): the monitor, its sampler
    // and the controller read every key of the row in effect.
    let monitor =
        monitor::MonitorSettings::parse(&|key: &str| value(key).cloned()).map_err(|failure| {
            *refused = Some(failure.outcome());
            failure.failure_code().code()
        })?;
    let monitor_config = PerformanceMonitorConfig::default().with_settings(&monitor);
    let control_config = PerformanceControlConfig::default()
        .with_clock_jump_threshold(clock_jump)
        .with_heavy_dispatch_limits(
            small(pacing::HEAVY_DISPATCH_LIMIT_NORMAL)?,
            small(pacing::HEAVY_DISPATCH_LIMIT_PAUSED)?,
        )
        .with_heavy_threshold_milli(monitor.heavy_threshold_milli)
        .with_max_concurrent_runs(max_concurrent_runs);
    Ok((monitor_config, control_config))
}

/// Daemon-level device tool paths. Each set path must be absolute and exist
/// (`device_path_invalid`); it is then passed to the backend configuration it names.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct DevicePathsConfigFile {
    /// `NemuIpcConfig.nemu_folder`: the MuMu installation root Nemu IPC connects to.
    #[serde(default)]
    nemu_folder: Option<PathBuf>,
    /// `NemuIpcConfig.dll_path`: the Nemu IPC capture DLL.
    #[serde(default)]
    nemu_ipc_dll: Option<PathBuf>,
    /// `DroidcastRawConfig.local_apk`: the DroidCast_raw APK pushed to the device.
    #[serde(default)]
    droidcast_apk: Option<PathBuf>,
    /// `MinitouchConfig.local_path`; a per-instance `minitouch_local_path` wins over it.
    #[serde(default)]
    minitouch_path: Option<PathBuf>,
    /// `MaaTouchConfig.local_path`; a per-instance `maatouch_local_path` wins over it.
    #[serde(default)]
    maatouch_path: Option<PathBuf>,
}

impl DevicePathsConfigFile {
    /// Every configured path with its manifest name, in a fixed order.
    fn entries(&self) -> [(&'static str, Option<&Path>); 5] {
        [
            ("nemu_folder", self.nemu_folder.as_deref()),
            ("nemu_ipc_dll", self.nemu_ipc_dll.as_deref()),
            ("droidcast_apk", self.droidcast_apk.as_deref()),
            ("minitouch_path", self.minitouch_path.as_deref()),
            ("maatouch_path", self.maatouch_path.as_deref()),
        ]
    }

    /// A configured path must be absolute and exist; nothing is opened or resolved.
    fn validate(&self) -> Result<(), Code> {
        for (_, path) in self.entries() {
            if let Some(path) = path
                && (path.as_os_str().is_empty()
                    || !path.is_absolute()
                    || fs::metadata(path).is_err())
            {
                return Err(ActingdCode::DevicePathInvalid.code());
            }
        }
        Ok(())
    }
}

/// `governance { allowed_clients }` (Workflow #318 cfg4): the identity card `client` names
/// the daemon accepts, each following the card's rule (`1..=64` bytes of `[A-Za-z0-9._-]`),
/// at most 32, no duplicates. Without the section any well-formed card is accepted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GovernanceConfigFile {
    allowed_clients: Vec<String>,
}

impl GovernanceConfigFile {
    /// The host policy: the named clients plus the daemon's own policy driver.
    fn policy(&self) -> Result<GovernancePolicy, Code> {
        let mut allowed = BTreeSet::new();
        if self.allowed_clients.len() > MAX_GOVERNANCE_ALLOWED_CLIENTS {
            return Err(ActingdCode::GovernanceAllowedClientsInvalid.code());
        }
        for client in &self.allowed_clients {
            if actingcommand_contract::validate_governance_client(client).is_err()
                || !allowed.insert(client.clone())
            {
                return Err(ActingdCode::GovernanceAllowedClientsInvalid.code());
            }
        }
        allowed.insert(GOVERNANCE_POLICY_DRIVER_CLIENT.to_owned());
        Ok(GovernancePolicy {
            allowed_clients: Some(allowed),
        })
    }
}

/// Present whatever the value: only called by serde when the key is in the file.
fn retired_key_present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer)?;
    Ok(true)
}

/// Workflow #360: the `vision` section. The vision root holds `ort\` (ONNX Runtime) and
/// `models\<name>\`, one folder per model; models are listed at startup and each is read,
/// hashed and loaded on its first use.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VisionConfigFile {
    /// `cpu`, `cuda` or (Workflow #407 GPU-1 D) `directml`, for every OCR and NN model of the
    /// process.
    // Interface anchor `actingd-config` revision 27 (contracts/component-interfaces.md): Runtime
    // 0.12.43 refuses `directml` (an unknown value) and `directml_device` and `gpu_fallback` (the
    // section denies unknown members); a file that names none of them keeps its revision.
    execution_provider: OnnxExecutionProvider,
    /// Required for `cuda`, refused for `cpu` and `directml`.
    #[serde(default)]
    cuda_device: Option<CudaDeviceSelector>,
    /// Workflow #407 GPU-1 D (design §1.2): the one DXGI adapter `directml` runs on, by its
    /// stable identity `dxgi-pci:<vendor>:<device>:<subsys>:<rev>`; required for `directml`,
    /// refused for `cpu` and `cuda`. It names no DXGI index and no LUID.
    #[serde(default)]
    directml_device: Option<DirectmlDeviceSelector>,
    /// Workflow #407 GPU-1 D (design §1.2): what the process does when DirectML cannot be used,
    /// `cpu` (the default when absent: the work goes on on the CPU, with one warning) or
    /// `refuse` (OCR requests fail); only with `directml`. Like the whole section it takes
    /// effect at the next Runtime start and is no setting a running Runtime changes.
    #[serde(default)]
    gpu_fallback: Option<GpuFallback>,
    /// Overrides the default root (`<install root>\vision`, else `<config dir>\vision`); a
    /// relative path resolves against the configuration file's directory.
    #[serde(default)]
    root: Option<PathBuf>,
}

impl VisionConfigFile {
    fn assemble(
        self,
        source_root: &Path,
        install_root: Option<&Path>,
    ) -> Result<ConfiguredVision, Code> {
        // Workflow #407 GPU-1 D (design §1.2): `directml` needs its adapter selector and names
        // no CUDA selector; `cpu` and `cuda` name neither DirectML member.
        let directml = match (
            self.execution_provider,
            &self.cuda_device,
            self.directml_device,
            self.gpu_fallback,
        ) {
            (OnnxExecutionProvider::Cpu, None, None, None) => None,
            (OnnxExecutionProvider::Cuda, Some(selector), None, None)
                if selector.validate().is_ok() =>
            {
                None
            }
            (OnnxExecutionProvider::Directml, None, Some(device), gpu_fallback)
                if device.validate().is_ok() =>
            {
                Some(ConfiguredDirectml {
                    device,
                    gpu_fallback: gpu_fallback.unwrap_or_default(),
                    pin: DIRECTML_RUNTIME_PIN,
                    adapters: Arc::new(SystemAdapterSource),
                })
            }
            _ => return Err(ActingdCode::VisionConfigInvalid.code()),
        };
        let (configured, base) = match self.root {
            Some(root) if root.as_os_str().is_empty() => {
                return Err(ActingdCode::VisionConfigInvalid.code());
            }
            Some(root) => (root, source_root.to_path_buf()),
            None => (
                PathBuf::from(DEFAULT_VISION_ROOT),
                install_root.unwrap_or(source_root).to_path_buf(),
            ),
        };
        Ok(ConfiguredVision {
            configured,
            base,
            install_root: install_root.map(Path::to_path_buf),
            execution_provider: self.execution_provider,
            cuda_device: self.cuda_device,
            directml,
        })
    }
}

/// The assembled `vision` section: where the vision root is and how it was chosen. Nothing
/// is read until provider startup or `check-config` inspects it.
pub(super) struct ConfiguredVision {
    /// The configured root, or `vision` for the default.
    configured: PathBuf,
    /// What a relative `configured` resolves against: the configuration file's directory, or
    /// the install root for the default when the daemon runs from one.
    base: PathBuf,
    /// The install root; a vision root inside one of its program slots is refused.
    install_root: Option<PathBuf>,
    execution_provider: OnnxExecutionProvider,
    cuda_device: Option<CudaDeviceSelector>,
    /// Workflow #407 GPU-1 D: the DirectML part of a `directml` section, absent otherwise.
    directml: Option<ConfiguredDirectml>,
}

/// Workflow #407 GPU-1 D (design §1.2-§1.4, §5): the DirectML part of a `directml` section, with
/// what it is checked against: the runtime pin and the system's DXGI adapters (a test gives a
/// fixture pin and a fake adapter source).
pub(super) struct ConfiguredDirectml {
    device: DirectmlDeviceSelector,
    gpu_fallback: GpuFallback,
    pin: DirectmlRuntimePin,
    adapters: Arc<dyn AdapterSource + Send + Sync>,
}

/// Workflow #407 GPU-1 D (design §1.4, §2.5): what a `directml` section finds before ONNX
/// Runtime is initialised: every adapter and the one the identity resolves to, and why DirectML
/// cannot be used when it cannot. Neither startup nor check-config fails on it; the first OCR
/// model load decides again, and that decision is the one in effect.
pub(super) struct DirectmlFinding {
    pub(super) resolution: DirectmlAdapterResolution,
    /// Why DirectML cannot be used, with its `vision_gpu_unavailable` warning (no `stage` yet);
    /// `None` when the adapter resolves and `ort\DirectML.dll` is the pinned one.
    unavailable: Option<(GpuUnavailableReason, Outcome)>,
}

impl DirectmlFinding {
    /// Why DirectML cannot be used, `None` when it can.
    pub(super) fn unavailable(&self) -> Option<GpuUnavailableReason> {
        self.unavailable.as_ref().map(|(reason, _)| *reason)
    }

    /// The warning `vision_gpu_unavailable` at `stage`, `None` when DirectML can be used.
    pub(super) fn warning(&self, stage: crate::codes::ActingdLocation) -> Option<Outcome> {
        self.unavailable
            .as_ref()
            .map(|(_, warning)| warning.clone().stage(stage))
    }
}

impl ConfiguredDirectml {
    pub(super) fn device(&self) -> &DirectmlDeviceSelector {
        &self.device
    }

    pub(super) const fn gpu_fallback(&self) -> GpuFallback {
        self.gpu_fallback
    }

    /// Test-only: the runtime pin and the adapter source the section is checked against.
    #[cfg(test)]
    pub(super) fn set_probe(
        &mut self,
        pin: DirectmlRuntimePin,
        adapters: Arc<dyn AdapterSource + Send + Sync>,
    ) {
        self.pin = pin;
        self.adapters = adapters;
    }

    /// Design §5: ONNX Runtime's DirectML build under `ort\` must be the pinned one,
    /// `onnxruntime.dll` and then `onnxruntime_providers_shared.dll`; a file that is missing,
    /// differs from the pin or cannot be read refuses the root (`vision_runtime_unavailable`
    /// with the file as `path`, the OS failure as its link). `DirectML.dll` is not checked
    /// here: without it the process runs on the CPU ([`Self::find`]).
    fn check_runtime_pin(&self, root: &Path) -> Result<(), VisionRefusal> {
        let directory = root.join(VISION_RUNTIME_DIRECTORY);
        for pinned in [&self.pin.onnxruntime, &self.pin.providers_shared] {
            let path = directory.join(pinned.file_name);
            let checked = pinned.check(&path);
            let state = checked.state;
            if state == actingcommand_contract::outcome::FileState::Ok {
                continue;
            }
            return Err(VisionRefusal {
                code: ActingdCode::VisionRuntimeUnavailable.code(),
                message: format!(
                    "{} is not the pinned file of ONNX Runtime {}'s DirectML build ({state}; the pin is {} B with SHA-256 {}), which execution_provider directml needs",
                    path.display(),
                    self.pin.onnxruntime_version,
                    pinned.size,
                    pinned.sha256
                ),
                cause: checked.os_cause,
                path: Some(path),
            });
        }
        Ok(())
    }

    /// Design §1.3, §1.4: resolves the configured adapter over the adapter source and judges
    /// `ort\DirectML.dll` (`library`, its check against the pin): a library that is missing is
    /// `directml_library_missing`, one that differs or cannot be read
    /// `directml_library_mismatch` (with the OS failure as the warning's link), and otherwise
    /// the adapter resolution decides. The adapters are listed either way.
    pub(super) fn find(&self, library: &PinnedFileCheck) -> DirectmlFinding {
        use actingcommand_contract::outcome::FileState;
        let resolution = resolve_directml_adapter(&*self.adapters, &self.device);
        let warning = |reason: GpuUnavailableReason| {
            Outcome::new(VisionGpuCode::VisionGpuUnavailable)
                .execution_provider(OnnxExecutionProvider::Directml)
                .gpu_unavailable_reason(reason)
                .gpu_fallback(self.gpu_fallback)
        };
        let unavailable =
            match library.state {
                FileState::Missing => {
                    let reason = GpuUnavailableReason::DirectmlLibraryMissing;
                    Some((reason, warning(reason)))
                }
                // The last two are of an external runner's folder; a pinned file has neither.
                FileState::Sha256Mismatch
                | FileState::Unreadable
                | FileState::HomeShared
                | FileState::HomeUnresolved => {
                    let reason = GpuUnavailableReason::DirectmlLibraryMismatch;
                    let outcome = match library.os_cause.clone() {
                        Some(cause) => warning(reason).caused_by(cause),
                        None => warning(reason),
                    };
                    Some((reason, outcome))
                }
                FileState::Ok => resolution.decision.as_ref().err().map(|unavailable| {
                    (unavailable.reason, unavailable.outcome(self.gpu_fallback))
                }),
            };
        DirectmlFinding {
            resolution,
            unavailable,
        }
    }
}

/// What one inspection of the vision root found: the cheap listing startup and
/// `check-config` share. No model file is read and no library is loaded.
pub(super) struct VisionInventory {
    /// The canonical vision root.
    pub(super) root: PathBuf,
    pub(super) models_dir: PathBuf,
    pub(super) runtime: VisionRuntimeSpec,
    pub(super) listing: VisionModelListing,
    /// Workflow #407 GPU-1 D: for a `directml` section, `ort\DirectML.dll` against the runtime
    /// pin; `None` for every other provider.
    pub(super) directml_library: Option<PinnedFileCheck>,
}

/// Why a vision root cannot be used: the classification and its message.
pub(super) struct VisionRefusal {
    pub(super) code: Code,
    pub(super) message: String,
    /// The foreign failure behind the refusal, when the OS reported one (ledger revision 3:
    /// the provider startup record carries it as the refusal's `caused_by` link).
    pub(super) cause: Option<Outcome>,
    /// Workflow #407 GPU-1 D: the runtime file a `vision_runtime_unavailable` names (its `path`),
    /// when one file is at fault.
    pub(super) path: Option<PathBuf>,
}

impl VisionRefusal {
    /// The refusal's outcome: its code, the file at fault as `path`, the OS failure as its
    /// `caused_by` link.
    pub(super) fn outcome(&self) -> Outcome {
        let outcome = Outcome::new(self.code);
        let outcome = match &self.path {
            Some(path) => outcome.path(path),
            None => outcome,
        };
        match self.cause.clone() {
            Some(cause) => outcome.caused_by(cause),
            None => outcome,
        }
    }
}

impl ConfiguredVision {
    pub(super) fn configured(&self) -> &Path {
        &self.configured
    }

    pub(super) fn base(&self) -> &Path {
        &self.base
    }

    pub(super) const fn execution_provider(&self) -> OnnxExecutionProvider {
        self.execution_provider
    }

    /// Workflow #407 GPU-1 D: the DirectML part of a `directml` section.
    pub(super) fn directml(&self) -> Option<&ConfiguredDirectml> {
        self.directml.as_ref()
    }

    /// Test-only: the DirectML part, to give it a fixture pin and a fake adapter source.
    #[cfg(test)]
    pub(super) fn directml_mut(&mut self) -> Option<&mut ConfiguredDirectml> {
        self.directml.as_mut()
    }

    /// Lists the vision root: the root must exist outside the install root's program slots,
    /// `models\` must be readable and hold at least one folder, and `ort\onnxruntime.dll` must
    /// be present (with the CUDA provider library for `cuda`). A folder that breaks the
    /// folder rule is listed as invalid, not refused. Workflow #407 GPU-1 D (design §5): for
    /// `directml` ONNX Runtime's DirectML build must be the pinned one (`onnxruntime.dll` and
    /// `onnxruntime_providers_shared.dll`, both hashed), and `ort\DirectML.dll` is hashed
    /// against the pin and reported, never refused.
    pub(super) fn inspect(&self) -> Result<VisionInventory, VisionRefusal> {
        let root = self.resolve_root()?;
        let models_dir = root.join(VISION_MODELS_DIRECTORY);
        let listing = list_vision_models(&models_dir).map_err(|error| VisionRefusal {
            code: VisionListingCode::VisionRootUnavailable.code(),
            message: error.message().to_owned(),
            cause: error.os_cause().cloned(),
            path: None,
        })?;
        let runtime_unavailable = |error: actingcommand_vision_ffi::VisionFfiError| VisionRefusal {
            code: ActingdCode::VisionRuntimeUnavailable.code(),
            message: error.message().to_owned(),
            cause: error.os_cause().cloned(),
            path: None,
        };
        let (runtime, directml_library) = match &self.directml {
            None => (
                VisionRuntimeSpec::from_vision_root(
                    &root,
                    self.execution_provider,
                    self.cuda_device.clone(),
                )
                .map_err(runtime_unavailable)?,
                None,
            ),
            Some(directml) => {
                directml.check_runtime_pin(&root)?;
                let runtime = VisionRuntimeSpec::from_vision_root_directml(
                    &root,
                    directml.device.clone(),
                    directml.gpu_fallback,
                )
                .map_err(runtime_unavailable)?;
                // The file a DirectML run loads before ONNX Runtime (`ort\DirectML.dll`).
                let library = root
                    .join(VISION_RUNTIME_DIRECTORY)
                    .join(directml.pin.directml.file_name);
                (runtime, Some(directml.pin.directml.check(&library)))
            }
        };
        if listing.ocr.is_empty() && listing.nn.is_empty() && listing.invalid.is_empty() {
            return Err(VisionRefusal {
                code: VisionListingCode::VisionModelsEmpty.code(),
                message: format!("{} holds no model folder", models_dir.display()),
                cause: None,
                path: None,
            });
        }
        Ok(VisionInventory {
            root,
            models_dir,
            runtime,
            listing,
            directml_library,
        })
    }

    /// Workflow #453 S7: the vision root as startup resolves it, the first part of
    /// [`Self::inspect`]: the configured root (or `vision`) against its base, canonical; one that
    /// does not resolve is `vision_root_unavailable` with the OS failure as its link, one inside a
    /// program slot of the install root `vision_root_in_program_slot`. `actingd vision check`
    /// resolves the root it compares with this.
    pub(super) fn resolve_root(&self) -> Result<PathBuf, VisionRefusal> {
        let configured = if self.configured.is_absolute() {
            self.configured.clone()
        } else {
            self.base.join(&self.configured)
        };
        let root = fs::canonicalize(&configured).map_err(|error| VisionRefusal {
            code: VisionListingCode::VisionRootUnavailable.code(),
            message: format!(
                "vision root {} is unavailable: {error}",
                configured.display()
            ),
            cause: Some(Outcome::from_io_error(
                &error,
                actingcommand_contract::outcome::IoOp::Canonicalize,
            )),
            path: None,
        })?;
        if let Some(install_root) = &self.install_root
            && ["A", "B"]
                .into_iter()
                .any(|slot| root.starts_with(install_root.join(slot)))
        {
            return Err(VisionRefusal {
                code: ActingdCode::VisionRootInProgramSlot.code(),
                message: format!(
                    "vision root {} lies inside a program slot of the install root {}; keep it outside A and B",
                    root.display(),
                    install_root.display()
                ),
                cause: None,
                path: None,
            });
        }
        Ok(root)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyConfigFile {
    facts: EvaluationFacts,
    resources: EvaluationResources,
    /// ROUT-L RL-1b (frozen model v1.0 §3.3, §6.4; a dual source for one release): absent means
    /// composer mode, in which the scheduler workbench composes the rules from the standard
    /// packs of the games in use (`standard_packs.root` is then required), and
    /// `catalog_approval_ids` and `procedure_manifest` are absent or empty.
    // Interface anchor `actingd-config` revision 12 (contracts/component-interfaces.md): an
    // earlier Runtime refuses a file without it.
    #[serde(default)]
    catalog: Option<PolicyCatalogConfigFile>,
    #[serde(default)]
    catalog_approval_ids: Vec<String>,
    #[serde(default)]
    procedure_manifest: Vec<ProcedureBindingConfigFile>,
    /// Workflow #361 A: the explicit transition to another catalog id or to a generation that
    /// was active before; absent means the forward-only rule.
    // Interface anchor `actingd-config` revision 3 (contracts/component-interfaces.md): raise its
    // revision in distribution/windows/component-interfaces.json when older readers refuse this.
    #[serde(default)]
    catalog_transition: Option<CatalogTransitionConfigFile>,
    // Workflow #513 A2 (`actingd-config` revision 45): `policy.monitor`, the policy monitor's
    // connection to its own Runtime and its retry (Workflow #397), is retired with the retry; a
    // file that names it is refused as an unknown member. The monitor has sent no request to its
    // Runtime since Workflow #383 AO-7.
}

/// `policy.catalog_transition` (Workflow #361 A): `kind` is `replace`, and the transition is
/// applied only while `expected_active_catalog_hash` is the active generation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogTransitionConfigFile {
    kind: String,
    expected_active_catalog_hash: String,
}

impl CatalogTransitionConfigFile {
    fn request(&self) -> Result<CatalogTransitionRequest, Code> {
        if self.kind != "replace" {
            return Err(ActingdCode::CatalogTransitionKindUnknown.code());
        }
        let canonical = self
            .expected_active_catalog_hash
            .strip_prefix("sha256:")
            .is_some_and(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            });
        if !canonical {
            return Err(ActingdCode::CatalogTransitionInvalid.code());
        }
        Ok(CatalogTransitionRequest::replace(
            self.expected_active_catalog_hash.clone(),
        ))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyCatalogConfigFile {
    tasks: PathBuf,
    pools: PathBuf,
    activity: PathBuf,
    timeline: PathBuf,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstanceConfig {
    alias: String,
    instance_id: InstanceId,
    #[serde(default)]
    application_id: Option<String>,
    /// Discovery binding key: the MuMu instance index reported by `MuMuManager info -v all`.
    #[serde(default)]
    instance_index: Option<u16>,
    /// Discovery binding key: the exact MuMu instance name. At most one key may be set.
    #[serde(default)]
    instance_name: Option<String>,
    /// The MuMu application clone a Nemu touch drives (0 is the main application). #402 HS-1:
    /// an emulator entry may name it whatever its backends, and Nemu touch no longer needs it.
    /// #402 HS-3: a named index wins; without one the paired open resolves it from MuMuManager.
    // Interface anchor `actingd-config` revision 26: Runtime 0.12.38 refuses an entry whose Nemu
    // touch leaves it out (`nemu_paired_input_configuration_missing`) or whose other touch backend
    // names it (`nemu_app_index_requires_paired_input`).
    #[serde(default)]
    nemu_app_index: Option<u32>,
    #[serde(default)]
    adb_path: Option<String>,
    #[serde(default)]
    serial: Option<String>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    connect: Option<bool>,
    #[serde(default)]
    touch_backend: Option<String>,
    #[serde(default)]
    capture_backend: Option<String>,
    #[serde(default)]
    command_timeout_ms: Option<u64>,
    #[serde(default)]
    maatouch_local_path: Option<PathBuf>,
    #[serde(default)]
    minitouch_local_path: Option<PathBuf>,
    #[serde(default)]
    push_touch_tool: Option<bool>,
    #[serde(default)]
    handshake_timeout_ms: Option<u64>,
    #[serde(default)]
    shutdown_timeout_ms: Option<u64>,
    #[serde(default)]
    tap_hold_ms: Option<u64>,
    /// Slice #316-B3: the contained task the host runs by itself after a successful
    /// `emulator start` / `restart` of this instance; absent means nothing is pulled.
    #[serde(default)]
    startup_package: Option<StartupPackageConfigFile>,
    /// Slice #324-r1: the instance's default resource package, a local package file or
    /// package directory. A relative path resolves against the configuration file's
    /// directory, as `startup_package.package` does; see `validate_resource_packages`.
    #[serde(default)]
    resource_package: Option<PathBuf>,
    /// Workflow #384 D2-S2 (D2 model §3.2, v1.4.2): the instance's recognition maintenance
    /// package, `{package}`: a location only, never a digest. A relative path resolves against
    /// the configuration file's directory; nothing is opened at assembly.
    // Interface anchor `actingd-config` revision 5 (contracts/component-interfaces.md): an
    // earlier Runtime refuses a file that names it; declared once for v0.12.0 (#378 A8).
    #[serde(default)]
    recognition_package: Option<RecognitionPackageConfigFile>,
    /// Slice #316-B4: `false` turns the stuck-recovery ladder off for this instance
    /// (default `true`).
    #[serde(default)]
    stuck_recovery: Option<bool>,
    /// Slice #316-B4: at most one stuck-recovery ladder per this many seconds (default 600,
    /// `1..=86400`).
    #[serde(default)]
    stuck_recovery_cooldown_secs: Option<u32>,
    /// Workflow #398 RD-4 (model-398 v1.1 §6.2): the ladder profile this instance climbs by,
    /// before the `recovery_ladder` section's `kind_profiles`; it must name one of the
    /// section's `profiles` (checked with the section).
    #[serde(default)]
    recovery_ladder_profile: Option<String>,
    /// Workflow #405 (parsed by #386 SR-1): the instance's own random delay
    /// (`scheduling.random_delay.*`); a member it leaves out is the `scheduling` section's.
    #[serde(default)]
    scheduling: Option<actingcommand_runtime_config::InstanceSchedulingFile>,
    /// Workflow #369 S6a (ORD §3.5 item 17): `true` lets the daemon start this instance's
    /// emulator when it is stopped at daemon start (S6c); discovery-bound instances only
    /// (`start_emulator_requires_discovery_binding`); absent is off.
    #[serde(default)]
    start_emulator: Option<bool>,
    /// IDLE-1: the instance's own idle keys (`instance.<id>.idle.*`); a member it leaves out is
    /// the `idle` section's.
    // Interface anchor `actingd-config` revision 12: a Runtime before IDLE-1 refuses an entry
    // that names it, because the entry denies unknown members. Revision 28 (IDLE-2): the same
    // for the entry's `idle.action` `auto` and its two new members; revision 57 (Workflow #526 A1)
    // for the entry's `idle.action` `return_home`; revision 58 (Workflow #526 A3a) for that value
    // on a member of a device group of several, which a Runtime before it refuses at assembly;
    // revision 68 (Workflow #526 standby) for the entry's own `idle.standby_package`; revision 70
    // (Workflow #526 rest here) for its own `idle.rest_device_here`.
    #[serde(default)]
    idle: Option<actingcommand_runtime_config::InstanceIdleFile>,
    /// Workflow #392 DA-4b-D: the device model the instance declares
    /// (`instance.<id>.display_safe_area.model`); left out, the `display_safe_area` section's.
    // Interface anchor `actingd-config` revision 15: a Runtime before DA-4b-D refuses an entry
    // that names it, because the entry denies unknown members.
    #[serde(default)]
    display_safe_area: Option<actingcommand_runtime_config::InstanceDisplaySafeAreaFile>,
    /// Workflow #392 DA-2b-B: the instance's own display layout rule
    /// (`instance.<id>.display_layout.scale.by`, `.scale.area`, `.anchor_area`; Workflow #522 S1:
    /// `.scale.factor_milli` of a rule by `factor`; Workflow #522 C2b: `.calibration.generation` of
    /// a rule by `calibrated`), read for a game that declares none; left out, none.
    // Interface anchor `actingd-config` revision 42: a Runtime before DA-2b-B refuses an entry
    // that names it, because the entry denies unknown members.
    #[serde(default)]
    display_layout: Option<actingcommand_runtime_config::InstanceDisplayLayoutFile>,
    /// STILL-1: the instance's own still limit (`instance.<id>.execution.capture.still_limit_ms`);
    /// left out, the `execution` section's.
    // Interface anchor `actingd-config` revision 24: a Runtime before STILL-1 refuses an entry
    // that names it, because the entry denies unknown members.
    /// ACT-1, ACT-2 (register §1.250): the instance's own `execution.action_gap` keys
    /// (`instance.<id>.execution.action_gap.*`); a member it leaves out is the section's. LOAD-3
    /// (register §1.260): and its own `execution.loading.mode`.
    // Interface anchor `actingd-config` revision 24: a Runtime before ACT-1 refuses an entry that
    // names it, because the entry denies unknown members.
    #[serde(default)]
    execution: Option<actingcommand_runtime_config::InstanceExecutionFile>,
    #[serde(default)]
    fixture_backend: Option<FixtureBackendConfigFile>,
    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "The configuration form"): the device
    /// group this entry is a member of, a name of 1 to 64 bytes under the alias rules that names no
    /// device value; entries naming one value are one group (`config/device_group.rs`). Read once
    /// at assembly, not settable; reported as `instance.<id>.device_group`.
    // Interface anchor `actingd-config` revision 29: a Runtime before MAPP-1 refuses an entry that
    // names it, because the entry denies unknown members (`config_decode_failed`).
    #[serde(default)]
    device_group: Option<String>,
    /// Workflow #453 S2 (`contracts/scheduling-pause.md`, "Pauses held at a first start"): `true`
    /// holds the instance with the pause `instance.added` at the first start that sees the entry,
    /// once (`host.start_pause_applied`); absent is `false`. Read once at assembly, not settable;
    /// reported as `instance.<id>.start_paused` only for an entry that names it.
    // Interface anchor `actingd-config` revision 31: a Runtime before #453 S2 refuses an entry that
    // names it, because the entry denies unknown members (`config_decode_failed`).
    #[serde(default)]
    start_paused: Option<bool>,
    /// Workflow #398 RD-1b (model-398 v1.1 §3.1): the kind of device the instance drives,
    /// `{kind, transport}`; absent is an emulator. Workflow #479 F-2: and a handset's `system`.
    // Interface anchor `actingd-config` revision 34: a Runtime before #479 F-2 refuses a `device`
    // that names `system`, because the member denies unknown members (`config_decode_failed`).
    #[serde(default)]
    device: Option<device_binding::InstanceDeviceConfigFile>,
    /// Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
    /// handset"): the Android user the entry's package is installed for on an Android handset (`0`,
    /// the phone's owner, when the entry names none; a clone's user, for example `999`). An
    /// Android handset's member only (`device_config_invalid` `android_handset_member` beside any
    /// other kind); read once at assembly, no manifest row.
    // Interface anchor `actingd-config` revision 54: a Runtime before #515 T3 refuses an entry that
    // names it, because the entry denies unknown members (`config_decode_failed`).
    #[serde(default)]
    android_user_id: Option<u32>,
    /// Workflow #515 T3: the launcher activity of the entry's package on an Android handset,
    /// `<package>/<activity>` (the package the entry's `application_id`), started as it is; when the
    /// entry names none, the handset resolves it at each launch. An Android handset's member only,
    /// as `android_user_id`; a value of another form is `instance_config_invalid`.
    // Interface anchor `actingd-config` revision 54, as `android_user_id`.
    #[serde(default)]
    launch_component: Option<String>,
    /// Workflow #398 RD-1b: a handset's device from the private binding file, bound or unbound,
    /// set by `assemble`; `None` for an emulator.
    #[serde(skip)]
    handset: Option<HandsetEndpoint>,
    /// The daemon-level `device_paths`, copied in by `assemble` so a deferred instance
    /// registered after discovery applies the same paths as an explicit one.
    #[serde(skip)]
    device_paths: DevicePathsConfigFile,
    /// The injected environment fallbacks (empty unless `allow_env_overrides`), copied in by
    /// `assemble` like `device_paths`.
    #[serde(skip)]
    env_overrides: EnvOverrides,
    /// Workflow #337: the install root's adb and whether this instance uses it (`adb_path`
    /// absent or naming that file), resolved once by `assemble` like `device_paths`.
    #[serde(skip)]
    adb: ac_adb::InstanceAdb,
    /// Workflow #479 F-3a: an iOS handset's frames' source, set by `assemble`: the install root's
    /// `acib` and the installation's own secret, the salt of its key. `None` for every other
    /// instance.
    #[serde(skip)]
    ios_capture: Option<AcibCaptureSource>,
}

/// Same semantics as `actingctl task-run --package <locator>`: the locator (relative paths
/// resolve against the configuration file's directory). Workflow #336 PKG-S1/PKG-S4 (option
/// 丙): the locator's path chooses the loader and no name is read as an identity; the entry is
/// `{package}` only, and one that still names `expected_sha256` does not decode
/// (`config_decode_failed`). Nothing is opened or hashed at assembly.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartupPackageConfigFile {
    package: PathBuf,
}

impl StartupPackageConfigFile {
    fn request(self, source_root: &Path) -> Result<ContainedTaskRequest, Code> {
        let path = if self.package.is_absolute() {
            self.package
        } else {
            source_root.join(self.package)
        };
        if !path.is_absolute() {
            return Err(ActingdCode::StartupPackagePathInvalid.code());
        }
        ContainedTaskRequest::new(path.to_string_lossy().into_owned())
            .and_then(|request| {
                request.with_response_deadline_ms(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS)
            })
            .map_err(|_| ActingdCode::StartupPackageInvalid.code())
    }
}

/// Workflow #384 D2-S2: `instances[].recognition_package`, exactly `{package}` (M-PKG §4.5).
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecognitionPackageConfigFile {
    package: PathBuf,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureBackendConfigFile {
    frames: Vec<FixtureFrameConfigFile>,
    max_inputs: u16,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureFrameConfigFile {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

pub(super) struct RuntimeAssembly {
    pub(super) host: RuntimeHostConfig,
    pub(super) provider: ConfiguredProvider,
    pub(super) policy: Option<PolicyBootstrap>,
    /// The manifest handed to `host`; `check-config` prints it.
    pub(super) manifest: RuntimeConfigManifest,
    /// Workflow #387 D1b: the configuration layers read, handed to `host` as `config.selection`;
    /// `check-config` prints it. `None` only for a file `load_for` did not read.
    pub(super) config_selection: Option<actingcommand_contract::ConfigSelection>,
    /// Per instance alias: the configured `resource_package`, resolved but not yet admitted.
    pub(super) resource_packages: BTreeMap<String, PathBuf>,
    /// Workflow #384 D2-S2: per instance alias, the configured `recognition_package` location,
    /// resolved but not opened.
    pub(super) recognition_packages: BTreeMap<String, PathBuf>,
    /// The `ACTINGCOMMAND_*` variables that are set but ignored because
    /// `allow_env_overrides` is off, in `EnvOverrides::VARIABLES` order.
    pub(super) ignored_env_overrides: Vec<&'static str>,
    /// Workflow #337: the install root's adb and the instances that use it, checked by
    /// `ac_adb::require` before any side effect. Internal; never a configuration field.
    pub(super) adb_requirement: ac_adb::AdbRequirement,
    /// Workflow #398 RD-1b: the handset instances the private binding file binds no device to,
    /// in configuration order: registered unbound at a start, refused by `check-config`.
    pub(super) unbound_handsets: Vec<String>,
    /// Workflow #398 RD-1b: the aliases the private binding file binds that no handset instance
    /// of the configuration has, in file order (`check-config` notes).
    pub(super) unused_device_bindings: Vec<String>,
    /// Workflow #479 F-2 fix round 1: the handsets whose private row is of another device system
    /// than their configuration names, in configuration order, each also in `unbound_handsets`: a
    /// start registers them unbound and warns of each ([`binding_mismatch_warnings`]); check-config
    /// refuses the file (`device_binding_file_invalid` `system_mismatch`).
    pub(super) mismatched_handsets: Vec<String>,
    /// Workflow #513 B1-1a: the private binding file's rows the assembly bound the handsets by;
    /// `None` without a handset, when the file is not read.
    pub(super) device_bindings: Option<actingcommand_contract::DeviceBindings>,
    /// Workflow #479 F-3a: the configured iOS handsets when `acib` is not where their captures run
    /// it from (`check-config` notes it, `device_acib_missing`; a start goes on).
    pub(super) acib_missing: Option<AcibMissing>,
    /// Workflow #369 S6a: the discovery-bound instances whose `start_emulator` is `true`, in
    /// configuration order: the daemon starts their stopped emulators at its start (S6c);
    /// `check-config` reports each instance's value.
    pub(super) emulator_autostart: Vec<String>,
    /// RB-2: the `host` section in effect, the memory and I/O priority the start gives its own
    /// process before the Runtime host starts (`crate::process_priority`).
    pub(super) process_priority: actingcommand_runtime_config::HostProcessConfig,
    /// Since 0.12.195: `adb_gate.server_port` in effect, the adb server every adb command of the
    /// process uses from its start on (`actingcommand_device::use_adb_server_port`).
    pub(super) adb_server_port: u16,
    /// Workflow #437 MAPP-1: the device groups the entries name, derived here and never stored;
    /// `host` holds their member → device key map, and `check-config` reports each entry's group.
    pub(super) device_groups: DeviceGroups,
    /// Workflow #501 S2 fix round 2 (`contracts/runtime-config.md`, "External runners"): one
    /// `external_runner_unavailable` per external runner one of whose files the assembly found
    /// missing, unreadable or of another digest, in identifier order (the manifest's
    /// `external_runners` row carries the same as `note` links): a start writes each as a warning
    /// daemon line and goes on, check-config notes each. External runners R1: or whose folder does
    /// not hold on the disk (`home_shared`, `home_unresolved`). Since 0.12.194 then, last, the one
    /// `external_adb_guard_unready` of an installation whose adb guard does not pass.
    pub(super) external_runners_unavailable: Vec<Outcome>,
    /// External runners R1: one `external_runner_not_attached` per external runner whose entry
    /// names no application, in identifier order: a start writes each as a daemon line and goes on,
    /// check-config notes each.
    pub(super) external_runners_unattached: Vec<Outcome>,
}

/// Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): the configured iOS
/// handsets, in configuration order, when `acib` is not at the install root's `tools\acib.exe`
/// (`program`; `None` when the configuration is judged from no install root).
pub(super) struct AcibMissing {
    aliases: Vec<String>,
    program: Option<PathBuf>,
}

impl AcibMissing {
    /// check-config's note: `device_acib_missing` with the handsets (`aliases`) and, when known,
    /// where `acib` was looked for (`program`). A note, never a refusal.
    pub(super) fn note(&self) -> Outcome {
        let note = Outcome::new(ActingdCode::DeviceAcibMissing).aliases(&self.aliases);
        match &self.program {
            Some(program) => note.program(program),
            None => note,
        }
    }
}

/// A refused `resource_package`: the code, the offending instance and path and, for
/// `resource_package_invalid`, the package loader's own code and message.
pub(super) struct ResourcePackageRejection {
    pub(super) code: Code,
    alias: String,
    path: PathBuf,
    loader: Option<(&'static str, String)>,
}

impl ResourcePackageRejection {
    /// Workflow #378 A6a (model section 7.4): the refusal with its `alias` and `path`, and the
    /// package loader's code as its `caused_by` link; the loader's message is developer text.
    pub(super) fn outcome(&self) -> Outcome {
        let outcome = Outcome::new(self.code).alias(&self.alias).path(&self.path);
        match &self.loader {
            Some((code, _)) => outcome.caused_by(Outcome::relayed(code)),
            None => outcome,
        }
    }
}

impl std::fmt::Display for ResourcePackageRejection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "instance {:?} resource_package {:?}",
            self.alias,
            self.path.to_string_lossy()
        )?;
        if let Some((code, message)) = &self.loader {
            write!(formatter, "; loader {code}: {message}")?;
        }
        Ok(())
    }
}

/// Admits every configured `resource_package`, identically for `check-config` and daemon
/// startup: the path must exist (`resource_package_missing`); a directory or a file must be
/// admitted by the contained-task package loader exactly as `task-run` admits one, by its path
/// and structurally (`resource_package_invalid`). Workflow #336 PKG-S1: no digest is computed
/// or compared and no name is read as an identity; the field carries no reference, so none is
/// recorded.
pub(super) fn validate_resource_packages(
    configured: &BTreeMap<String, PathBuf>,
) -> Result<BTreeMap<String, InstanceResourcePackage>, ResourcePackageRejection> {
    let mut admitted = BTreeMap::new();
    for (alias, configured_path) in configured {
        let rejected = |code, path: &Path, loader| ResourcePackageRejection {
            code,
            alias: alias.clone(),
            path: path.to_path_buf(),
            loader,
        };
        let path = std::path::absolute(configured_path).map_err(|_| {
            rejected(
                ActingdCode::ResourcePackageMissing.code(),
                configured_path,
                None,
            )
        })?;
        let metadata = fs::metadata(&path)
            .map_err(|_| rejected(ActingdCode::ResourcePackageMissing.code(), &path, None))?;
        let invalid = |code, message: String| {
            rejected(
                ActingdCode::ResourcePackageInvalid.code(),
                &path,
                Some((code, message)),
            )
        };
        let loader_refused = |error: actingcommand_execution_kernel::ContainedTaskError| {
            invalid(
                error.code().as_str(),
                error
                    .detail()
                    .map_or_else(|| error.to_string(), str::to_owned),
            )
        };
        let kind = if metadata.is_dir() {
            InstanceResourcePackageKind::Directory
        } else if metadata.is_file() {
            InstanceResourcePackageKind::File
        } else {
            return Err(rejected(
                ActingdCode::ResourcePackageInvalid.code(),
                &path,
                None,
            ));
        };
        PreparedContainedTask::load_path(
            alias,
            &path,
            None,
            Instant::now() + RESOURCE_PACKAGE_DIRECTORY_DEADLINE,
        )
        .map_err(loader_refused)?;
        admitted.insert(
            alias.clone(),
            InstanceResourcePackage {
                path: path.to_string_lossy().into_owned(),
                kind,
            },
        );
    }
    Ok(admitted)
}

/// Workflow #513 B1-0: what the whole configuration gives each entry's own assembly
/// ([`assemble_instance`]).
struct InstanceAssemblyContext<'a> {
    /// The configuration file's directory, against which a relative package path resolves.
    source_root: &'a Path,
    device_paths: &'a DevicePathsConfigFile,
    env_overrides: &'a EnvOverrides,
    /// Workflow #337: the install root's adb, resolved once for every entry.
    installed_adb: Option<&'a ac_adb::InstalledAdb>,
}

/// Workflow #513 B1-0 (the coordinator's shape): what one entry gives the whole assembly.
struct AssembledInstance {
    /// Workflow #398 RD-1b: the entry's device system when it is a handset.
    handset_system: Option<DeviceSystem>,
    /// Workflow #337: whether the entry uses the install root's adb.
    uses_installed_adb: bool,
    /// Workflow #369 S6a: whether the daemon starts the entry's emulator at its start.
    emulator_autostart: bool,
    /// The registry id as the configuration keys name it (`instance.<id>.<member>`).
    instance_key: String,
    /// Workflow #437 MAPP-1: what the device groups' rules read of the entry.
    group_entry: device_group::GroupEntry,
    /// Workflow #387 D1b: the members of the per-instance section as the file names them.
    members: serde_json::Value,
    /// Workflow #453 S2: whether the entry declares `start_paused` `true`.
    start_paused: bool,
    /// Workflow #384 D2-S2: the recognition package's location, resolved but not opened.
    recognition_package: Option<PathBuf>,
    /// Slice #324-r1: the resource package's location, resolved but not yet admitted.
    resource_package: Option<PathBuf>,
    /// Slice #316-B3: the startup package's request.
    startup_package: Option<ContainedTaskRequest>,
}

/// Workflow #513 B1-0 (the coordinator's shape): the assembly of one `instances[]` entry, the body
/// of the assembly's loop over the entries, with its checks in the same order and its refusals
/// the same; the loop gathers what each entry gives in configuration order. `instance` takes the
/// daemon-level device paths, environment fallbacks and adb, and gives up its packages.
fn assemble_instance(
    instance: &mut InstanceConfig,
    context: &InstanceAssemblyContext<'_>,
    refused: &mut Option<Outcome>,
) -> Result<AssembledInstance, Code> {
    let handset = instance.fixture_backend.is_none()
        && device_binding::check_device(instance)
            .map_err(|_| ActingdCode::DeviceConfigInvalid.code())?
            == DeviceKind::Handset;
    // Workflow #479 F-2: an iOS handset reaches no adb, so it uses none.
    let system = device_binding::device_system(instance);
    instance.device_paths = context.device_paths.clone();
    instance.env_overrides = context.env_overrides.clone();
    let mut uses_installed_adb = false;
    if instance.fixture_backend.is_none() && system != DeviceSystem::Ios {
        instance.adb =
            ac_adb::InstanceAdb::resolve(context.installed_adb, instance.adb_path.as_deref());
        uses_installed_adb = instance.adb.selected().is_some();
    }
    // A cool-down the file names is checked here, as before; one it leaves out is the
    // `recovery_ladder` section's (Workflow #387 D1c), resolved by the assembly.
    if let Some(cooldown_secs) = instance.stuck_recovery_cooldown_secs {
        actingcommand_contract::InstanceStuckRecovery {
            enabled: instance.stuck_recovery.unwrap_or_default(),
            cooldown_secs,
        }
        .validate()
        .map_err(|_| ActingdCode::StuckRecoveryCooldownInvalid.code())?;
    }
    // Workflow #369 S6a: only a discovery-bound instance has an emulator to start.
    let emulator_autostart = instance.start_emulator == Some(true);
    if emulator_autostart && instance.start_emulator_refused()? {
        return Err(ActingdCode::StartEmulatorRequiresDiscoveryBinding.code());
    }
    let instance_id = manifest::instance_id_text(instance.instance_id)?;
    // Workflow #437 MAPP-1: the entry's group is a name of 1 to 64 bytes under the alias
    // rules, the first of the group checks (`name_invalid`).
    if let Some(refusal) = instance
        .device_group
        .as_deref()
        .and_then(|name| device_group::name_refusal(&instance.alias, name))
    {
        *refused = Some(refusal.outcome());
        return Err(refusal.code());
    }
    let group_entry = device_group::GroupEntry::of(instance, instance_id.clone(), handset);
    let mut members = serde_json::Map::new();
    members.insert(
        "instance_id".to_owned(),
        serde_json::Value::String(instance_id.clone()),
    );
    members.insert(
        actingcommand_runtime_config::STUCK_RECOVERY.to_owned(),
        serde_json::json!(instance.stuck_recovery),
    );
    members.insert(
        actingcommand_runtime_config::STUCK_RECOVERY_COOLDOWN_SECS.to_owned(),
        serde_json::json!(instance.stuck_recovery_cooldown_secs),
    );
    // Workflow #398 RD-4: reported as `instance.<id>.recovery_ladder_profile` when the
    // file names it.
    members.insert(
        actingcommand_runtime_config::RECOVERY_LADDER_PROFILE.to_owned(),
        serde_json::json!(instance.recovery_ladder_profile),
    );
    members.insert(
        actingcommand_runtime_config::scheduling::SECTION.to_owned(),
        serde_json::to_value(&instance.scheduling)
            .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
    );
    // Workflow #369 S6a: reported as `instance.<id>.start_emulator` when the file names it.
    members.insert(
        actingcommand_runtime_config::START_EMULATOR.to_owned(),
        serde_json::json!(instance.start_emulator),
    );
    // IDLE-1: reported as `instance.<id>.idle.*`, each member the file leaves out the
    // `idle` section's.
    members.insert(
        actingcommand_runtime_config::idle::SECTION.to_owned(),
        serde_json::to_value(&instance.idle)
            .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
    );
    // Workflow #392 DA-4b-D: reported as `instance.<id>.display_safe_area.model`; left
    // out, the section's.
    members.insert(
        actingcommand_runtime_config::display_safe_area::SECTION.to_owned(),
        serde_json::to_value(&instance.display_safe_area)
            .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
    );
    // Workflow #392 DA-2b-B: reported as `instance.<id>.display_layout.scale.by`,
    // `.scale.area` and `.anchor_area` (Workflow #522 S1: and `.scale.factor_milli`; Workflow #522
    // C2b: and `.calibration.generation`) when the file names them; left out, none.
    members.insert(
        actingcommand_runtime_config::display_layout::MEMBER.to_owned(),
        serde_json::to_value(&instance.display_layout)
            .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
    );
    // STILL-1: reported as `instance.<id>.execution.capture.still_limit_ms`; left out,
    // the section's.
    // ACT-1, ACT-2: reported as `instance.<id>.execution.action_gap.*` when the file names
    // them; LOAD-3: so is `instance.<id>.execution.loading.mode`.
    members.insert(
        actingcommand_runtime_config::execution::SECTION.to_owned(),
        serde_json::to_value(&instance.execution)
            .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
    );
    // #402 HS-1: a device instance's backends are reported as
    // `instance.<id>.touch_backend` and `.capture_backend` by the device layer's own
    // names (an alias such as `adb` for touch is `adb_shell_input`). An automatic choice or
    // a name the device layer does not read is refused by the backend's own code
    // (`touch_backend_must_be_explicit`, `touch_backend_invalid`, ...), and a fixture
    // names none (`fixture_device_fields_forbidden`).
    if instance.fixture_backend.is_none() {
        let explicit_touch = instance
            .touch_backend
            .as_deref()
            .and_then(|name| TouchBackendChoice::parse(name).ok())
            .filter(|choice| {
                !matches!(
                    choice,
                    TouchBackendChoice::Auto | TouchBackendChoice::AutoFastest
                )
            });
        if let Some(choice) = explicit_touch {
            members.insert(
                actingcommand_runtime_config::TOUCH_BACKEND.to_owned(),
                serde_json::Value::String(choice.as_str().to_owned()),
            );
        }
        let explicit_capture = instance
            .capture_backend
            .as_deref()
            .and_then(|name| CaptureBackendChoice::parse(name).ok())
            .filter(|choice| {
                !matches!(
                    choice,
                    CaptureBackendChoice::Auto | CaptureBackendChoice::AutoFastest
                )
            });
        if let Some(choice) = explicit_capture {
            members.insert(
                actingcommand_runtime_config::CAPTURE_BACKEND.to_owned(),
                serde_json::Value::String(choice.as_str().to_owned()),
            );
        }
    }
    // Workflow #398 RD-1b: `device.kind` is reported as `instance.<id>.device_kind`.
    if let Some(device) = &instance.device {
        members.insert(
            "device".to_owned(),
            serde_json::to_value(device).map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
        );
    }
    // Workflow #437 MAPP-1: reported as `instance.<id>.device_group` when the file names
    // it.
    members.insert(
        actingcommand_runtime_config::DEVICE_GROUP.to_owned(),
        serde_json::json!(instance.device_group),
    );
    // Workflow #453 S2: reported as `instance.<id>.start_paused` when the file names it.
    members.insert(
        actingcommand_runtime_config::START_PAUSED.to_owned(),
        serde_json::json!(instance.start_paused),
    );
    let start_paused = instance.start_paused == Some(true);
    // Workflow #384 D2-S2: the location is reported as
    // `instance.<id>.recognition_package`, resolved as it is used. An empty path stays
    // empty, so the binding check reports it unreadable.
    let recognition_package = instance.recognition_package.take().map(|recognition| {
        let path =
            if recognition.package.as_os_str().is_empty() || recognition.package.is_absolute() {
                recognition.package
            } else {
                context.source_root.join(recognition.package)
            };
        members.insert(
            actingcommand_runtime_config::RECOGNITION_PACKAGE.to_owned(),
            serde_json::json!({ "package": path.to_string_lossy() }),
        );
        path
    });
    // An empty path stays empty so admission reports it missing.
    let resource_package = instance.resource_package.take().map(|path| {
        if path.as_os_str().is_empty() || path.is_absolute() {
            path
        } else {
            context.source_root.join(path)
        }
    });
    let startup_package = match instance.startup_package.take() {
        Some(_) if instance.fixture_backend.is_some() => {
            return Err(ActingdCode::InstanceConfigInvalid.code());
        }
        Some(startup_package) => Some(startup_package.request(context.source_root)?),
        None => None,
    };
    Ok(AssembledInstance {
        handset_system: handset.then_some(system),
        uses_installed_adb,
        emulator_autostart,
        instance_key: instance_id,
        group_entry,
        members: serde_json::Value::Object(members),
        start_paused,
        recognition_package,
        resource_package,
        startup_package,
    })
}

pub(super) struct PolicyBootstrap {
    pub(super) catalog_approval_ids: Vec<String>,
    /// ROUT-L RL-1b: `None` in composer mode, where the scheduler workbench composes the rules.
    pub(super) catalog: Option<CatalogSources>,
    /// Workflow #361 A: the configured `replace` transition, if any.
    pub(super) catalog_transition: Option<CatalogTransitionRequest>,
    pub(super) scheduled_tasks: BTreeMap<String, ScheduledProcedureTask>,
    // Workflow #513 B1-0: the mode of each registered instance is read from the host's
    // registered set at each dispatch (`main.rs`, `registry_mode`), no longer fixed here.
    pub(super) cadence: PolicyCadence,
}

/// The parsed provider configuration: the typed instance specs the registry consumes plus
/// what provider startup still resolves (discovery-bound instances, the vision root).
/// `assemble` registers nothing and spawns nothing; `ExecutionBackendRegistry::from_assembly`
/// is the one place instances are registered.
pub(super) struct ConfiguredProvider {
    /// Explicit device and fixture instances.
    instances: Vec<InstanceSpec>,
    /// Instances bound by `instance_index`/`instance_name` after one `MuMuManager` discovery
    /// run at provider startup.
    deferred: Vec<DeferredInstance>,
    /// The `vision` section, listed at startup (Workflow #360).
    vision: Option<ConfiguredVision>,
    mumu_root: Option<PathBuf>,
    /// The injected environment fallbacks for discovery and the vision provider.
    env_overrides: EnvOverrides,
    /// Workflow #437 MAPP-1: the device groups, which the start's discovery checks for undeclared
    /// sharing and whose groups of several get their daemon line once the registry is built.
    device_groups: DeviceGroups,
}

/// The discovery binding key of one deferred instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum InstanceBindingKey {
    Index(u16),
    Name(String),
}

impl InstanceBindingKey {
    pub(super) const fn index(&self) -> Option<u16> {
        match self {
            Self::Index(index) => Some(*index),
            Self::Name(_) => None,
        }
    }

    pub(super) fn name(&self) -> Option<&str> {
        match self {
            Self::Index(_) => None,
            Self::Name(name) => Some(name),
        }
    }
}

impl std::fmt::Display for InstanceBindingKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Index(index) => write!(formatter, "instance_index={index}"),
            Self::Name(name) => write!(formatter, "instance_name={name:?}"),
        }
    }
}

pub(super) struct DeferredInstance {
    alias: String,
    key: InstanceBindingKey,
    /// Validated declaration; its ADB target is completed from discovery at startup.
    config: InstanceConfig,
    /// The same declaration registered with a stand-in ADB target: `check-config` validates
    /// it through the registry exactly as an explicit entry. Never dispatched.
    stand_in: InstanceSpec,
}

enum ConfiguredInstance {
    Spec(InstanceSpec),
    Deferred(Box<DeferredInstance>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScheduledExecutionMode {
    FixtureSimulation,
    DeviceRegistry,
}

pub(super) struct ScheduledProcedureTask {
    pub(super) request: ContainedTaskRequest,
    pub(super) mode: ScheduledExecutionMode,
}

type ConfiguredScheduledProcedureTask = (String, ScheduledProcedureTask);
type AssembledProcedureBinding = (ProcedureBinding, Option<ConfiguredScheduledProcedureTask>);

pub(super) fn load(path: &Path) -> Result<ActingdConfigFile, Code> {
    load_for(path, actingcommand_contract::InstallConfigPurpose::Running)
}

pub(super) fn load_for(
    path: &Path,
    purpose: actingcommand_contract::InstallConfigPurpose,
) -> Result<ActingdConfigFile, Code> {
    let installation =
        actingcommand_contract::process_installation_for(purpose).map_err(|error| error.code())?;
    let selected_path = installation
        .map(|selected| selected.resolve_config(path))
        .transpose()
        .map_err(|error| error.code())?;
    let path = selected_path.as_deref().unwrap_or(path);
    let metadata = fs::metadata(path).map_err(|_| ActingdCode::ConfigUnavailable.code())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_CONFIG_BYTES {
        return Err(ActingdCode::ConfigSizeInvalid.code());
    }
    let bytes = match installation {
        Some(selected) => selected.config_bytes().map_err(|error| error.code())?,
        // Workflow #513 B1-1a: a bounded read, one byte past the bound at most, since a running
        // Runtime reads a candidate at each dry run and the file may grow after its size was read.
        None => {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            fs::File::open(path)
                .and_then(|file| file.take(MAX_CONFIG_BYTES + 1).read_to_end(&mut bytes))
                .map_err(|_| SharedCode::ConfigReadFailed.code())?;
            if bytes.is_empty() || bytes.len() as u64 > MAX_CONFIG_BYTES {
                return Err(ActingdCode::ConfigSizeInvalid.code());
            }
            bytes
        }
    };
    let mut config = serde_json::from_slice::<ActingdConfigFile>(&bytes)
        .map_err(|_| SharedCode::ConfigDecodeFailed.code())?;
    // Workflow #513 B1-1a: the same bytes as one JSON value, nothing filled in.
    config.canonical = Some(
        serde_json::from_slice::<serde_json::Value>(&bytes)
            .map_err(|_| SharedCode::ConfigDecodeFailed.code())?,
    );
    config.config_path = path.to_path_buf();
    config.config_sha256 = Some(actingcommand_runtime_config::sha256_text(&bytes));
    config.config_generation = installation.map(|selected| selected.selection().generation);
    config.source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    // Workflow #360: the vision provider is no installed file any more; a selection that
    // still names one predates the vision root and is refused.
    if installation.is_some_and(|selected| selected.selection().provider.is_some()) {
        return Err(ActingdCode::InstallProviderRetired.code());
    }
    // The install root a running daemon's selection names, or, for a candidate check, the
    // root its slot lock names (the same root).
    config.install_root = match installation {
        Some(selected) => Some(selected.root().to_path_buf()),
        None => actingcommand_contract::process_slot_lock()
            .map_err(|error| error.code())?
            .map(|lock| lock.root().to_path_buf()),
    };
    Ok(config)
}

impl ActingdConfigFile {
    /// Workflow #421 INST-1: check-config's `--install-root <root>`: the configuration judged as
    /// a daemon running from `<root>\runtime` would judge it.
    pub(super) fn with_install_root(mut self, root: PathBuf) -> Self {
        self.install_root = Some(root.clone());
        self.install_root_override = Some(root);
        self
    }

    /// Workflow #479 INST-H: check-config's `--device-bindings <file>`: the binding file the
    /// configuration's handsets are bound by, read in place of the state root's private file by
    /// the same rules; every other check is unchanged.
    pub(super) fn with_device_bindings(mut self, file: PathBuf) -> Self {
        self.device_bindings_override = Some(file);
        self
    }

    /// Workflow #513 B1-1a: the file `load_for` read (empty for a file it did not read).
    pub(super) fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// Workflow #513 B1-1a: the file's canonical form (`instance_change.rs`); `None` for a file
    /// `load_for` did not read.
    pub(super) fn canonical(&self) -> Option<&serde_json::Value> {
        self.canonical.as_ref()
    }

    /// Workflow #387 D1b: the file's `sha256:<hex>` as `load_for` read it.
    pub(super) fn config_sha256(&self) -> Option<&str> {
        self.config_sha256.as_deref()
    }

    /// Workflow #513 B1-1b: the installation's generation the file was selected by (`None` for
    /// a file not read from an installation), which `config.selection` names; the daemon's reader
    /// of its configuration refuses every change of an instance of such a file
    /// (`instance_change.rs`).
    pub(super) const fn config_generation(&self) -> Option<u64> {
        self.config_generation
    }

    /// Workflow #513 B1-1a: the aliases of the entries that drive a handset, by the check the
    /// assembly makes of each entry's `device` (an entry it refuses is no handset here; the
    /// assembly refuses it). Workflow #513 B1-H1: each with its device system.
    pub(super) fn handset_systems(&self) -> BTreeMap<String, DeviceSystem> {
        self.instances
            .iter()
            .filter(|instance| {
                instance.fixture_backend.is_none()
                    && matches!(
                        device_binding::check_device(instance),
                        Ok(DeviceKind::Handset)
                    )
            })
            .map(|instance| {
                (
                    instance.alias.clone(),
                    device_binding::device_system(instance),
                )
            })
            .collect()
    }

    pub(super) fn maintenance_config(self) -> Result<RuntimeHostConfig, Code> {
        if self.schema_version != CONFIG_SCHEMA_VERSION
            || self.state_root.as_os_str().is_empty()
            || !(16..=1024).contains(&self.secret_fingerprint_salt.len())
        {
            return Err(ActingdCode::MaintenanceConfigInvalid.code());
        }
        // #422 LN-7c V: `verify` checks the frame cleaner's statements with the file's switches.
        let (dedup_error, dedup_lab) = frame_retention_dedup(
            self.frame_retention_dedup_error,
            self.frame_retention_dedup_lab,
        );
        Ok(
            RuntimeHostConfig::new(self.state_root, self.secret_fingerprint_salt.as_bytes())
                .with_frame_retention_dedup(dedup_error, dedup_lab),
        )
    }

    /// #422 LN-VERIFY: what `ledger-maintenance verify` without `--full` reads through the
    /// configuration mechanism, so that it authenticates as many of the newest records as the start
    /// does: `ledger_observer.open_verify_tail_records` as the file names it, over the shipped
    /// defaults. No other member of the file reaches the manifest. A value the mechanism does not
    /// take is `maintenance_config_invalid`.
    pub(super) fn maintenance_manifest(&self) -> Result<RuntimeConfigManifest, Code> {
        let invalid = || ActingdCode::MaintenanceConfigInvalid.code();
        let named = serde_json::to_value(&self.ledger_observer)
            .map_err(|_| invalid())?
            .get("open_verify_tail_records")
            .cloned();
        let file_layer = match named {
            Some(tail) => {
                serde_json::json!({"ledger_observer": {"open_verify_tail_records": tail}})
            }
            None => serde_json::json!({}),
        };
        let (_, defaults) =
            actingcommand_runtime_config::DefaultsFile::shipped().map_err(|_| invalid())?;
        let mut parameters = actingcommand_runtime_config::render_parameters(
            &actingcommand_runtime_config::mechanism_rows(),
            &[],
            &defaults,
            &file_layer,
            &|_| None,
        )
        .map_err(|_| invalid())?;
        actingcommand_runtime_config::annotate_settable(&mut parameters).map_err(|_| invalid())?;
        Ok(RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters,
        })
    }

    /// Workflow #378 A6a: [`Self::assemble`] with its refusal as an outcome: the code, with the
    /// values that name what was refused when the refusing check gives them (a runtime-config
    /// key's `config_key` and why, Workflow #385 P-c and #387 D1c). A start and `check-config`
    /// report it.
    pub(super) fn assemble_or_refusal(self) -> Result<RuntimeAssembly, (Code, Outcome)> {
        let mut refused = None;
        self.assemble_noting(&mut refused).map_err(|code| {
            let outcome = match refused {
                Some(outcome) if outcome.is(code) => outcome,
                _ => Outcome::new(code),
            };
            (code, outcome)
        })
    }

    #[cfg(test)]
    pub(super) fn assemble(self) -> Result<RuntimeAssembly, Code> {
        self.assemble_noting(&mut None)
    }

    /// Assembles the configuration; a refusal whose check gives values notes its outcome in
    /// `refused` (Workflow #378 A6a).
    fn assemble_noting(self, refused: &mut Option<Outcome>) -> Result<RuntimeAssembly, Code> {
        if self.governance_capability_retired {
            return Err(ActingdCode::GovernanceCapabilityRetired.code());
        }
        if self.vision_provider_manifest_retired {
            return Err(ActingdCode::VisionProviderManifestRetired.code());
        }
        if self.schema_version != CONFIG_SCHEMA_VERSION
            || self.state_root.as_os_str().is_empty()
            || !(16..=1024).contains(&self.secret_fingerprint_salt.len())
        {
            return Err(ActingdCode::ConfigInvalid.code());
        }
        let governance_policy = self
            .governance
            .as_ref()
            .map(GovernanceConfigFile::policy)
            .transpose()?
            .unwrap_or_default();
        let bind_host = self
            .bind_host
            .parse::<IpAddr>()
            .map_err(|_| ActingdCode::BindHostInvalid.code())?;
        if !bind_host.is_loopback() {
            return Err(ActingdCode::BindHostNotLoopback.code());
        }
        if self
            .mumu_root
            .as_ref()
            .is_some_and(|root| root.as_os_str().is_empty() || !root.is_absolute())
        {
            return Err(ActingdCode::MumuRootInvalid.code());
        }
        // Workflow #318 cfg2: a pressure streak outside 1..=30 keeps its own refusal; a value of
        // another type is the configuration mechanism's (`config_value_invalid`, below).
        for key in [
            monitor::PRESSURE_START_SAMPLES,
            monitor::PRESSURE_END_SAMPLES,
        ] {
            let out_of_range = self
                .performance
                .as_ref()
                .and_then(|section| section.value_at(key))
                .filter(|value| value.is_i64() || value.is_u64())
                .is_some_and(|value| {
                    !value.as_i64().is_some_and(|samples| {
                        (1..=monitor::MAX_PRESSURE_STREAK_SAMPLES).contains(&samples)
                    })
                });
            if out_of_range {
                return Err(ActingdCode::InvalidPressureSamples.code());
            }
        }
        let device_paths = self.device_paths.unwrap_or_default();
        device_paths.validate()?;
        let (env_overrides, ignored_env_overrides) =
            env_overrides(self.allow_env_overrides.unwrap_or(false), |name| {
                std::env::var_os(name)
            });
        // Workflow #337: resolved once; every device instance carries the result. Workflow #421
        // INST-1: check-config's `--install-root` names the install root instead.
        let installed_adb = match &self.install_root_override {
            Some(root) => Some(ac_adb::InstalledAdb::at(root)),
            None => ac_adb::InstalledAdb::detect(),
        };
        let mut adb_requirement = ac_adb::AdbRequirement::new(installed_adb.clone());
        let mut instances = self.instances;
        let mut startup_packages = BTreeMap::new();
        let mut resource_packages = BTreeMap::new();
        let mut recognition_packages = BTreeMap::new();
        let mut instance_ids = Vec::with_capacity(instances.len());
        // Workflow #387 D1c: each instance's alias and id, for the stuck-recovery settings the
        // configuration mechanism resolves below.
        let mut instance_aliases = Vec::with_capacity(instances.len());
        // Workflow #387 D1b: the members of the per-instance section as the file names them, the
        // file layer the configuration mechanism resolves (`instances[]` by `instance_id`).
        let mut instance_members = Vec::with_capacity(instances.len());
        // Workflow #398 RD-1b: the handset instances, in configuration order.
        let mut handsets = Vec::new();
        // Workflow #369 S6a: the instances whose emulator the daemon starts, in configuration
        // order.
        let mut emulator_autostart = Vec::new();
        // STORE-FG-2 (design-store-fg §2.2): the instances' own applications, which the
        // `store_foreground` list may not name.
        let application_ids = instances
            .iter()
            .filter_map(|instance| instance.application_id.clone())
            .collect::<BTreeSet<_>>();
        // Workflow #437 MAPP-1: what the device groups' rules read of each entry, in
        // configuration order.
        let mut group_entries = Vec::with_capacity(instances.len());
        // Workflow #453 S2: the instance ids of the entries that declare `start_paused` `true`.
        let mut start_paused = BTreeSet::new();
        // Workflow #513 B1-0 (the coordinator's shape): each entry assembled by itself
        // (`assemble_instance`), in configuration order; what each gives the whole assembly is
        // gathered here.
        let instance_context = InstanceAssemblyContext {
            source_root: &self.source_root,
            device_paths: &device_paths,
            env_overrides: &env_overrides,
            installed_adb: installed_adb.as_ref(),
        };
        for instance in &mut instances {
            let assembled = assemble_instance(instance, &instance_context, refused)?;
            if let Some(system) = assembled.handset_system {
                handsets.push((instance.alias.clone(), system));
            }
            if assembled.uses_installed_adb {
                adb_requirement.add_user(&instance.alias);
            }
            if assembled.emulator_autostart {
                emulator_autostart.push(instance.alias.clone());
            }
            instance_aliases.push((instance.alias.clone(), assembled.instance_key.clone()));
            group_entries.push(assembled.group_entry);
            if assembled.start_paused {
                start_paused.insert(instance.instance_id);
            }
            if let Some(path) = assembled.recognition_package {
                recognition_packages.insert(instance.alias.clone(), path);
            }
            instance_members.push(assembled.members);
            instance_ids.push(assembled.instance_key);
            if let Some(path) = assembled.resource_package {
                resource_packages.insert(instance.alias.clone(), path);
            }
            if let Some(request) = assembled.startup_package {
                startup_packages.insert(instance.alias.clone(), request);
            }
        }
        // Workflow #398 RD-1b (model-398 v1.1 §3.2, §3.6): the private binding file, read once
        // and only when a handset is configured.
        // Workflow #479 F-2 fix round 1: a row of another device system than its handset's binds
        // nothing; that handset alone is unbound (`mismatched_handsets`).
        // Workflow #513 B1-1a: and the rows it bound by.
        let (unbound_handsets, unused_device_bindings, mismatched_handsets, device_bindings) =
            if handsets.is_empty() {
                (Vec::new(), Vec::new(), Vec::new(), None)
            } else {
                let mut bound = device_binding::bind_handsets(
                    &self.state_root,
                    self.device_bindings_override.as_deref(),
                    &handsets,
                )
                .map_err(|refused| refused.code())?;
                for instance in &mut instances {
                    instance.handset = bound.endpoints.remove(&instance.alias);
                }
                // Workflow #479 G1: the group rules compare each handset by the device it is bound
                // to.
                for entry in &mut group_entries {
                    entry.bind_handset(&bound.devices);
                }
                (
                    bound.unbound,
                    bound.unused,
                    bound.mismatched,
                    Some(bound.rows),
                )
            };
        // Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): an iOS handset's
        // frames come from the install root's `acib`, the contract's one place (`acib_path`, the
        // Lab's too), its key made under the installation's own secret; no configuration member
        // names another place. Without the file a start goes on and its captures answer
        // `acib_missing`; check-config notes it (`device_acib_missing`) and refuses nothing.
        let acib = installed_adb
            .as_ref()
            .map(|installed| actingcommand_contract::acib_path(installed.root()));
        let ios_handsets = handsets
            .iter()
            .filter(|(_, system)| *system == DeviceSystem::Ios)
            .map(|(alias, _)| alias.clone())
            .collect::<Vec<_>>();
        for instance in &mut instances {
            if ios_handsets.contains(&instance.alias) {
                // Workflow #503 IOS-SHOT-RETRY: each ask again of a capture is one warning line of
                // the daemon's log (`capture_ios_retried`), as a skipped background step's is;
                // Workflow #479 IOS-INPUT: and each of an input or its probe (`input_ios_retried`).
                instance.ios_capture = Some(
                    AcibCaptureSource::new(
                        acib.clone(),
                        AcibKeySalt::new(self.secret_fingerprint_salt.clone()),
                    )
                    .with_warnings(Arc::new(|warning: &Outcome| {
                        crate::write_stderr(&crate::developer_line(warning, None));
                    })),
                );
            }
        }
        let acib_missing =
            if !ios_handsets.is_empty() && !acib.as_deref().is_some_and(Path::is_file) {
                Some(AcibMissing {
                    aliases: ios_handsets,
                    program: acib,
                })
            } else {
                None
            };
        let configured_aliases = instances
            .iter()
            .map(|instance| instance.alias.clone())
            .collect::<BTreeSet<_>>();
        let instances = instances
            .into_iter()
            .map(InstanceConfig::backend)
            .collect::<Result<Vec<_>, _>>()?;
        let vision = self
            .vision
            .map(|vision| vision.assemble(&self.source_root, self.install_root.as_deref()))
            .transpose()?;
        // Workflow #437 MAPP-1: derived from the entries, never stored.
        let device_groups = DeviceGroups::new(group_entries);
        let provider = ConfiguredProvider::new(
            instances,
            self.mumu_root,
            vision,
            env_overrides,
            device_groups.clone(),
        );
        let policy = self
            .policy
            .map(|policy| policy.assemble(&self.source_root))
            .transpose()?;
        if let Some(policy) = policy.as_ref() {
            policy.validate_registry_modes(&provider)?;
            policy.validate_instance_identities(&configured_aliases)?;
        }
        let policy_cadence = PolicyCadence::default();
        let (dedup_error, dedup_lab) = frame_retention_dedup(
            self.frame_retention_dedup_error,
            self.frame_retention_dedup_lab,
        );
        let mut host =
            RuntimeHostConfig::new(self.state_root, self.secret_fingerprint_salt.as_bytes())
                .with_capacity_thresholds(self.capacity_thresholds.unwrap_or_default())
                .with_frame_retention_dedup(dedup_error, dedup_lab)
                .with_bind_address(SocketAddr::new(
                    bind_host,
                    self.bind_port.unwrap_or_default(),
                ))
                .with_policy_cadence(policy_cadence.clone())
                .with_governance_policy(governance_policy);
        let instances_startup_package_count = startup_packages.len();
        // Workflow #501 S2 fix round 2: a file that names `external_runners`, even `{}`, has the
        // subsystem row of it.
        let external_runners_named = self.external_runners.is_some();
        // Workflow #387 D1c: the sections the configuration mechanism resolves, as the file
        // names them, before the standard-pack root is resolved against the file's directory.
        let file_layer = serde_json::json!({
            "instances": instance_members,
            "recovery_ladder": serde_json::to_value(&self.recovery_ladder)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "host_claims": serde_json::to_value(&self.host_claims)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "standard_packs": serde_json::to_value(&self.standard_packs)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "performance": serde_json::to_value(&self.performance)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "scheduling": serde_json::to_value(&self.scheduling)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "ledger_observer": serde_json::to_value(&self.ledger_observer)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "frame_retention_evidence_max_age_days": self.frame_retention_evidence_max_age_days,
            "frame_retention_diagnostic_max_age_days": self.frame_retention_diagnostic_max_age_days,
            "lab_module_authoring": self.lab_module_authoring,
            "lab_module_debugging": self.lab_module_debugging,
            "device_link": serde_json::to_value(&self.device_link)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "device_state": serde_json::to_value(&self.device_state)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "startup_discovery": serde_json::to_value(&self.startup_discovery)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "touch": serde_json::to_value(&self.touch)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "emulator_control": serde_json::to_value(&self.emulator_control)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "emulator_host": serde_json::to_value(&self.emulator_host)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "watchdog": serde_json::to_value(&self.watchdog)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "execution": serde_json::to_value(&self.execution)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "artifact_store": serde_json::to_value(&self.artifact_store)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "idle": serde_json::to_value(&self.idle)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "display_safe_area": serde_json::to_value(&self.display_safe_area)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "install": serde_json::to_value(&self.install)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "host": serde_json::to_value(&self.host)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "adb_gate": serde_json::to_value(&self.adb_gate)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "store_foreground": serde_json::to_value(&self.store_foreground)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "live_view": serde_json::to_value(&self.live_view)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "agent_wake": serde_json::to_value(&self.agent_wake)
                .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?,
            "external_runners": self.external_runners,
        });
        // Workflow #432 AGT-1a: an empty section renders no row, and is still a section.
        let agent_wake_named = self.agent_wake.is_some();
        let standard_packs_root = self
            .standard_packs
            .map(|section| {
                if section.root.as_os_str().is_empty() {
                    Err(SharedCode::ConfigDecodeFailed.code())
                } else if section.root.is_absolute() {
                    Ok(section.root)
                } else {
                    Ok(self.source_root.join(section.root))
                }
            })
            .transpose()?;
        // ROUT-L RL-1b (frozen model v1.0 §3.6): composer mode reads the rules from the
        // standard packs, so it requires their root.
        if policy
            .as_ref()
            .is_some_and(|policy| policy.catalog.is_none())
            && standard_packs_root.is_none()
        {
            let failure = actingcommand_runtime_config::ConfigFailure::invalid_value(
                actingcommand_runtime_config::STANDARD_PACKS_ROOT,
                actingcommand_runtime_config::ConfigValueProblem::SectionCheck,
            );
            *refused = Some(failure.outcome());
            return Err(failure.failure_code().code());
        }
        // Workflow #387 D1b: the defaults file and the rows the configuration mechanism resolves
        // itself (D1c: the `recovery_ladder`, `host_claims` and `standard_packs` sections; P-c:
        // the `performance` section; #386 SR-1: `scheduling`; #389 U-2: the two Lab options;
        // then the per-instance section), from the members the file named.
        let (_, defaults) = actingcommand_runtime_config::DefaultsFile::shipped()
            .map_err(|_| ActingdCode::ConfigManifestInvalid.code())?;
        let mechanism_parameters = actingcommand_runtime_config::render_parameters(
            &actingcommand_runtime_config::mechanism_rows(),
            &instance_ids,
            &defaults,
            &file_layer,
            &|_| None,
        )
        .map_err(|failure| {
            *refused = Some(failure.outcome());
            failure.failure_code().code()
        })?;
        // Workflow #421 INST-1: the `install` section's windows and objects by their rules, as
        // `actingctl install` reads them; actingd uses none of its values.
        actingcommand_runtime_config::install::settings(&file_layer).map_err(|failure| {
            *refused = Some(failure.outcome());
            failure.failure_code().code()
        })?;
        // Each instance's stuck-recovery settings as the file layer resolves them: its own
        // members, or the `recovery_ladder` section's (M387 §5.5 `section:`). The Runtime reads
        // the values in effect; check-config reports these.
        let stuck_recovery = instance_aliases
            .iter()
            .map(|(alias, instance_id)| {
                stuck_recovery_settings(&mechanism_parameters, instance_id)
                    .map(|settings| (alias.clone(), settings))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let config_selection =
            self.config_sha256
                .map(|config_sha256| actingcommand_contract::ConfigSelection {
                    config_generation: self.config_generation,
                    config_sha256,
                    defaults_sha256: actingcommand_runtime_config::shipped_defaults_sha256(),
                });
        // Workflow #385 P-c: the monitor and the controller take the section's values in
        // effect.
        let (performance_monitor, performance_control) =
            performance_settings(&mechanism_parameters, refused)?;
        // Workflow #513 B1-0: every entry's alias in configuration order, each instance's place
        // in the host's instance table.
        let instance_order = instance_aliases
            .iter()
            .map(|(alias, _)| alias.clone())
            .collect();
        host = host
            .with_performance_monitor(performance_monitor)
            .with_performance_control(performance_control)
            .with_startup_packages(startup_packages)
            .with_stuck_recovery(stuck_recovery)
            .with_standard_packs_root(standard_packs_root)
            .with_start_paused(start_paused)
            .with_instance_order(instance_order);
        // Every effective value is read back from `host`; the file only says what it named.
        let mut manifest = manifest::build(&manifest::ManifestInputs {
            host: &host,
            bind_port_explicit: self.bind_port.is_some(),
            dedup_error_explicit: self.frame_retention_dedup_error.is_some(),
            dedup_lab_explicit: self.frame_retention_dedup_lab.is_some(),
            capacity_thresholds_explicit: self.capacity_thresholds.is_some(),
            secret_fingerprint_salt_bytes: self.secret_fingerprint_salt.len(),
            mumu_root: provider.mumu_root(),
            device_paths: device_paths.entries(),
            allow_env_overrides: self.allow_env_overrides,
            ignored_env_overrides: &ignored_env_overrides,
            governance_allowed_clients_explicit: self.governance.is_some(),
            policy_configured: policy.is_some(),
            catalog_transition: policy
                .as_ref()
                .and_then(|policy| policy.catalog_transition.as_ref()),
            vision_provider_configured: provider.vision.is_some(),
            instances_count: provider.instance_count(),
            instances_deferred_count: provider.deferred.len(),
            instances_startup_package_count,
            mechanism_parameters,
        })?;
        // Workflow #437 MAPP-1 (`contracts/device-group.md`, "The configuration form"): the
        // device groups' rules with the values in effect, before the whole-section checks, in
        // check-config and at start alike. Until the slice "order within one device" they refuse
        // every group of several but one of handsets bound to one device (Workflow #479 G7 for an
        // iOS device, Workflow #437 AG-1 for an Android one), so the whole-instance rule of a
        // member (`section_check`) is met only by an instruction.
        {
            let effective = actingcommand_runtime_config::EffectiveConfig::from_manifest(&manifest)
                .map_err(|failure| {
                    *refused = Some(failure.outcome());
                    failure.failure_code().code()
                })?;
            let context = actingcommand_runtime_config::CheckContext::new(
                host.scheduler().maximum_client_heartbeat_interval_ms,
                actingcommand_runtime_host::recovery_ladder_device_bounds(),
            )
            .with_backends(actingcommand_runtime_host::backend_kind_rules());
            device_groups
                .check(&effective, &context)
                .map_err(|failure| match failure {
                    device_group::GroupCheckFailure::Group(refusal) => {
                        *refused = Some(refusal.outcome());
                        refusal.code()
                    }
                    device_group::GroupCheckFailure::Config(failure) => {
                        *refused = Some(failure.outcome());
                        failure.failure_code().code()
                    }
                })?;
        }
        // Workflow #437 MAPP-1b: with each entry's group name, which names a group's one worker.
        host = host
            .with_device_keys(device_groups.device_keys())
            .with_device_group_names(device_groups.names());
        // Workflow #387 D1b: the whole-section checks of the file layer, with the facts of other
        // crates they read (§5.3); a start and check-config refuse the same way.
        // RB-2: the start applies the `host` section to its own process right after this.
        let (process, agent_wake_row, external_runners) =
            actingcommand_runtime_config::EffectiveConfig::from_manifest(&manifest)
                .and_then(|effective| {
                    // #402 HS-1: with the backends each kind of device has, as the host's.
                    effective.check(
                        &actingcommand_runtime_config::CheckContext::new(
                            host.scheduler().maximum_client_heartbeat_interval_ms,
                            actingcommand_runtime_host::recovery_ladder_device_bounds(),
                        )
                        .with_backends(actingcommand_runtime_host::backend_kind_rules()),
                    )?;
                    // STORE-FG-2: a game is never its own store.
                    effective
                        .store_foreground()?
                        .refuse_instance_applications(application_ids.iter().map(String::as_str))?;
                    // Workflow #432 AGT-1a: what only the assembly can check, and the row.
                    let agent_wake_row = agent_wake_named
                        .then(|| {
                            manifest::agent_wake_subsystem(
                                &effective,
                                host.state_root(),
                                &configured_aliases,
                            )
                        })
                        .transpose()?;
                    // External runners R1: only the assembly knows the applications a runner may
                    // be attached to. The section's own rules are checked with it, above.
                    let external_runners = effective.external_runners()?;
                    external_runners
                        .refuse_unknown_instances(configured_aliases.iter().map(String::as_str))?;
                    // What the start applies to its own process.
                    let process = (effective.host_process()?, effective.adb_server_port()?);
                    Ok((process, agent_wake_row, external_runners))
                })
                .map_err(|failure| {
                    *refused = Some(failure.outcome());
                    failure.failure_code().code()
                })?;
        let (process_priority, adb_server_port) = process;
        // Workflow #501 S2 (`contracts/runtime-config.md`, "External runners"): each external
        // runner's program and files read here once, each with the digest the section writes for
        // it (a digest is optional). Fix round 2 of the review: a file that is not there, cannot
        // be read or has another digest refuses nothing; that runner is set aside as unavailable,
        // in the `external_runners` row and as one warning, and the Runtime starts. The host's
        // recheck before each start of a program, which reads them again, is what keeps a program
        // from running.
        let mut external_runners_unavailable = external_runners
            .unavailable()
            .iter()
            .map(actingcommand_runtime_config::RunnerRefusal::unavailable_warning)
            .collect::<Vec<_>>();
        // External runners R1: an entry that names no application, as every entry written before
        // `actingd-config` revision 71, is read, attached to nothing and named, so that nobody has
        // to find out by a task that does not run.
        let external_runners_unattached = external_runners.unattached_notes();
        // Since 0.12.194 (`contracts/linear-steps.md`, "The adb guard"): the guard every external
        // program is handed in place of adb, a file of the installation and no member of the
        // configuration. Where the configuration names a runner and the installation is known, a
        // guard that does not pass is one more warning; the host refuses each run that needs it.
        // Judged from no install root, nothing is said, as of the installation's adb.
        let adb_guard_unready = installed_adb
            .as_ref()
            .filter(|_| !external_runners.runners().is_empty())
            .and_then(|installed| {
                let state = actingcommand_runtime_config::adb_guard(installed.root()).err()?;
                Some(
                    Outcome::new(ActingdCode::ExternalAdbGuardUnready)
                        .program(actingcommand_contract::external_adb::adb_guard_path(
                            installed.root(),
                        ))
                        .state(state),
                )
            });
        if let Some(row) = agent_wake_row {
            manifest::insert_agent_wake(&mut manifest, row);
        }
        if external_runners_named {
            manifest
                .subsystems
                .push(manifest::external_runners_subsystem(
                    external_runners.runners().len(),
                    &external_runners_unavailable,
                    adb_guard_unready.as_ref(),
                ));
        }
        external_runners_unavailable.extend(adb_guard_unready);
        if let Some(installed) = &installed_adb {
            host = host.with_adb_guard_root(installed.root());
        }
        host = host.with_config_manifest(manifest.clone());
        if let Some(selection) = &config_selection {
            host = host.with_config_selection(selection.clone());
        }
        let policy = if let Some(policy) = policy {
            // Workflow #369 E3 (#670 ruling 1): a restart closes a scheduled dispatch whose run
            // was cut before its first task event; the host tells them apart by these refs.
            host = host
                .with_policy_inputs(policy.inputs)
                .with_scheduled_procedures(policy.scheduled_tasks.keys().cloned());
            // ROUT-L RL-1b: without a configured catalog the scheduler workbench composes the
            // rules and builds the manifest from the composition.
            host = match policy.procedure_manifest {
                Some(manifest) => host.with_procedure_manifest(manifest),
                None => host.with_standard_pack_schedule(true),
            };
            Some(PolicyBootstrap {
                catalog_approval_ids: policy.catalog_approval_ids,
                catalog: policy.catalog,
                catalog_transition: policy.catalog_transition,
                scheduled_tasks: policy.scheduled_tasks,
                cadence: policy_cadence,
            })
        } else {
            None
        };
        Ok(RuntimeAssembly {
            host,
            provider,
            policy,
            manifest,
            config_selection,
            resource_packages,
            recognition_packages,
            ignored_env_overrides,
            adb_requirement,
            unbound_handsets,
            unused_device_bindings,
            mismatched_handsets,
            device_bindings,
            acib_missing,
            emulator_autostart,
            process_priority,
            adb_server_port,
            device_groups,
            external_runners_unavailable,
            external_runners_unattached,
        })
    }

    /// Workflow #398 RD-1b: the device refusal `assemble` meets first, if any, with its detail:
    /// the same checks in the same order (each device instance's `device`, then the private
    /// binding file when a handset is configured). `check-config` and the start attach it when
    /// `assemble` refuses with its code.
    pub(super) fn device_refusal(&self) -> Option<DeviceRefusal> {
        let mut handsets = Vec::new();
        for instance in self
            .instances
            .iter()
            .filter(|instance| instance.fixture_backend.is_none())
        {
            match device_binding::check_device(instance) {
                Ok(DeviceKind::Handset) => handsets.push((
                    instance.alias.clone(),
                    device_binding::device_system(instance),
                )),
                Ok(DeviceKind::Emulator) => {}
                Err(refused) => return Some(DeviceRefusal::Config(refused)),
            }
        }
        if handsets.is_empty() {
            return None;
        }
        let file = self.device_bindings_override.as_deref();
        match device_binding::bind_handsets(&self.state_root, file, &handsets) {
            Err(refused) => Some(DeviceRefusal::BindingFile(refused)),
            // Workflow #479 F-2 fix round 1: a row of another device system than its handset's,
            // which a start ignores (that handset unbound, with a warning), is the refusal
            // check-config makes, as before.
            Ok(bound) => (!bound.mismatched.is_empty()).then(|| {
                DeviceRefusal::BindingFile(device_binding::system_mismatch_refusal(
                    &self.state_root,
                    file,
                ))
            }),
        }
    }

    /// Workflow #369 S6a: the alias of the first instance whose `start_emulator: true`
    /// `assemble` refuses with `start_emulator_requires_discovery_binding`, the refusal's
    /// `alias`. `check-config` attaches it when `assemble` refuses with that code.
    pub(super) fn start_emulator_refusal(&self) -> Option<String> {
        self.instances
            .iter()
            .find(|instance| {
                instance.start_emulator == Some(true)
                    && matches!(instance.start_emulator_refused(), Ok(true))
            })
            .map(|instance| instance.alias.clone())
    }

    /// Workflow #453 S10: what `actingd discover` reads of the file, each member by the rule
    /// `assemble` applies to it, without assembling: no other file is read and nothing under the
    /// state root (the private binding file of a handset included). The configured `mumu_root`
    /// (`mumu_root_invalid` when it is empty or not absolute), the injected
    /// `ACTINGCOMMAND_NEMU_FOLDER` (only under `allow_env_overrides`, as `assemble` injects it),
    /// and the binding key of every entry a start binds by discovery (neither a fixture nor a
    /// handset; `device_config_invalid` and `instance_binding_key_invalid` as `assemble` refuses),
    /// with its alias and instance id, in file order.
    pub(super) fn discovery_inputs(&self) -> Result<DiscoveryInputs, Code> {
        if self
            .mumu_root
            .as_ref()
            .is_some_and(|root| root.as_os_str().is_empty() || !root.is_absolute())
        {
            return Err(ActingdCode::MumuRootInvalid.code());
        }
        let (env_overrides, _ignored) =
            env_overrides(self.allow_env_overrides.unwrap_or(false), |name| {
                std::env::var_os(name)
            });
        let mut bindings = Vec::new();
        for instance in &self.instances {
            if instance.fixture_backend.is_some()
                || device_binding::check_device(instance)
                    .map_err(|_| ActingdCode::DeviceConfigInvalid.code())?
                    == DeviceKind::Handset
            {
                continue;
            }
            if let Some(key) = instance.binding_key()? {
                bindings.push(DiscoveryBinding {
                    instance_id: instance.instance_id,
                    alias: instance.alias.clone(),
                    key,
                });
            }
        }
        Ok(DiscoveryInputs {
            mumu_root: self.mumu_root.clone(),
            env_nemu_folder: env_overrides.nemu_folder,
            bindings,
        })
    }

    /// Workflow #453 S7: the `vision` section as `assemble` assembles it (`vision_config_invalid`
    /// for a section that breaks its rules), against the configuration's folder and the install
    /// root (`--install-root` once [`Self::with_install_root`] gave it), without assembling
    /// anything else: no other file is read and nothing under the state root. `None` without a
    /// section. `actingd vision check` resolves its vision root from it.
    pub(super) fn vision_section(self) -> Result<Option<ConfiguredVision>, Code> {
        let Self {
            vision,
            source_root,
            install_root,
            ..
        } = self;
        vision
            .map(|vision| vision.assemble(&source_root, install_root.as_deref()))
            .transpose()
    }
}

/// Workflow #453 S10: what `actingd discover` reads of a configuration file
/// ([`ActingdConfigFile::discovery_inputs`]).
pub(super) struct DiscoveryInputs {
    /// The configured `mumu_root`, absolute.
    pub(super) mumu_root: Option<PathBuf>,
    /// The injected `ACTINGCOMMAND_NEMU_FOLDER`; `None` unless `allow_env_overrides`.
    pub(super) env_nemu_folder: Option<PathBuf>,
    /// Each discovery-bound entry, in file order.
    pub(super) bindings: Vec<DiscoveryBinding>,
}

/// Workflow #453 S10: one entry a start binds by discovery, as `actingd discover` matches it.
pub(super) struct DiscoveryBinding {
    /// Its `instance_id`: of several entries naming one instance, the smallest names it (fix 1).
    pub(super) instance_id: InstanceId,
    pub(super) alias: String,
    pub(super) key: InstanceBindingKey,
}

/// The warnings the set but ignored `ACTINGCOMMAND_*` variables produce (Workflow #318 cfg3):
/// one `env_override_ignored` with the variable's name as `variable` per variable (Workflow #378
/// D6).
pub(super) fn env_override_warnings(ignored: &[&str]) -> Vec<Outcome> {
    ignored
        .iter()
        .map(|variable| Outcome::new(ActingdCode::EnvOverrideIgnored).variable(*variable))
        .collect()
}

/// Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): the start's
/// one warning for each handset of `mismatched` (`RuntimeAssembly::mismatched_handsets`), whose
/// private row is of another device system than its configuration names and which starts
/// unbound: `device_binding_ignored` with its `alias` and `device_binding_problem`
/// `system_mismatch`; no identifier of a device.
pub(super) fn binding_mismatch_warnings(mismatched: &[String]) -> Vec<Outcome> {
    mismatched
        .iter()
        .map(|alias| {
            Outcome::new(ActingdCode::DeviceBindingIgnored)
                .alias(alias)
                .device_binding_problem(
                    actingcommand_contract::DeviceBindingProblem::SystemMismatch,
                )
        })
        .collect()
}

/// Workflow #318 (cfg3): the environment fallbacks `assemble` injects. Allowed, every
/// `EnvOverrides::VARIABLES` entry is read through `lookup`; otherwise nothing is injected
/// and every variable that is set is returned as ignored, so it is reported, not dropped.
pub(super) fn env_overrides(
    allowed: bool,
    lookup: impl Fn(&str) -> Option<OsString>,
) -> (EnvOverrides, Vec<&'static str>) {
    if allowed {
        (EnvOverrides::from_lookup(lookup), Vec::new())
    } else {
        let ignored = EnvOverrides::VARIABLES
            .into_iter()
            .filter(|name| lookup(name).is_some())
            .collect();
        (EnvOverrides::default(), ignored)
    }
}

struct PolicyAssembly {
    inputs: PolicyInputSnapshot,
    /// ROUT-L RL-1b: `None` in composer mode, where the workbench builds the manifest from the
    /// composition.
    procedure_manifest: Option<ProcedureManifest>,
    catalog_approval_ids: Vec<String>,
    /// ROUT-L RL-1b: `None` in composer mode.
    catalog: Option<CatalogSources>,
    catalog_transition: Option<CatalogTransitionRequest>,
    scheduled_tasks: BTreeMap<String, ScheduledProcedureTask>,
    scheduled_instance_scopes: Vec<(String, String)>,
}

impl PolicyConfigFile {
    fn assemble(self, source_root: &Path) -> Result<PolicyAssembly, Code> {
        let Some(configured_catalog) = self.catalog else {
            // ROUT-L RL-1b (model §3.3, §3.5): composer mode names no catalog, no approval and
            // no procedure binding; the scheduler workbench composes all three.
            if !self.catalog_approval_ids.is_empty() {
                return Err(ActingdCode::PolicyCatalogApprovalMismatch.code());
            }
            if !self.procedure_manifest.is_empty() {
                return Err(ActingdCode::ProcedureManifestSizeInvalid.code());
            }
            if self.catalog_transition.is_some() {
                return Err(ActingdCode::CatalogTransitionInvalid.code());
            }
            return Ok(PolicyAssembly {
                inputs: PolicyInputSnapshot::new(self.facts, self.resources),
                procedure_manifest: None,
                catalog_approval_ids: Vec::new(),
                catalog: None,
                catalog_transition: None,
                scheduled_tasks: BTreeMap::new(),
                scheduled_instance_scopes: Vec::new(),
            });
        };
        if self.procedure_manifest.is_empty() || self.procedure_manifest.len() > MAX_TASKS {
            return Err(ActingdCode::ProcedureManifestSizeInvalid.code());
        }
        let mut bindings = Vec::with_capacity(self.procedure_manifest.len());
        let mut scheduled_tasks = BTreeMap::new();
        for configured in self.procedure_manifest {
            let (binding, scheduled_task) = procedure_binding(configured, source_root)?;
            if let Some((procedure_ref, request)) = scheduled_task
                && scheduled_tasks.insert(procedure_ref, request).is_some()
            {
                return Err(ActingdCode::ProcedureTaskDuplicate.code());
            }
            bindings.push(binding);
        }
        let procedure_manifest = ProcedureManifest::new(bindings)
            .map_err(|_| ActingdCode::ProcedureManifestInvalid.code())?;
        let catalog = configured_catalog.sources(source_root)?;
        let compiled =
            compile_catalog(&catalog).map_err(|_| SharedCode::PolicyCatalogCompileFailed.code())?;
        let configured_approvals = self
            .catalog_approval_ids
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        let expected_approvals = compiled
            .catalog()
            .tasks
            .catalog
            .approval_refs
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        if self.catalog_approval_ids.is_empty()
            || self.catalog_approval_ids.len() > MAX_APPROVAL_REFS
            || configured_approvals.len() != self.catalog_approval_ids.len()
            || configured_approvals != expected_approvals
        {
            return Err(ActingdCode::PolicyCatalogApprovalMismatch.code());
        }
        // Workflow #361 C1: every configured id must be one the policy driver can record: the
        // approval decision record's own rule (`approval:` prefix, `[a-z0-9._:-]`), checked
        // here so a refused id stops before the catalog is activated.
        for approval_id in &self.catalog_approval_ids {
            actingcommand_contract::ApprovalReasonCode::new("configured_catalog_approval")
                .and_then(|reason| {
                    ApprovalDecisionRecord::new(
                        approval_id.clone(),
                        ApprovalDisposition::Approved,
                        ApprovalTarget::Catalog {
                            catalog_hash: compiled.catalog_hash().to_owned(),
                            catalog_version: compiled.summary().catalog_version,
                        },
                        reason,
                    )
                })
                .map_err(|_| SharedCode::PolicyCatalogApprovalInvalid.code())?;
        }
        // Workflow #361 C1: every catalog task's procedure is bound by the manifest; evaluation
        // binding would otherwise refuse its first intent after activation.
        if compiled
            .catalog()
            .tasks
            .tasks
            .iter()
            .any(|task| procedure_manifest.binding(&task.procedure_ref).is_none())
        {
            return Err(SharedCode::ProcedureManifestEntryMissing.code());
        }
        // Workflow #361 A, C1: the transition's shape; whether it applies is decided against
        // the ledger at startup (and previewed by `check-config`).
        let catalog_transition = self
            .catalog_transition
            .as_ref()
            .map(CatalogTransitionConfigFile::request)
            .transpose()?;
        let scheduled_instance_scopes = compiled
            .catalog()
            .tasks
            .tasks
            .iter()
            .filter_map(|task| {
                scheduled_tasks
                    .contains_key(&task.procedure_ref)
                    .then_some((&task.procedure_ref, &task.scope))
            })
            .filter_map(|(procedure_ref, scope)| match scope {
                actingcommand_policy::ScopeSelector::Instance { instance_id } => {
                    Some((procedure_ref.clone(), instance_id.clone()))
                }
                actingcommand_policy::ScopeSelector::Server { .. }
                | actingcommand_policy::ScopeSelector::Game { .. } => None,
            })
            .collect();
        Ok(PolicyAssembly {
            inputs: PolicyInputSnapshot::new(self.facts, self.resources),
            procedure_manifest: Some(procedure_manifest),
            catalog_approval_ids: self.catalog_approval_ids,
            catalog: Some(catalog),
            catalog_transition,
            scheduled_tasks,
            scheduled_instance_scopes,
        })
    }
}

impl PolicyAssembly {
    /// Workflow #361 C1: the policy input authority check of the first cycle
    /// (`policy_instance_metadata_untrusted`, `policy_resource_metadata_untrusted`), made at
    /// assembly: the policy instance set equals the configured alias set, and every policy
    /// instance's host is in `resources.hosts`.
    fn validate_instance_identities(
        &self,
        configured_aliases: &BTreeSet<String>,
    ) -> Result<(), Code> {
        let instances = &self.inputs.facts().instances;
        let policy_aliases = instances
            .iter()
            .map(|instance| instance.instance_id.clone())
            .collect::<BTreeSet<_>>();
        if policy_aliases != *configured_aliases {
            return Err(ActingdCode::PolicyInstanceSetMismatch.code());
        }
        let hosts = self
            .inputs
            .resources()
            .hosts
            .iter()
            .map(|host| host.host_id.as_str())
            .collect::<BTreeSet<_>>();
        if instances
            .iter()
            .any(|instance| !hosts.contains(instance.host_id.as_str()))
        {
            return Err(ActingdCode::PolicyInstanceHostUnknown.code());
        }
        Ok(())
    }

    fn validate_registry_modes(&self, provider: &ConfiguredProvider) -> Result<(), Code> {
        for (procedure_ref, instance_alias) in &self.scheduled_instance_scopes {
            let scheduled = self
                .scheduled_tasks
                .get(procedure_ref)
                .ok_or(ActingdCode::ScheduledExecutionBindingMissing.code())?;
            let actual = provider
                .mode_for_alias(instance_alias)
                .ok_or(ActingdCode::ScheduledExecutionInstanceUnknown.code())?;
            if actual != scheduled.mode {
                return Err(ActingdCode::ScheduledExecutionBackendModeMismatch.code());
            }
        }
        let modes = provider.modes();
        for scheduled in self.scheduled_tasks.values() {
            if !modes.values().any(|mode| mode == &scheduled.mode) {
                return Err(ActingdCode::ScheduledExecutionBackendModeUnavailable.code());
            }
        }
        Ok(())
    }
}

impl PolicyCatalogConfigFile {
    fn sources(self, source_root: &Path) -> Result<CatalogSources, Code> {
        let sources = CatalogSources {
            tasks: read_catalog_document(source_root, &self.tasks)?,
            pools: read_catalog_document(source_root, &self.pools)?,
            activity: read_catalog_document(source_root, &self.activity)?,
            timeline: read_catalog_document(source_root, &self.timeline)?,
            selection: None,
        };
        let total_bytes = [
            &sources.tasks,
            &sources.pools,
            &sources.activity,
            &sources.timeline,
        ]
        .into_iter()
        .try_fold(0_usize, |total, source| {
            total.checked_add(source.bytes.len())
        })
        .ok_or(ActingdCode::PolicyCatalogSizeInvalid.code())?;
        if total_bytes > MAX_CATALOG_BYTES {
            return Err(ActingdCode::PolicyCatalogSizeInvalid.code());
        }
        Ok(sources)
    }
}

fn procedure_binding(
    configured: ProcedureBindingConfigFile,
    source_root: &Path,
) -> Result<AssembledProcedureBinding, Code> {
    let ProcedureBindingConfigFile {
        procedure_ref,
        operation_id,
        yield_points,
        scheduled_execution,
    } = configured;
    if yield_points.len() > MAX_REFERENCES_PER_TASK {
        return Err(ActingdCode::ProcedureBindingSizeInvalid.code());
    }
    // Workflow #336 PKG-S3/PKG-S4: the binding names no package content (tuple v3, M-PKG D13)
    // and the configuration names its package by its path only; the binding carries the
    // scheduled request's path as its location.
    let binding = ProcedureBinding::new(procedure_ref.clone(), operation_id, yield_points)
        .map_err(|_| ActingdCode::ProcedureBindingInvalid.code())?;
    let scheduled_task = match scheduled_execution {
        None => None,
        Some(ScheduledExecutionConfigFile::FixtureSimulation { package_path }) => Some((
            procedure_ref,
            ScheduledProcedureTask {
                request: contained_task_request(source_root, package_path)?,
                mode: ScheduledExecutionMode::FixtureSimulation,
            },
        )),
        Some(ScheduledExecutionConfigFile::DeviceRegistry { package_path }) => Some((
            procedure_ref,
            ScheduledProcedureTask {
                request: contained_task_request(source_root, package_path)?,
                mode: ScheduledExecutionMode::DeviceRegistry,
            },
        )),
    };
    let binding = match &scheduled_task {
        Some((_, scheduled)) => binding.with_package_path(scheduled.request.package_path()),
        None => binding,
    };
    Ok((binding, scheduled_task))
}

/// The request of a procedure binding (Workflow #336 PKG-S4, option 丙): its package by its
/// path only. A relative path resolves against the configuration
/// file's directory, and the path keeps its components so containment can refuse a link. The
/// path chooses how the package is read, as containment does (M-PKG §3.2): a directory is a
/// content directory, a `.zip` or `.json` file (ASCII case-insensitive) a container, an
/// assembled ZIP among them; another file is `procedure_package_container_unsupported`. Nothing
/// is opened or hashed here.
fn contained_task_request(
    source_root: &Path,
    package_path: Option<PathBuf>,
) -> Result<ContainedTaskRequest, Code> {
    let package_path = package_path.ok_or(ActingdCode::ProcedurePackagePathMissing.code())?;
    let path = if package_path.is_absolute() {
        package_path
    } else {
        source_root.join(package_path)
    };
    let path = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map_err(|_| ActingdCode::ProcedurePackageUnavailable.code())?
            .join(path)
    };
    let metadata =
        fs::metadata(&path).map_err(|_| ActingdCode::ProcedurePackageUnavailable.code())?;
    let container = || {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("zip") || extension.eq_ignore_ascii_case("json")
            })
    };
    if metadata.is_file() && !container() {
        return Err(ActingdCode::ProcedurePackageContainerUnsupported.code());
    }
    if !metadata.is_file() && !metadata.is_dir() {
        return Err(ActingdCode::ProcedurePackageNotRegular.code());
    }
    ContainedTaskRequest::new(path.to_string_lossy().into_owned())
        .and_then(|request| {
            request.with_response_deadline_ms(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS)
        })
        .map_err(|_| ActingdCode::ProcedureTaskRequestInvalid.code())
}

fn read_catalog_document(
    source_root: &Path,
    configured_path: &Path,
) -> Result<CatalogDocumentSource, Code> {
    if configured_path.as_os_str().is_empty() {
        return Err(ActingdCode::PolicyCatalogPathInvalid.code());
    }
    let path = if configured_path.is_absolute() {
        configured_path.to_path_buf()
    } else {
        source_root.join(configured_path)
    };
    let metadata = fs::metadata(&path).map_err(|_| SharedCode::PolicyCatalogUnavailable.code())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_DOCUMENT_BYTES as u64 {
        return Err(ActingdCode::PolicyCatalogDocumentSizeInvalid.code());
    }
    let bytes = fs::read(&path).map_err(|_| ActingdCode::PolicyCatalogReadFailed.code())?;
    Ok(CatalogDocumentSource::new(
        format!("file://{}", path.to_string_lossy().replace('\\', "/")),
        bytes,
    ))
}

impl InstanceConfig {
    fn backend(self) -> Result<ConfiguredInstance, Code> {
        if self.fixture_backend.is_some() {
            self.fixture_backend().map(ConfiguredInstance::Spec)
        } else if matches!(self.handset, Some(HandsetEndpoint::Ios(_))) {
            // Workflow #479 F-2: an iOS handset is registered with nothing it could open.
            self.ios_registration()
                .map(InstanceSpec::real)
                .map(ConfiguredInstance::Spec)
        } else if self.handset.is_some() {
            // Workflow #398 RD-1b: a handset is addressed by its serial; it has no host or port.
            let adb_path = self.configured_adb_path()?;
            self.device_registration(adb_path, default_device_host(), None)
                .map(InstanceSpec::real)
                .map(ConfiguredInstance::Spec)
        } else if let Some(key) = self.binding_key()? {
            self.deferred_backend(key)
        } else {
            self.device_backend().map(ConfiguredInstance::Spec)
        }
    }

    fn binding_key(&self) -> Result<Option<InstanceBindingKey>, Code> {
        match (self.instance_index, self.instance_name.as_deref()) {
            (None, None) => Ok(None),
            (Some(_), Some(_)) => Err(ActingdCode::InstanceBindingKeyInvalid.code()),
            (Some(index), None) => Ok(Some(InstanceBindingKey::Index(index))),
            (None, Some(name)) => {
                if name.trim().is_empty()
                    || name.len() > actingcommand_device::MAX_MUMU_INSTANCE_NAME_BYTES
                    || name.chars().any(char::is_control)
                {
                    return Err(ActingdCode::InstanceBindingKeyInvalid.code());
                }
                Ok(Some(InstanceBindingKey::Name(name.to_owned())))
            }
        }
    }

    /// Workflow #369 S6a: whether `start_emulator: true` is refused on this instance, which has
    /// no emulator the daemon can start: a fixture, or an instance bound otherwise than by
    /// discovery (`start_emulator_requires_discovery_binding`).
    fn start_emulator_refused(&self) -> Result<bool, Code> {
        Ok(self.fixture_backend.is_some() || self.binding_key()?.is_none())
    }

    /// Validates everything that does not need discovery; the ADB target is completed later.
    /// Declared `adb_path`/`host`/`port` stay declared values to be cross-checked; no default
    /// host or port applies to a discovery-bound instance. An `adb_path` that is absent or
    /// names the install root's adb selects that adb instead (Workflow #337).
    fn deferred_backend(self, key: InstanceBindingKey) -> Result<ConfiguredInstance, Code> {
        if self.serial.is_some() {
            return Err(ActingdCode::InstanceBindingKeyInvalid.code());
        }
        if self
            .adb_path
            .as_ref()
            .is_some_and(|value| value.trim().is_empty())
            || self
                .host
                .as_ref()
                .is_some_and(|value| value.trim().is_empty())
            || self.port == Some(0)
        {
            return Err(ActingdCode::InstanceConfigInvalid.code());
        }
        self.application_id
            .as_ref()
            .filter(|value| !value.trim().is_empty())
            .ok_or(ActingdCode::ApplicationIdentityMissing.code())?;
        self.backend_choices()?;
        for timeout in [
            self.command_timeout_ms,
            self.handshake_timeout_ms,
            self.shutdown_timeout_ms,
            self.tap_hold_ms,
        ] {
            bounded_duration(timeout)?;
        }
        // The remaining registration rules need no discovery result either (the
        // `nemu_app_index` pairing, alias and application identity): run the same
        // `device_registration` provider startup binds with. Only the ADB target is a
        // stand-in, replaced by the discovered one at startup; `check-config` registers the
        // stand-in so the registry judges the declaration exactly as an explicit entry.
        let stand_in = InstanceSpec::real(self.clone().device_registration(
            "adb".to_owned(),
            default_device_host(),
            None,
        )?);
        Ok(ConfiguredInstance::Deferred(Box::new(DeferredInstance {
            alias: self.alias.clone(),
            key,
            config: self,
            stand_in,
        })))
    }

    fn backend_choices(&self) -> Result<(TouchBackendChoice, CaptureBackendChoice), Code> {
        let touch_backend = self
            .touch_backend
            .as_deref()
            .ok_or(ActingdCode::TouchBackendInvalid.code())?;
        let capture_backend = self
            .capture_backend
            .as_deref()
            .ok_or(ActingdCode::CaptureBackendInvalid.code())?;
        let requested = TouchBackendChoice::parse(touch_backend)
            .map_err(|_| ActingdCode::TouchBackendInvalid.code())?;
        if matches!(
            requested,
            TouchBackendChoice::Auto | TouchBackendChoice::AutoFastest
        ) {
            return Err(ActingdCode::TouchBackendMustBeExplicit.code());
        }
        let capture_requested = CaptureBackendChoice::parse(capture_backend)
            .map_err(|_| ActingdCode::CaptureBackendInvalid.code())?;
        if matches!(
            capture_requested,
            CaptureBackendChoice::Auto | CaptureBackendChoice::AutoFastest
        ) {
            return Err(ActingdCode::CaptureBackendMustBeExplicit.code());
        }
        // #398 R1 §5.1 (RD-3i) and §3.1 (RD-1b): which backends the instance's device kind
        // has is checked with its `device` member (`device_binding::check_device`).
        Ok((requested, capture_requested))
    }

    /// Workflow #337 (A4): an absent `adb_path` takes the install root's adb, checked by
    /// `ac_adb::require`; outside an install root it is still refused.
    fn configured_adb_path(&self) -> Result<String, Code> {
        self.adb_path
            .clone()
            .or_else(|| self.adb.selected().map(ac_adb::InstalledAdb::path_string))
            .ok_or(ActingdCode::InstanceConfigInvalid.code())
    }

    fn device_backend(self) -> Result<InstanceSpec, Code> {
        let adb_path = self.configured_adb_path()?;
        let host = self.host.clone().unwrap_or_else(default_device_host);
        let port = self.port.unwrap_or_else(default_device_port);
        self.device_registration(adb_path, host, Some(port))
            .map(InstanceSpec::real)
    }

    /// Builds the device registration for one ADB target (explicit or discovered). `None` is
    /// a discovered instance that is stopped: it registers with a pending endpoint and the
    /// port placeholder is never dispatched (`ExecutionBackendRegistry` refuses every session
    /// while pending).
    fn device_registration(
        self,
        adb_path: String,
        host: String,
        port: Option<u16>,
    ) -> Result<ExecutionBackendRegistration, Code> {
        let connect = self.connect.unwrap_or_else(enabled);
        if adb_path.trim().is_empty()
            || host.trim().is_empty()
            || port == Some(0)
            || self
                .serial
                .as_ref()
                .is_some_and(|value| value.trim().is_empty())
        {
            return Err(ActingdCode::InstanceConfigInvalid.code());
        }
        let (requested, capture_requested) = self.backend_choices()?;
        // #402 HS-1 (`actingd-config` revision 26): an emulator entry may name `nemu_app_index`
        // whatever its backends, and Nemu touch no longer needs it in the file. The index is
        // checked whenever the entry names it and is used only by Nemu touch, which still needs
        // Nemu capture beside it (`nemu_input_requires_paired_capture`, the registry's own
        // refusal). #402 HS-3: the registration keeps a named index whatever the backends (a
        // switch to Nemu touch opens with the file's value); without one the Runtime resolves it
        // when it opens the paired session.
        let nemu_app_index = self
            .nemu_app_index
            .map(|index| {
                actingcommand_device::NemuAppIndex::try_from(index)
                    .map_err(|_| ActingdCode::NemuAppIndexInvalid.code())
            })
            .transpose()?;
        if requested == TouchBackendChoice::NemuIpc
            && capture_requested != CaptureBackendChoice::NemuIpc
        {
            return Err(
                actingcommand_runtime_host::HostCode::NemuInputRequiresPairedCapture.code(),
            );
        }
        let application_id = self
            .application_id
            .filter(|value| !value.trim().is_empty())
            .ok_or(ActingdCode::ApplicationIdentityMissing.code())?;
        // Workflow #515 T3: a launch component names the entry's own package and an activity
        // (`<package>/<activity>`), nothing else; only an Android handset names one
        // (`device_binding::check_device`).
        if self.launch_component.as_deref().is_some_and(|component| {
            !actingcommand_device::launch_component_of(component, &application_id)
        }) {
            return Err(ActingdCode::InstanceConfigInvalid.code());
        }
        // Workflow #515 T3: an Android handset's application, its Android user (`0` when the entry
        // names none) and its launch component; an emulator's registration carries none.
        let handset_application = self.handset.as_ref().map(|_| HandsetApplication {
            user: self.android_user_id.unwrap_or_default(),
            launch_component: self.launch_component.clone(),
        });
        let mut adb = AdbConfig {
            adb_path,
            ..AdbConfig::default()
        };
        if let Some(timeout) = bounded_duration(self.command_timeout_ms)? {
            adb.command_timeout = timeout;
        }
        // Workflow #398 RD-1a: a configured serial is shown only as `handset:<alias>`. RD-1b
        // (model-398 v1.1 §3.1): a handset is addressed by its bound serial (an unbound one by
        // the stand-in no session opens on) and is never `adb connect`ed.
        let handset = self.handset.clone();
        let target = match &handset {
            Some(handset) => DeviceTarget {
                serial: Some(handset.binding().map_or_else(
                    || DeviceSerial::unbound_handset(&self.alias),
                    |binding| binding.serial().clone(),
                )),
                host,
                port: port.unwrap_or(0),
                connect: false,
            },
            None => DeviceTarget {
                serial: self
                    .serial
                    .map(|serial| DeviceSerial::handset(serial, &self.alias)),
                host,
                port: port.unwrap_or(0),
                connect,
            },
        };
        let mut maatouch = MaaTouchConfig::default();
        // The injected `ACTINGCOMMAND_MINITOUCH_PATH` (only under `allow_env_overrides`)
        // replaces the bundled path; every configured path below keeps precedence over it.
        let mut minitouch = MinitouchConfig::from_env_overrides(&self.env_overrides);
        // Daemon-level `device_paths` first; the per-instance path keeps precedence.
        if let Some(path) = &self.device_paths.maatouch_path {
            maatouch.local_path = path.clone();
        }
        if let Some(path) = &self.device_paths.minitouch_path {
            minitouch.local_path = path.clone();
        }
        if let Some(path) = self.maatouch_local_path {
            maatouch.local_path = path;
        }
        if let Some(path) = self.minitouch_local_path {
            minitouch.local_path = path;
        }
        if let Some(push) = self.push_touch_tool {
            maatouch.push = push;
            minitouch.push = push;
        }
        if let Some(timeout) = bounded_duration(self.handshake_timeout_ms)? {
            maatouch.handshake_timeout = timeout;
            minitouch.handshake_timeout = timeout;
        }
        if let Some(timeout) = bounded_duration(self.shutdown_timeout_ms)? {
            maatouch.shutdown_timeout = timeout;
            minitouch.shutdown_timeout = timeout;
        }
        if let Some(hold) = bounded_duration(self.tap_hold_ms)? {
            maatouch.tap_hold = hold;
            minitouch.tap_hold = hold;
        }
        // The injected environment fallbacks (empty unless `allow_env_overrides`) apply only
        // where a daemon-level path below is absent; otherwise discovery applies.
        let mut capture = CaptureBackendConfig::new(adb.clone(), target.clone())
            .with_requested(capture_requested)
            .with_env_overrides(&self.env_overrides);
        if let Some(path) = &self.device_paths.droidcast_apk {
            capture.droidcast.local_apk = Some(path.clone());
        }
        if let Some(path) = &self.device_paths.nemu_folder {
            capture.nemu.nemu_folder = Some(path.clone());
        }
        if let Some(path) = &self.device_paths.nemu_ipc_dll {
            capture.nemu.dll_path = Some(path.clone());
        }
        let touch = TouchBackendConfig::new(adb, target, maatouch)
            .with_minitouch_config(minitouch)
            .with_requested(requested);
        ExecutionBackendRegistration::new(
            self.alias,
            self.instance_id,
            application_id,
            touch,
            capture,
        )
        .and_then(|registration| match nemu_app_index {
            Some(index) => registration.with_nemu_app_index(index),
            None => Ok(registration),
        })
        .map(|registration| match handset {
            Some(handset) => registration.with_handset(handset),
            None => registration,
        })
        .map(|registration| match handset_application {
            Some(application) => registration.with_handset_application(application),
            None => registration,
        })
        .map_err(|_| ActingdCode::InstanceRegistrationInvalid.code())
    }

    /// Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): the registration of
    /// an iOS handset, bound or not. This build has no backend for its device system, so the
    /// Runtime refuses every capture, input and application operation on it before anything is
    /// opened (`device_system_backend_missing`): its two backends are stand-ins on the stand-in
    /// target of an unbound handset (`handset:<alias>`, no serial), never opened, and its adb is a
    /// stand-in name that never runs, as a discovery-bound entry's is before its discovery.
    fn ios_registration(self) -> Result<ExecutionBackendRegistration, Code> {
        let application_id = self
            .application_id
            .filter(|value| !value.trim().is_empty())
            .ok_or(ActingdCode::ApplicationIdentityMissing.code())?;
        let target = DeviceTarget {
            serial: Some(DeviceSerial::unbound_handset(&self.alias)),
            host: default_device_host(),
            port: 0,
            connect: false,
        };
        let adb = AdbConfig {
            adb_path: "adb".to_owned(),
            ..AdbConfig::default()
        };
        let capture = CaptureBackendConfig::new(adb.clone(), target.clone())
            .with_requested(CaptureBackendChoice::Adb);
        let touch = TouchBackendConfig::new(adb, target, MaaTouchConfig::default())
            .with_requested(TouchBackendChoice::AdbShellInput);
        let handset = self.handset;
        // Workflow #479 F-3a: its capture's source, `acib` (the stand-ins above open nothing).
        let ios_capture = self.ios_capture;
        ExecutionBackendRegistration::new(
            self.alias,
            self.instance_id,
            application_id,
            touch,
            capture,
        )
        .map(|registration| match handset {
            Some(handset) => registration.with_handset(handset),
            None => registration,
        })
        .map(|registration| match ios_capture {
            Some(source) => registration.with_ios_capture(source),
            None => registration,
        })
        .map_err(|_| ActingdCode::InstanceRegistrationInvalid.code())
    }

    fn fixture_backend(self) -> Result<InstanceSpec, Code> {
        if self.application_id.is_some()
            || self.startup_package.is_some()
            || self.nemu_app_index.is_some()
            || self.instance_index.is_some()
            || self.instance_name.is_some()
            || self.adb_path.is_some()
            || self.serial.is_some()
            || self.host.is_some()
            || self.port.is_some()
            || self.connect.is_some()
            || self.touch_backend.is_some()
            || self.capture_backend.is_some()
            || self.command_timeout_ms.is_some()
            || self.maatouch_local_path.is_some()
            || self.minitouch_local_path.is_some()
            || self.push_touch_tool.is_some()
            || self.handshake_timeout_ms.is_some()
            || self.shutdown_timeout_ms.is_some()
            || self.tap_hold_ms.is_some()
            || self.device.is_some()
            || self.android_user_id.is_some()
            || self.launch_component.is_some()
        {
            return Err(ActingdCode::FixtureDeviceFieldsForbidden.code());
        }
        let configured = self
            .fixture_backend
            .ok_or(ActingdCode::FixtureBackendMissing.code())?;
        if actingcommand_contract::validate_instance_alias(&self.alias).is_err()
            || configured.frames.is_empty()
            || configured.frames.len() > MAX_FIXTURE_FRAMES
            || configured.max_inputs > MAX_FIXTURE_INPUTS
        {
            return Err(ActingdCode::FixtureBackendInvalid.code());
        }
        let mut resident_bytes = 0_usize;
        let frames = configured
            .frames
            .into_iter()
            .map(|frame| {
                let expected_bytes = usize::try_from(frame.width)
                    .ok()
                    .and_then(|width| {
                        usize::try_from(frame.height)
                            .ok()
                            .and_then(|height| width.checked_mul(height))
                    })
                    .and_then(|pixels| pixels.checked_mul(3))
                    .ok_or(ActingdCode::FixtureFrameSizeInvalid.code())?;
                if expected_bytes == 0
                    || expected_bytes > MAX_FIXTURE_FRAME_BYTES
                    || frame.rgb.len() != expected_bytes
                {
                    return Err(ActingdCode::FixtureFrameSizeInvalid.code());
                }
                resident_bytes = resident_bytes
                    .checked_add(expected_bytes)
                    .ok_or(ActingdCode::FixtureResidentSizeInvalid.code())?;
                if resident_bytes > MAX_FIXTURE_RESIDENT_BYTES {
                    return Err(ActingdCode::FixtureResidentSizeInvalid.code());
                }
                Frame::from_pixels(
                    frame.width,
                    frame.height,
                    frame.rgb,
                    PixelFormat::Rgb8,
                    CaptureBackendName::FixtureSimulation,
                )
                .map_err(|_| ActingdCode::FixtureFrameInvalid.code())
            })
            .collect::<Result<Vec<_>, _>>()?;
        InstanceSpec::fixture(
            self.alias,
            self.instance_id,
            FixtureInstanceSpec::new(frames, configured.max_inputs),
        )
        .map_err(|_| ActingdCode::FixtureBackendInvalid.code())
    }
}

impl ConfiguredProvider {
    fn new(
        instances: Vec<ConfiguredInstance>,
        mumu_root: Option<PathBuf>,
        vision: Option<ConfiguredVision>,
        env_overrides: EnvOverrides,
        device_groups: DeviceGroups,
    ) -> Self {
        let mut specs = Vec::new();
        let mut deferred = Vec::new();
        for instance in instances {
            match instance {
                ConfiguredInstance::Spec(spec) => specs.push(spec),
                ConfiguredInstance::Deferred(entry) => deferred.push(*entry),
            }
        }
        Self {
            instances: specs,
            deferred,
            vision,
            mumu_root,
            env_overrides,
            device_groups,
        }
    }

    /// The `vision` section, when configured (`check-config` lists it as startup does).
    pub(super) fn vision(&self) -> Option<&ConfiguredVision> {
        self.vision.as_ref()
    }

    /// The scheduled-execution mode of a configured alias; a discovery-bound instance is a
    /// device. Alias uniqueness is the registry's rule, so the first declaration answers.
    pub(super) fn mode_for_alias(&self, instance_alias: &str) -> Option<ScheduledExecutionMode> {
        self.instances
            .iter()
            .find(|spec| spec.alias() == instance_alias)
            .map(spec_mode)
            .or_else(|| {
                self.deferred
                    .iter()
                    .any(|entry| entry.alias == instance_alias)
                    .then_some(ScheduledExecutionMode::DeviceRegistry)
            })
    }

    /// Every configured alias with its mode (policy bootstrap, `check-config`).
    pub(super) fn modes(&self) -> BTreeMap<String, ScheduledExecutionMode> {
        let mut modes = BTreeMap::new();
        for spec in &self.instances {
            modes
                .entry(spec.alias().to_owned())
                .or_insert_with(|| spec_mode(spec));
        }
        for entry in &self.deferred {
            modes
                .entry(entry.alias.clone())
                .or_insert(ScheduledExecutionMode::DeviceRegistry);
        }
        modes
    }

    /// Workflow #513 B1-1a: the ids of the instances bound by discovery (`instance_index` or
    /// `instance_name`), the ones a start registers as such (the dry run of a change of one
    /// instance checks a candidate with them, `instance_change.rs`).
    pub(super) fn discovery_bound(&self) -> BTreeSet<InstanceId> {
        self.deferred
            .iter()
            .map(|entry| entry.stand_in.instance_id())
            .collect()
    }

    /// The binding keys of the instances still waiting for discovery (`check-config`).
    pub(super) fn deferred_bindings(&self) -> BTreeMap<String, InstanceBindingKey> {
        self.deferred
            .iter()
            .map(|entry| (entry.alias.clone(), entry.key.clone()))
            .collect()
    }

    /// The configured `mumu_root`, already validated as absolute (`check-config` reporting).
    pub(super) fn mumu_root(&self) -> Option<&Path> {
        self.mumu_root.as_deref()
    }

    /// The injected `ACTINGCOMMAND_NEMU_FOLDER` value (`None` unless `allow_env_overrides`),
    /// the resolver's environment rung (`check-config` reporting, discovery).
    pub(super) fn env_nemu_folder(&self) -> Option<&Path> {
        self.env_overrides.nemu_folder.as_deref()
    }

    /// The discovery surface startup and `check-config` register: the configured
    /// `mumu_root` plus the injected environment rung.
    fn discovery_spec(&self) -> DiscoverySpec {
        DiscoverySpec::new(self.mumu_root.clone())
            .with_env_nemu_folder(self.env_overrides.nemu_folder.clone())
    }

    fn instance_count(&self) -> usize {
        self.instances.len() + self.deferred.len()
    }

    /// Workflow #513 B1-1b (`instance_change.rs`): the registration of the entry `alias` as the
    /// start registers it, the rest of the provider dropped: an explicit or fixture entry's
    /// registration as it is, or an entry bound by discovery to complete from one discovery
    /// (`provider_startup::AddedDeferred`) with the device groups and the instances the Runtime
    /// holds bound by discovery (`discovered`). An explicit entry bound to the endpoint of one of
    /// those outside one device group is the start's refusal (`undeclared_shared_device`). `None`
    /// for an alias the file has no entry of.
    pub(super) fn into_added(
        self,
        alias: &str,
        discovered: &[provider_startup::DiscoveredEntry],
    ) -> Option<Result<AddedInstance, Outcome>> {
        let Self {
            instances,
            deferred,
            device_groups,
            ..
        } = self;
        if let Some(spec) = instances.into_iter().find(|spec| spec.alias() == alias) {
            return Some(
                match provider_startup::undeclared_sharing_of_explicit(
                    alias,
                    discovered,
                    &device_groups,
                ) {
                    Some((_, failure)) => Err(failure.outcome),
                    None => Ok(AddedInstance::Registered(spec)),
                },
            );
        }
        let entry = deferred.into_iter().find(|entry| entry.alias == alias)?;
        Some(Ok(AddedInstance::Deferred(Box::new(
            provider_startup::AddedDeferred::new(entry, device_groups, discovered.to_vec()),
        ))))
    }

    /// The registry as configured, before provider startup: no vision provider, and every
    /// discovery-bound instance registered with its stand-in target. `check-config`
    /// validates and reports through it; the daemon registers once, at startup, after
    /// discovery (`assemble_provider`).
    pub(super) fn into_registry(self) -> Result<ExecutionBackendRegistry, RuntimeHostError> {
        let discovery = self.discovery_spec();
        let Self {
            mut instances,
            deferred,
            ..
        } = self;
        instances.extend(deferred.into_iter().map(|entry| entry.stand_in));
        ExecutionBackendRegistry::from_assembly(ProviderAssembly {
            instances,
            vision: None,
            discovery: Some(discovery),
        })
    }
}

fn spec_mode(spec: &InstanceSpec) -> ScheduledExecutionMode {
    match spec.mode() {
        InstanceMode::Real(_) => ScheduledExecutionMode::DeviceRegistry,
        InstanceMode::Fixture(_) => ScheduledExecutionMode::FixtureSimulation,
    }
}

fn bounded_duration(value: Option<u64>) -> Result<Option<Duration>, Code> {
    match value {
        Some(value) if value == 0 || value > MAX_TIMEOUT_MS => {
            Err(ActingdCode::TimeoutInvalid.code())
        }
        Some(value) => Ok(Some(Duration::from_millis(value))),
        None => Ok(None),
    }
}

fn default_device_host() -> String {
    "127.0.0.1".to_string()
}

const fn default_device_port() -> u16 {
    16384
}

const fn enabled() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::{ConfigParameterSource, FactScalar, IdentifierIssuer};
    use actingcommand_device::DeviceError;
    use serde_json::json;
    use tempfile::TempDir;

    #[test]
    fn fixture_input_operations_remain_unwrapped() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "neutral.fixture", "instance_id": id.transport(),
                "fixture_backend": {
                    "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}], "max_inputs": 1
                }
            }]
        });
        let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
        let registry = config
            .assemble()
            .expect("runtime assembly")
            .provider
            .into_registry()
            .expect("configured registry");
        let mut backend = ExecutionBackendProvider::open_input(&registry, "neutral.fixture")
            .expect("fixture input");
        let issuer = actingcommand_contract::IdentifierIssuer::new().expect("ids");
        let witness = actingcommand_contract::issue_fenced_write(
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
        );
        backend
            .tap(&witness, 10, 20)
            .expect("fixture input within budget");
        let error = backend
            .tap(&witness, 10, 20)
            .expect_err("fixture input budget remains bounded");
        assert_eq!(error, DeviceError::fatal("fixture input budget exhausted"));
        assert!(error.diagnostic().is_none());
        assert!(error.diagnostic_context().is_none());
    }

    // C1B9 v16 D04: PR298 review 5120590779; CI33961302177 preserves the first red.
    // Endpoint privacy regression: Workflow #241 / #241-MAATOUCH-DIAGNOSTIC-PRIVACY-v3.
    // DEVICE-DIAGNOSTIC-v1: real missing-ADB failures use the configured provider and official IPC.
    #[test]
    fn formal_device_registry_failures_preserve_native_cause_and_public_privacy_in_ledger() {
        use actingcommand_contract::{
            EventActor, EventPayload, EventQuery, EventSource, EventType, InputAction,
            RuntimeErrorCode, RuntimePayload, Sensitivity,
        };
        use actingcommand_ledger::{GlobalLedger, GlobalLedgerEvidenceConfig};
        use actingcommand_runtime_client::{RuntimeClient, RuntimeClientConfig};
        use actingcommand_runtime_host::RuntimeHost;

        // Workflow #398 RD-1a: a configured serial is bound for the whole test process and
        // redacted wherever it appears, so the serial rows are neutral fake serials. A target
        // configured by host and port is labelled `HOST:PORT` and kept as it is, so the address
        // forms (IPv4, IPv6, host name) are rows configured that way (train 3 review fix).
        for (capture, by_serial, endpoint) in [
            (false, true, "TESTSERIAL0006"),
            (true, true, "TESTSERIAL0007"),
            (true, true, "TESTSERIAL0008"),
            (true, true, "TESTSERIAL0009"),
            (false, false, "127.0.0.1:16384"),
            (true, false, "198.51.100.42:16416"),
            (true, false, "[2001:db8::42]:16416"),
            (true, false, "device.example.test:16416"),
        ] {
            let root = TempDir::new().expect("tempdir");
            let id = IdentifierIssuer::new()
                .expect("issuer")
                .mint_instance_id()
                .expect("instance id");
            let missing_adb = root.path().join("missing-adb.exe");
            let mut instance = json!({
                "alias": "neutral.device", "instance_id": id.transport(),
                "application_id": "neutral.application", "adb_path": missing_adb,
                "connect": false,
                "touch_backend": "adb_shell_input", "capture_backend": "adb"
            });
            if by_serial {
                instance["serial"] = json!(endpoint);
            } else {
                let (host, port) = endpoint.rsplit_once(':').expect("HOST:PORT");
                instance["host"] = json!(host);
                instance["port"] = json!(port.parse::<u16>().expect("port"));
            }
            let value = json!({
                "schema_version": CONFIG_SCHEMA_VERSION,
                "state_root": root.path(),
                "bind_host": "127.0.0.1", "bind_port": 0,
                "secret_fingerprint_salt": "0123456789abcdef",
                "instances": [instance]
            });
            let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
            let assembly = config.assemble().expect("runtime assembly");
            let registry = assembly
                .provider
                .into_registry()
                .expect("configured registry");
            let host = RuntimeHost::start(assembly.host, Arc::new(registry)).expect("runtime host");
            let client = RuntimeClient::connect(
                RuntimeClientConfig::new(
                    root.path(),
                    actingcommand_runtime_client::RuntimeChannel::Cli,
                    EventActor::Cli,
                    EventSource::Cli,
                )
                .with_io_timeout(Duration::from_secs(2)),
            )
            .expect("official client");
            let error = if capture {
                client
                    .observe_readonly("neutral.device")
                    .expect_err("missing ADB capture fails")
            } else {
                let token = client.acquire_lease("neutral.device").expect("lease");
                client
                    .input(&token, InputAction::Reset)
                    .expect_err("missing ADB input open fails")
            };
            assert_eq!(
                error.projection().expect("typed error").code,
                if capture {
                    RuntimeErrorCode::CaptureFailed
                } else {
                    RuntimeErrorCode::BackendOpenFailed
                }
            );
            // #411 A54 (ISO-1, #419): the Runtime did not latch, so the receipt does not say
            // the host halted.
            assert!(!error.is_fatal());
            let receipt_text = format!("{error:?} {error}");
            assert!(!receipt_text.contains(endpoint));
            assert!(!receipt_text.contains("failed to spawn adb"));
            assert!(host.fatal_error().expect("health").is_none());
            drop(client);
            host.close().expect("close host after the request failure");
            let ledger =
                GlobalLedger::open_evidence(GlobalLedgerEvidenceConfig::new(root.path()), |_| None)
                    .expect("read closed authoritative ledger");
            assert!(ledger.corrupt_tail().is_none());
            let events = ledger.query(&EventQuery::default());
            let failure_type = if capture {
                EventType::CaptureFailed
            } else {
                EventType::InputFailed
            };
            let failures = events
                .iter()
                .filter(|event| event.event_type() == failure_type)
                .collect::<Vec<_>>();
            assert_eq!(failures.len(), 1);
            let failure = failures[0];
            // Ledger revision 3: the native cause is a link of the failure's outcome that
            // carries the device's text as `raw_text`.
            fn foreign_text(
                outcome: &actingcommand_contract::outcome::Outcome,
            ) -> Option<&actingcommand_contract::outcome::Outcome> {
                if outcome.value("raw_text").is_some() {
                    return Some(outcome);
                }
                outcome
                    .causes()
                    .iter()
                    .find_map(|link| foreign_text(link.outcome()))
            }
            let details = events
                .iter()
                .filter_map(|event| {
                    let EventPayload::Runtime(RuntimePayload::Failed(payload)) = event.payload()
                    else {
                        return None;
                    };
                    let lifecycle = payload.lifecycle_failure()?;
                    foreign_text(payload.outcome())
                        .map(|native| (event, payload, lifecycle, native))
                })
                .collect::<Vec<_>>();
            assert_eq!(details.len(), 1, "one private native cause per operation");
            let (event, payload, lifecycle, native) = details[0];
            assert_eq!(lifecycle.entered_event_id(), Some(*failure.event_id()));
            assert_eq!(
                event.links().correlation_id(),
                failure.links().correlation_id()
            );
            assert_eq!(event.sensitivity(), Sensitivity::Sensitive);
            let detail = lifecycle.primary_detail().expect("actual device context");
            assert_eq!(detail.category(), "native");
            assert_eq!(detail.stage(), "adb_ensure_device_get_state");
            assert_eq!(
                detail.backend(),
                if capture {
                    "adb_screencap"
                } else {
                    "adb_shell_input"
                }
            );
            assert_eq!(detail.operation(), "ensure_device");
            // Ledger revision 3: the device's text is foreign text, declared sensitive.
            assert_eq!(
                payload.outcome().foreign_text_sensitivity(),
                Some(Sensitivity::Sensitive)
            );
            assert!(native.value("raw_text_truncated").is_none());
            let text = native
                .value("raw_text")
                .and_then(serde_json::Value::as_str)
                .expect("native cause");
            assert!(text.contains("failed to spawn adb"));
            // Workflow #398 RD-1a (model-398 v1.1 §3.5 rules 2 and 4): a configured serial
            // reaches the native cause only as its label token; a `HOST:PORT` target keeps its
            // address there, as before.
            if by_serial {
                assert!(!text.contains(endpoint));
                assert!(text.contains("[device:handset:neutral.device]"));
            } else {
                assert!(text.contains(endpoint));
            }
            if !capture {
                assert!(text.contains("child_operation=ensure_device"));
            }
            let public = serde_json::to_string(&event.payload().public_projection())
                .expect("public payload");
            assert!(!public.contains(endpoint));
            assert!(!public.contains("failed to spawn adb"));
            assert!(!public.contains("missing-adb.exe"));
        }
    }

    // Workflow #389 U-2 (unified interface model v2.2.3 §4.1, §4.2, §8.2 TU-7; register U4): the
    // two Lab options are read once at start and reported as `config.parameters.top_level`
    // rows: absent means `false` (the Lab is not installed by default); a file that names one
    // reports it explicit. No instruction may change them, and nothing is refused by them in
    // v0.12.0.
    #[test]
    fn u2_the_two_lab_options_are_read_and_reported_and_never_settable() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let base = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "neutral.fixture", "instance_id": id.transport(),
                "fixture_backend": {
                    "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}], "max_inputs": 1
                }
            }]
        });
        let default = ConfigParameterSource::Default;
        let explicit = ConfigParameterSource::Explicit;
        for (named, authoring, debugging) in [
            (None, (false, default), (false, default)),
            (Some(true), (true, explicit), (false, default)),
        ] {
            let mut value = base.clone();
            if let Some(authoring) = named {
                value["lab_module_authoring"] = json!(authoring);
            }
            let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
            let assembly = config.assemble().expect("runtime assembly");
            for (key, (expected, source)) in [
                ("lab_module_authoring", authoring),
                ("lab_module_debugging", debugging),
            ] {
                let parameter = assembly
                    .manifest
                    .parameters
                    .iter()
                    .find(|parameter| parameter.key == key)
                    .unwrap_or_else(|| panic!("{key} is reported"));
                assert_eq!(parameter.value, FactScalar::Boolean(expected), "{key}");
                assert_eq!(parameter.source, source, "{key}");
                assert!(!parameter.settable, "{key}");
                assert_eq!(
                    actingcommand_contract::config_parameter_section(key),
                    actingcommand_contract::CONFIG_TOP_LEVEL_SECTION
                );
            }
        }
    }

    #[test]
    fn typed_config_builds_loopback_host_and_registry() {
        let root = TempDir::new().expect("tempdir");
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": root.path(),
            "bind_host": "127.0.0.1",
            "bind_port": 0,
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "node.a",
                "instance_id": id.transport(),
                "application_id": "neutral.application",
                "adb_path": "adb",
                "port": 16384,
                "touch_backend": "maatouch",
                "capture_backend": "adb",
                "push_touch_tool": false
            }]
        });
        for (explicit, source) in [
            (false, ConfigParameterSource::Default),
            (true, ConfigParameterSource::Explicit),
        ] {
            let mut value = value.clone();
            if explicit {
                // Workflow #375 R5c: both dedup switches, each against its default.
                value["frame_retention_dedup_error"] = json!(false);
                value["frame_retention_dedup_lab"] = json!(true);
                // Workflow #318 cfg2: the new tunables ride the same explicit/default toggle.
                value["performance"] = json!({
                    "pressure_start_samples": 5,
                    "pressure_end_samples": 7
                });
                value["device_paths"] = json!({ "nemu_folder": root.path() });
            }
            let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
            let assembly = config.assemble().expect("runtime assembly");
            let parameter = |key: &str| {
                assembly
                    .manifest
                    .parameters
                    .iter()
                    .find(|parameter| parameter.key == key)
            };
            // cfg2: every reported value is the host's effective one, not a library default.
            let performance_monitor = assembly
                .host
                .performance_monitor()
                .expect("assembled performance monitor");
            // Workflow #385 P-c: the streaks are rows of the `performance` section, at the file
            // members they had.
            for (key, expected, effective) in [
                (
                    monitor::PRESSURE_START_SAMPLES,
                    if explicit { 5 } else { 3 },
                    performance_monitor.pressure_start_samples(),
                ),
                (
                    monitor::PRESSURE_END_SAMPLES,
                    if explicit { 7 } else { 3 },
                    performance_monitor.pressure_end_samples(),
                ),
            ] {
                let parameter = parameter(key).expect("pressure streak parameter");
                assert_eq!(parameter.value, FactScalar::Integer(expected));
                assert_eq!(parameter.value, FactScalar::Integer(i64::from(effective)));
                assert_eq!(parameter.source, source);
            }
            let sample_interval =
                parameter(monitor::SAMPLE_INTERVAL_MS).expect("sample interval parameter");
            assert_eq!(
                sample_interval.value,
                FactScalar::DurationMs(
                    u64::try_from(performance_monitor.sample_interval().as_millis())
                        .expect("sample interval ms")
                )
            );
            assert_eq!(sample_interval.source, ConfigParameterSource::Default);
            // Workflow #375 R5c: a file without the dedup switches (the v0.11.4 form) keeps the
            // defaults, error windows on and Lab output off; each named key is applied.
            for (key, expected, effective) in [
                (
                    "frame_retention_dedup_error",
                    !explicit,
                    assembly.host.frame_retention_dedup_error(),
                ),
                (
                    "frame_retention_dedup_lab",
                    explicit,
                    assembly.host.frame_retention_dedup_lab(),
                ),
            ] {
                let parameter = parameter(key).expect("dedup switch parameter");
                assert_eq!(parameter.value, FactScalar::Boolean(expected));
                assert_eq!(effective, expected);
                assert_eq!(parameter.source, source);
            }
            let scheduler = assembly.host.scheduler();
            assert_eq!(
                parameter("scheduler.lease_ttl_ms")
                    .expect("scheduler parameter")
                    .value,
                FactScalar::DurationMs(scheduler.lease_ttl_ms)
            );
            match parameter("device_paths.nemu_folder") {
                Some(nemu_folder) => {
                    assert!(explicit);
                    assert_eq!(
                        nemu_folder.value,
                        FactScalar::String(root.path().display().to_string())
                    );
                    assert_eq!(nemu_folder.source, ConfigParameterSource::Explicit);
                }
                None => assert!(!explicit),
            }
            assert!(
                parameter("device_paths.nemu_ipc_dll").is_none(),
                "an unconfigured device path is omitted, never invented"
            );
            assert_eq!(assembly.host.state_root(), root.path());
            let configuration = assembly
                .provider
                .into_registry()
                .expect("configured registry")
                .resolve("node.a")
                .expect("registered instance")
                .configuration()
                .cloned()
                .expect("effective device configuration");
            assert_eq!(
                configuration.input_backend,
                TouchBackendChoice::MaaTouch.as_str()
            );
            assert_eq!(
                configuration.capture_backend,
                CaptureBackendChoice::Adb.as_str()
            );
            // Workflow #513 A1: the frame cleaner is always on, and neither retired key is a
            // parameter.
            let retention = assembly
                .manifest
                .subsystems
                .iter()
                .find(|subsystem| subsystem.name == "frame_retention")
                .expect("frame retention subsystem");
            assert!(retention.enabled);
            assert_eq!(
                retention.outcome,
                Outcome::new(ActingdCode::ConfigSubsystemAlwaysOn)
            );
            for retired in ["frame_retention_enabled", "device_diagnostic_mode"] {
                assert!(parameter(retired).is_none(), "{retired}");
            }
        }
        // cfg2: a pressure streak outside 1..=30 and a relative or missing device path are
        // refused at assembly with their own codes.
        for (section, invalid, code) in [
            (
                "performance",
                json!({ "pressure_start_samples": 0 }),
                "invalid_pressure_samples",
            ),
            (
                "performance",
                json!({ "pressure_end_samples": 31 }),
                "invalid_pressure_samples",
            ),
            (
                "device_paths",
                json!({ "minitouch_path": "external-tools/minitouch/minitouch" }),
                "device_path_invalid",
            ),
            (
                "device_paths",
                json!({ "droidcast_apk": root.path().join("missing.apk") }),
                "device_path_invalid",
            ),
        ] {
            let mut value = value.clone();
            value[section] = invalid;
            let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
            assert_eq!(config.assemble().err().map(Code::as_str), Some(code));
        }
    }

    #[test]
    fn missing_application_identity_is_rejected_before_runtime_start() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "neutral.instance",
                "instance_id": id.transport(),
                "adb_path": "adb",
                "port": 16384,
                "touch_backend": "maatouch",
                "capture_backend": "adb"
            }]
        });
        let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
        assert_eq!(
            config.assemble().err().map(Code::as_str),
            Some("application_identity_missing")
        );
    }

    /// Workflow #369 S6a (model 369 v3.1 H-5, #643's test): only a discovery-bound instance has
    /// an emulator the daemon can start, so `start_emulator: true` on an instance bound by its
    /// port is refused with `start_emulator_requires_discovery_binding`, naming the instance.
    #[test]
    fn start_emulator_requires_a_discovery_binding() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "neutral.instance",
                "instance_id": id.transport(),
                "application_id": "neutral.application",
                "adb_path": "adb",
                "port": 16384,
                "touch_backend": "maatouch",
                "capture_backend": "adb",
                "start_emulator": true
            }]
        });
        let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
        assert_eq!(
            config.start_emulator_refusal().as_deref(),
            Some("neutral.instance")
        );
        assert_eq!(
            config.assemble().err().map(Code::as_str),
            Some("start_emulator_requires_discovery_binding")
        );
    }

    #[test]
    fn unknown_config_field_is_rejected() {
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [],
            "unexpected": true
        });
        assert!(serde_json::from_value::<ActingdConfigFile>(value).is_err());
    }

    // Workflow #382 L-5b (apps gate 46): the failed-run (K/T) keys are retired. A configuration
    // that still names either one is refused as an unknown member when it is loaded, by a start
    // and by check-config alike, before anything is assembled (Fail Loud). The key table has no
    // row for either key, so an instruction that names one is `config_key_unknown`.
    #[test]
    fn l5b_a_configuration_naming_a_retired_failed_run_key_is_refused_as_unknown() {
        let root = TempDir::new().expect("tempdir");
        let path = root.path().join("actingd.config.json");
        let base = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": []
        });
        let purposes = [
            actingcommand_contract::InstallConfigPurpose::Running,
            actingcommand_contract::InstallConfigPurpose::CandidateCheck,
        ];
        fs::write(
            &path,
            serde_json::to_vec(&base).expect("configuration JSON"),
        )
        .expect("write the configuration");
        for purpose in purposes {
            assert!(
                load_for(&path, purpose).is_ok(),
                "{purpose:?}: the configuration without a retired key loads"
            );
        }
        // Each key with the value it defaulted to before its retirement (K = 3, T = 7).
        for (key, value) in [
            ("frame_retention_failed_run_successes", 3),
            ("frame_retention_failed_run_days", 7),
        ] {
            let mut named = base.clone();
            named[key] = json!(value);
            fs::write(
                &path,
                serde_json::to_vec(&named).expect("configuration JSON"),
            )
            .expect("write the configuration");
            for purpose in purposes {
                assert_eq!(
                    load_for(&path, purpose).err(),
                    Some(SharedCode::ConfigDecodeFailed.code()),
                    "{purpose:?}: {key}"
                );
            }
            assert!(
                actingcommand_runtime_config::find_row(key).is_none(),
                "{key} has no key table row"
            );
        }
    }

    // Workflow #513 A1 (`actingd-config` revision 44): the switches `frame_retention_enabled` and
    // `device_diagnostic_mode` are retired with no compatibility path. A configuration that still
    // names either one, even with the value the Runtime now always applies, is refused as an
    // unknown member when it is loaded, by a start and by check-config alike; the key table has
    // no row for either.
    #[test]
    fn a1_a_configuration_naming_a_retired_switch_is_refused_as_unknown() {
        let root = TempDir::new().expect("tempdir");
        let path = root.path().join("actingd.config.json");
        let base = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": []
        });
        let purposes = [
            actingcommand_contract::InstallConfigPurpose::Running,
            actingcommand_contract::InstallConfigPurpose::CandidateCheck,
        ];
        fs::write(
            &path,
            serde_json::to_vec(&base).expect("configuration JSON"),
        )
        .expect("write the configuration");
        for purpose in purposes {
            assert!(
                load_for(&path, purpose).is_ok(),
                "{purpose:?}: the configuration without a retired switch loads"
            );
        }
        for (key, value) in [
            ("frame_retention_enabled", json!(true)),
            ("frame_retention_enabled", json!(false)),
            ("device_diagnostic_mode", json!("shadow")),
        ] {
            let mut named = base.clone();
            named[key] = value.clone();
            fs::write(
                &path,
                serde_json::to_vec(&named).expect("configuration JSON"),
            )
            .expect("write the configuration");
            for purpose in purposes {
                assert_eq!(
                    load_for(&path, purpose).err(),
                    Some(SharedCode::ConfigDecodeFailed.code()),
                    "{purpose:?}: {key} {value}"
                );
            }
            assert!(
                actingcommand_runtime_config::find_row(key).is_none(),
                "{key} has no key table row"
            );
        }
    }

    // Workflow #513 A2 (`actingd-config` revision 45): the section `policy.monitor` is retired with
    // the policy monitor's retry of its own request, with no compatibility path. A configuration
    // whose `policy` still names it, empty, with one key or with its four keys at their former
    // defaults, is refused as an unknown member when it is loaded, by a start and by check-config
    // alike; the same `policy` without it loads, and the key table has no row for any of its keys.
    #[test]
    fn a2_a_configuration_naming_policy_monitor_is_refused_as_unknown() {
        let root = TempDir::new().expect("tempdir");
        let path = root.path().join("actingd.config.json");
        let base = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [],
            "policy": {
                "facts": {
                    "ledger_position": 0,
                    "fact_snapshot_id": "first",
                    "facts": [],
                    "outcomes": [],
                    "tasks": [],
                    "instances": []
                },
                "resources": {
                    "pools": [],
                    "hosts": [{
                        "host_id": "local",
                        "cpu_available_milli": 1000,
                        "gpu_available_milli": 1000,
                        "io_available_milli": 1000
                    }]
                }
            }
        });
        let purposes = [
            actingcommand_contract::InstallConfigPurpose::Running,
            actingcommand_contract::InstallConfigPurpose::CandidateCheck,
        ];
        fs::write(
            &path,
            serde_json::to_vec(&base).expect("configuration JSON"),
        )
        .expect("write the configuration");
        for purpose in purposes {
            assert!(
                load_for(&path, purpose).is_ok(),
                "{purpose:?}: the policy section without policy.monitor loads"
            );
        }
        for monitor in [
            json!({}),
            json!({"io_timeout_ms": 15_000}),
            json!({
                "io_timeout_ms": 15_000,
                "retry_limit": 5,
                "retry_backoff_ms": 1_000,
                "retry_backoff_max_ms": 30_000
            }),
        ] {
            let mut named = base.clone();
            named["policy"]["monitor"] = monitor.clone();
            fs::write(
                &path,
                serde_json::to_vec(&named).expect("configuration JSON"),
            )
            .expect("write the configuration");
            for purpose in purposes {
                assert_eq!(
                    load_for(&path, purpose).err(),
                    Some(SharedCode::ConfigDecodeFailed.code()),
                    "{purpose:?}: policy.monitor {monitor}"
                );
            }
        }
        for key in [
            "policy.monitor.io_timeout_ms",
            "policy.monitor.retry_limit",
            "policy.monitor.retry_backoff_ms",
            "policy.monitor.retry_backoff_max_ms",
        ] {
            assert!(
                actingcommand_runtime_config::find_row(key).is_none(),
                "{key} has no key table row"
            );
        }
    }

    #[test]
    fn automatic_touch_fallback_is_rejected_at_the_process_boundary() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "node.a",
                "instance_id": id.transport(),
                "application_id": "neutral.application",
                "adb_path": "adb",
                "touch_backend": "auto",
                "capture_backend": "adb"
            }]
        });
        let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
        assert_eq!(
            config.assemble().err().map(Code::as_str),
            Some("touch_backend_must_be_explicit")
        );
    }

    #[test]
    fn automatic_capture_fallback_is_rejected_at_the_process_boundary() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "node.a",
                "instance_id": id.transport(),
                "application_id": "neutral.application",
                "adb_path": "adb",
                "touch_backend": "maatouch",
                "capture_backend": "auto"
            }]
        });
        let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
        assert_eq!(
            config.assemble().err().map(Code::as_str),
            Some("capture_backend_must_be_explicit")
        );
    }

    /// #402 SCRCPY-EMU (adapted and renamed from #398 R1 RD-3i-T5, which refused it as
    /// `device_config_invalid`): `capture_backend: scrcpy` on an emulator instance (no `device`
    /// member) assembles, as an explicit choice. The owner's direction is to try scrcpy on an
    /// emulator first, so the device layer's kind rule admits it there.
    #[test]
    fn scrcpy_capture_on_an_emulator_instance_assembles() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "node.a",
                "instance_id": id.transport(),
                "application_id": "neutral.application",
                "adb_path": "adb",
                "touch_backend": "maatouch",
                "capture_backend": "scrcpy"
            }]
        });
        let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
        let assembly = config
            .assemble()
            .unwrap_or_else(|code| panic!("scrcpy capture on an emulator assembles: {code:?}"));
        assert_eq!(
            assembly.provider.mode_for_alias("node.a"),
            Some(ScheduledExecutionMode::DeviceRegistry)
        );
    }

    /// #402 SCRCPY-EMU: emulator entries that name `capture_backend: scrcpy`, each beside a touch
    /// backend an emulator keeps with a capture other than Nemu's (`maatouch`, `minitouch`,
    /// `adb_shell_input`; Nemu touch pairs only with Nemu capture), pass check-config: exit status
    /// 0, each entry reported with its explicit endpoint. Nothing runs adb.
    #[test]
    fn scrcpy_capture_on_an_emulator_beside_its_touch_backend_passes_check_config() {
        let root = TempDir::new().expect("tempdir");
        let issuer = IdentifierIssuer::new().expect("issuer");
        // One emulator per touch backend, each on its own port (two entries outside one device
        // group may not name one device).
        let emulators = [
            ("maatouch", 16384_u16),
            ("minitouch", 16416),
            ("adb_shell_input", 16448),
        ];
        let mut instances = Vec::new();
        for (touch, port) in emulators {
            let id = issuer.mint_instance_id().expect("instance id");
            instances.push(json!({
                "alias": format!("neutral.emulator.{touch}"),
                "instance_id": id.transport(),
                "application_id": "neutral.application",
                "adb_path": root.path().join("missing-adb.exe"),
                "connect": false, "host": "127.0.0.1", "port": port,
                "touch_backend": touch,
                "capture_backend": "scrcpy"
            }));
        }
        let path = root.path().join("actingd.config.json");
        fs::write(
            &path,
            serde_json::to_vec(&json!({
                "schema_version": CONFIG_SCHEMA_VERSION,
                "state_root": root.path().join("state"),
                "bind_host": "127.0.0.1",
                "bind_port": 0,
                "secret_fingerprint_salt": "0123456789abcdef",
                "instances": instances
            }))
            .expect("the configuration JSON"),
        )
        .expect("write the configuration");
        let reported = crate::check_config::run(vec![
            OsString::from("check-config"),
            OsString::from("--config"),
            path.into_os_string(),
        ])
        .unwrap_or_else(|error| panic!("check-config passes: {}", error.outcome()));
        assert_eq!(
            reported.outcome.category().exit_code(),
            0,
            "{}",
            reported.outcome
        );
        let report = reported.data.get("report").expect("the report");
        let entries = report["instances"].as_array().expect("the instances");
        assert_eq!(entries.len(), emulators.len(), "{report}");
        for (touch, _) in emulators {
            let alias = format!("neutral.emulator.{touch}");
            let entry = entries
                .iter()
                .find(|entry| entry["alias"] == json!(alias))
                .unwrap_or_else(|| panic!("{alias} is reported: {report}"));
            assert_eq!(entry["binding"], json!("explicit"), "{report}");
        }
    }

    #[test]
    fn fixture_backend_is_device_free_and_has_a_bounded_input_budget() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let fixture = |max_inputs| {
            json!({
                "schema_version": CONFIG_SCHEMA_VERSION,
                "state_root": "state",
                "bind_host": "127.0.0.1",
                "secret_fingerprint_salt": "0123456789abcdef",
                "instances": [{
                    "alias": "neutral.fixture",
                    "instance_id": id.transport(),
                    "fixture_backend": {
                        "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
                        "max_inputs": max_inputs
                    }
                }]
            })
        };

        let config = serde_json::from_value::<ActingdConfigFile>(fixture(MAX_FIXTURE_INPUTS))
            .expect("typed fixture config");
        let assembly = config.assemble().expect("bounded fixture assembly");
        assert_eq!(
            assembly.provider.mode_for_alias("neutral.fixture"),
            Some(ScheduledExecutionMode::FixtureSimulation)
        );
        assert!(
            assembly
                .provider
                .into_registry()
                .expect("configured registry")
                .vision_provider()
                .is_none()
        );

        let config = serde_json::from_value::<ActingdConfigFile>(fixture(MAX_FIXTURE_INPUTS + 1))
            .expect("typed fixture config");
        assert_eq!(
            config.assemble().err().map(Code::as_str),
            Some("fixture_backend_invalid")
        );
    }

    #[test]
    fn configured_vision_provider_failure_is_recorded_before_runtime_ready() {
        use actingcommand_contract::{EventPayload, EventType, ProviderStartupObservation};
        use actingcommand_ledger::{GlobalLedger, GlobalLedgerEvidenceConfig};
        use actingcommand_ledger_forensics::{
            ForensicEventFilter, ForensicEventsRequest, ForensicOutput, ForensicReport,
            ForensicRequest,
        };
        use actingcommand_runtime_host::RuntimeHost;

        let root = TempDir::new().expect("tempdir");
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        // Workflow #360: a vision root without ONNX Runtime, and one whose models folder is
        // empty. Nothing is loaded at startup, so the library is an empty placeholder.
        let model = root
            .path()
            .join("no-runtime")
            .join("models")
            .join("neutral.model");
        fs::create_dir_all(&model).expect("model folder fixture");
        fs::write(model.join("rec.onnx"), b"model").expect("recognizer fixture");
        fs::write(model.join("keys.txt"), b"a").expect("dictionary fixture");
        fs::create_dir_all(root.path().join("no-models").join("models")).expect("models fixture");
        fs::create_dir_all(root.path().join("no-models").join("ort")).expect("runtime fixture");
        fs::write(
            root.path()
                .join("no-models")
                .join("ort")
                .join("onnxruntime.dll"),
            b"",
        )
        .expect("runtime placeholder");
        // Ledger revision 3 (acceptance CA-M1): a `models` entry that is a file, so listing it
        // fails with an OS error.
        fs::create_dir_all(root.path().join("models-file")).expect("vision root fixture");
        fs::write(root.path().join("models-file").join("models"), b"").expect("models file");
        let vision = |root: &str| json!({"execution_provider": "cpu", "root": root});
        // Each refusal with the `io_op` of the `foreign_os_error` link it carries, if any.
        for (index, vision, expected, os_link) in [
            (
                0,
                Some(vision("missing-root")),
                Some("vision_root_unavailable"),
                Some("canonicalize"),
            ),
            (
                1,
                Some(vision("no-runtime")),
                Some("vision_runtime_unavailable"),
                None,
            ),
            (
                2,
                Some(vision("no-models")),
                Some("vision_models_empty"),
                None,
            ),
            (
                4,
                Some(vision("models-file")),
                Some("vision_root_unavailable"),
                Some("read_dir"),
            ),
            (3, None, None, None),
        ] {
            let state_root = root.path().join(format!("state-{index}"));
            let mut config = serde_json::from_value::<ActingdConfigFile>(json!({
                "schema_version": CONFIG_SCHEMA_VERSION,
                "state_root": state_root,
                "bind_host": "127.0.0.1",
                "secret_fingerprint_salt": "0123456789abcdef",
                "vision": vision,
                "instances": [{
                    "alias": "neutral.fixture",
                    "instance_id": id.transport(),
                    "fixture_backend": {
                        "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
                        "max_inputs": 0
                    }
                }]
            }))
            .expect("typed config");
            config.source_root = root.path().to_path_buf();
            let assembly = config
                .assemble()
                .expect("configuration does not assemble a provider");
            assert!(!state_root.join("ledger").exists());
            let started = RuntimeHost::start_with_provider(assembly.host, |startup| {
                assembly.provider.assemble_provider(startup)
            });
            match (started, expected) {
                (Err(error), Some(expected)) => assert_eq!(error.code(), expected),
                (Ok(host), None) => host.close().expect("close host"),
                (Ok(host), Some(_)) => {
                    host.close().expect("close unexpected host");
                    panic!("provider failure must prevent ready");
                }
                (Err(error), None) => panic!("fixture startup failed: {error}"),
            }
            assert!(
                !state_root
                    .join(actingcommand_contract::RUNTIME_INFO_FILE)
                    .exists()
            );
            let snapshot =
                GlobalLedger::open_evidence(GlobalLedgerEvidenceConfig::new(&state_root), |_| None)
                    .expect("startup ledger remains readable");
            let observations = snapshot
                .events()
                .iter()
                .filter_map(|event| {
                    if let EventPayload::Provider(payload) = event.payload() {
                        Some((event, &payload.record))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>();
            assert!(!observations.is_empty());
            let provider_terminal = observations.last().expect("provider terminal");
            if expected.is_some() {
                let ProviderStartupObservation::Failed { failure, .. } =
                    &provider_terminal.1.observation
                else {
                    panic!("native failure missing")
                };
                assert!(!failure.module.is_empty());
                // Ledger revision 3: the native failure is the refusal's outcome; the OS text
                // of an unavailable root is its foreign link, never public.
                assert_eq!(Some(failure.outcome.code().as_str()), expected);
                // The OS error behind a refusal is its `caused_by` link, as `foreign_os_error`
                // with the failed I/O verb.
                let os_links = failure
                    .outcome
                    .causes()
                    .iter()
                    .filter(|link| link.outcome().code().as_str() == "foreign_os_error")
                    .map(|link| {
                        link.outcome()
                            .value("io_op")
                            .and_then(serde_json::Value::as_str)
                    })
                    .collect::<Vec<_>>();
                assert_eq!(os_links, os_link.map(Some).into_iter().collect::<Vec<_>>());
                let public =
                    serde_json::to_string(&provider_terminal.0.payload().public_projection())
                        .expect("public projection");
                for link in failure.outcome.causes() {
                    if let Some(text) = link
                        .outcome()
                        .value("raw_text")
                        .and_then(serde_json::Value::as_str)
                    {
                        assert!(!public.contains(text));
                    }
                }
                assert!(!snapshot.events().iter().any(|event| matches!(
                    event.event_type(),
                    EventType::RuntimeStarted | EventType::RuntimeTakeover
                )));
            } else {
                assert_eq!(
                    provider_terminal.1.observation,
                    ProviderStartupObservation::NotConfigured
                );
                let started = snapshot
                    .events()
                    .iter()
                    .find(|event| event.event_type() == EventType::RuntimeStarted)
                    .expect("daemon start");
                assert!(provider_terminal.0.sequence() < started.sequence());
            }
            let through = snapshot.latest_sequence();
            let request = ForensicEventsRequest::new(
                ForensicEventFilter::new(Some("provider".into()), None, None, None)
                    .expect("provider filter"),
                0,
                Some(through),
                2,
            )
            .expect("bounded page");
            let ForensicOutput::Machine(ForensicReport::Events(page)) =
                actingcommand_ledger_forensics::run(ForensicRequest::events(&state_root, request))
                    .expect("B read-only startup page")
            else {
                panic!("event page")
            };
            assert_eq!(page.through_sequence, through);
            assert_eq!(
                page.events,
                observations
                    .iter()
                    .take(2)
                    .map(|(event, _)| (*event).clone())
                    .collect::<Vec<_>>()
            );
            assert_eq!(page.next_after_sequence.is_some(), observations.len() > 2);
        }
    }
    #[test]
    fn fixture_backend_rejects_device_fields() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "neutral.fixture",
                "instance_id": id.transport(),
                "adb_path": "must-not-open",
                "fixture_backend": {
                    "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
                    "max_inputs": 0
                }
            }]
        });
        let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
        assert_eq!(
            config.assemble().err().map(Code::as_str),
            Some("fixture_device_fields_forbidden")
        );
    }

    #[test]
    fn mixed_registry_keeps_device_and_fixture_modes_explicit_per_instance() {
        let issuer = IdentifierIssuer::new().expect("issuer");
        let device_id = issuer.mint_instance_id().expect("device instance id");
        let fixture_id = issuer.mint_instance_id().expect("fixture instance id");
        let value = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [
                {
                    "alias": "neutral.device",
                    "instance_id": device_id.transport(),
                    "application_id": "neutral.application",
                    "adb_path": "must-not-open",
                    "touch_backend": "adb",
                    "capture_backend": "adb"
                },
                {
                    "alias": "neutral.fixture",
                    "instance_id": fixture_id.transport(),
                    "fixture_backend": {
                        "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
                        "max_inputs": 0
                    }
                }
            ]
        });
        let config =
            serde_json::from_value::<ActingdConfigFile>(value.clone()).expect("typed config");
        let assembly = config.assemble().expect("mixed registry assembly");
        assert_eq!(
            assembly.provider.mode_for_alias("neutral.device"),
            Some(ScheduledExecutionMode::DeviceRegistry)
        );
        assert_eq!(
            assembly.provider.mode_for_alias("neutral.fixture"),
            Some(ScheduledExecutionMode::FixtureSimulation)
        );
        let registry = assembly
            .provider
            .into_registry()
            .expect("configured registry");
        assert_eq!(registry.instance_aliases().len(), 2);
        for alias in [
            "Neutral.Device".to_owned(),
            " Device Ω ".to_owned(),
            "é".repeat(128),
            " ".to_owned(),
        ] {
            let mut changed = value.clone();
            changed["instances"][0]["alias"] = json!(alias);
            changed["instances"][1]["alias"] = json!(" Fixture Ω ");
            let assembly = serde_json::from_value::<ActingdConfigFile>(changed)
                .expect("alias config")
                .assemble()
                .expect("registered aliases");
            assert_eq!(
                assembly.provider.mode_for_alias(&alias),
                Some(ScheduledExecutionMode::DeviceRegistry)
            );
            assert_eq!(
                assembly.provider.mode_for_alias(" Fixture Ω "),
                Some(ScheduledExecutionMode::FixtureSimulation)
            );
            assert!(
                assembly
                    .provider
                    .mode_for_alias("unknown.instance")
                    .is_none()
            );
            let registry = assembly
                .provider
                .into_registry()
                .expect("configured registry");
            assert_eq!(
                registry.resolve(&alias).unwrap().instance_id(),
                *device_id.transport()
            );
            assert!(registry.resolve(" fixture Ω ").is_none());
        }
    }

    // Workflow #513 A3 (`actingd-config` revision 46): the section `agent_dispatcher` is retired
    // with the agent dispatcher, with no compatibility path. A configuration that still names it,
    // empty, with one key or with its three keys at values it once accepted, is refused as an
    // unknown member when it is loaded, by a start and by check-config alike; the same
    // configuration without it loads, and the key table has no row for any of its keys.
    #[test]
    fn a3_a_configuration_naming_agent_dispatcher_is_refused_as_unknown() {
        let root = TempDir::new().expect("tempdir");
        let path = root.path().join("actingd.config.json");
        let base = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": []
        });
        let purposes = [
            actingcommand_contract::InstallConfigPurpose::Running,
            actingcommand_contract::InstallConfigPurpose::CandidateCheck,
        ];
        fs::write(
            &path,
            serde_json::to_vec(&base).expect("configuration JSON"),
        )
        .expect("write the configuration");
        for purpose in purposes {
            assert!(
                load_for(&path, purpose).is_ok(),
                "{purpose:?}: the configuration without agent_dispatcher loads"
            );
        }
        for section in [
            json!({}),
            json!({"max_attempts": 2}),
            json!({
                "max_attempts": 2,
                "max_session_ms": 60_000,
                "max_projection_events": 8
            }),
        ] {
            let mut named = base.clone();
            named["agent_dispatcher"] = section.clone();
            fs::write(
                &path,
                serde_json::to_vec(&named).expect("configuration JSON"),
            )
            .expect("write the configuration");
            for purpose in purposes {
                assert_eq!(
                    load_for(&path, purpose).err(),
                    Some(SharedCode::ConfigDecodeFailed.code()),
                    "{purpose:?}: agent_dispatcher {section}"
                );
            }
        }
        for key in [
            "agent_dispatcher.max_attempts",
            "agent_dispatcher.max_session_ms",
            "agent_dispatcher.max_projection_events",
        ] {
            assert!(
                actingcommand_runtime_config::find_row(key).is_none(),
                "{key} has no key table row"
            );
        }
    }

    /// Workflow #385 P-c, Tc-1 at start (PERF §10.3; P-c row: `with_performance_control` takes
    /// the configuration): the host's controller takes `performance.pacing.clock_jump_ms` and
    /// `.heavy_dispatch_limit.*` in effect, the model's defaults (30 000 ms, 2, 1) when the file
    /// names none, the file's values otherwise; each row says where its value came from.
    #[test]
    fn tc_1_the_controller_takes_the_performance_section_s_clock_jump_and_dispatch_limits() {
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let base = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "neutral.fixture", "instance_id": id.transport(),
                "fixture_backend": {
                    "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}], "max_inputs": 1
                }
            }]
        });
        let mut named = base.clone();
        named["performance"] = json!({
            "pacing": {
                "clock_jump_ms": 45_000,
                "heavy_dispatch_limit": {"normal": 3, "paused": 2}
            }
        });
        for (value, clock_jump_ms, normal, paused, source) in [
            (base, 30_000, 2, 1, ConfigParameterSource::Default),
            (named, 45_000, 3, 2, ConfigParameterSource::Explicit),
        ] {
            let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
            let assembly = config.assemble().expect("runtime assembly");
            let control = assembly.host.performance_control();
            assert_eq!(
                control.clock_jump_threshold(),
                Duration::from_millis(clock_jump_ms)
            );
            assert_eq!(control.normal_heavy_dispatch_limit(), normal);
            assert_eq!(control.pressured_heavy_dispatch_limit(), paused);
            for (key, reported) in [
                (pacing::CLOCK_JUMP_MS, FactScalar::DurationMs(clock_jump_ms)),
                (
                    pacing::HEAVY_DISPATCH_LIMIT_NORMAL,
                    FactScalar::Integer(i64::from(normal)),
                ),
                (
                    pacing::HEAVY_DISPATCH_LIMIT_PAUSED,
                    FactScalar::Integer(i64::from(paused)),
                ),
            ] {
                let parameter = assembly
                    .manifest
                    .parameters
                    .iter()
                    .find(|parameter| parameter.key == key)
                    .unwrap_or_else(|| panic!("no parameter {key}"));
                assert_eq!(parameter.value, reported, "{key}");
                assert_eq!(parameter.source, source, "{key}");
            }
        }
    }

    // Workflow #385 PM-CFG (wave-17 ruling 10; PERF §10.1; register §5 "Read by P-m"): the
    // assembly hands the monitor, its sampler and the controller every key of the monitor's row
    // in effect: §10.1's defaults when the file names none, which are the constants the monitor
    // and the controller ran with before, and the file's values when it names them. A value of
    // the row that breaks one of its rules refuses the assembly as perf_config_invalid naming
    // the key.
    #[test]
    fn pmcfg_the_monitor_and_the_controller_take_every_key_of_the_monitor_row() {
        use actingcommand_runtime_config::ConfigCode;
        use actingcommand_runtime_config::performance::monitor::{
            GpuAggregate, MonitorSettings, PressureSeverity, PressureThresholds,
        };
        let id = IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id");
        let base = json!({
            "schema_version": CONFIG_SCHEMA_VERSION,
            "state_root": "state",
            "bind_host": "127.0.0.1",
            "secret_fingerprint_salt": "0123456789abcdef",
            "instances": [{
                "alias": "neutral.fixture", "instance_id": id.transport(),
                "fixture_backend": {
                    "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}], "max_inputs": 1
                }
            }]
        });
        let mut named = base.clone();
        named["performance"] = json!({
            "monitor": {
                "sample_interval_ms": 3_000, "context_window_ms": 45_000,
                "summary_interval_ms": 90_000, "max_pipeline_samples": 2_048,
                "process_coverage_min_bp": 9_800, "max_system_samples": 32,
                "max_consecutive_failures": 5, "control_freshness_multiplier": 3,
                "stutter_frame_gap_ms": 800
            },
            "load": {"heavy_threshold_milli": 1_200},
            "pressure_start_samples": 4,
            "pressure_end_samples": 5,
            "pressure": {
                "thresholds": {"cpu": [7_500, 6_000], "ram": [8_000, 7_000],
                               "gpu": [8_000, 6_500], "disk_queue_milli": [2_500, 1_500],
                               "disk_latency_us": [30_000, 20_000],
                               "process_cpu_bp": 3_000, "process_io_bps": 33_554_432},
                "severity": {"critical_bp": 9_400, "elevated_bp": 8_800,
                             "third_party_critical": [4, 9_000],
                             "third_party_elevated": [3, 7_000]},
                "gpu_aggregate": "sum"
            }
        });
        // §10.1's defaults.
        let defaults = MonitorSettings {
            sample_interval_ms: 2_000,
            context_window_ms: 30_000,
            summary_interval_ms: 60_000,
            max_pipeline_samples: 4_096,
            process_coverage_min_bp: 9_900,
            max_system_samples: 64,
            max_consecutive_failures: 3,
            control_freshness_multiplier: 2,
            stutter_frame_gap_ms: 1_000,
            heavy_threshold_milli: 1_500,
            pressure_start_samples: 3,
            pressure_end_samples: 3,
            thresholds: PressureThresholds {
                cpu_bp: (8_500, 7_000),
                ram_bp: (9_000, 8_000),
                gpu_bp: (9_000, 7_500),
                disk_queue_milli: (4_000, 2_000),
                disk_latency_us: (50_000, 25_000),
                process_cpu_bp: 4_000,
                process_io_bps: 67_108_864,
            },
            severity: PressureSeverity {
                critical_bp: 9_700,
                elevated_bp: 9_200,
                third_party_critical: (3, 8_000),
                third_party_elevated: (2, 6_000),
            },
            gpu_aggregate: GpuAggregate::MaxEngineType,
        };
        // The values the file names.
        let configured = MonitorSettings {
            sample_interval_ms: 3_000,
            context_window_ms: 45_000,
            summary_interval_ms: 90_000,
            max_pipeline_samples: 2_048,
            process_coverage_min_bp: 9_800,
            max_system_samples: 32,
            max_consecutive_failures: 5,
            control_freshness_multiplier: 3,
            stutter_frame_gap_ms: 800,
            heavy_threshold_milli: 1_200,
            pressure_start_samples: 4,
            pressure_end_samples: 5,
            thresholds: PressureThresholds {
                cpu_bp: (7_500, 6_000),
                ram_bp: (8_000, 7_000),
                gpu_bp: (8_000, 6_500),
                disk_queue_milli: (2_500, 1_500),
                disk_latency_us: (30_000, 20_000),
                process_cpu_bp: 3_000,
                process_io_bps: 33_554_432,
            },
            severity: PressureSeverity {
                critical_bp: 9_400,
                elevated_bp: 8_800,
                third_party_critical: (4, 9_000),
                third_party_elevated: (3, 7_000),
            },
            gpu_aggregate: GpuAggregate::Sum,
        };
        for (value, expected) in [(base.clone(), defaults), (named, configured)] {
            let config = serde_json::from_value::<ActingdConfigFile>(value).expect("typed config");
            let assembly = config.assemble().expect("runtime assembly");
            assert_eq!(
                assembly.host.performance_monitor(),
                Some(&PerformanceMonitorConfig::default().with_settings(&expected))
            );
            assert_eq!(
                assembly.host.performance_control().heavy_threshold_milli(),
                expected.heavy_threshold_milli
            );
        }
        // The defaults are the constants the monitor and the controller ran with before.
        assert_eq!(
            PerformanceMonitorConfig::default().with_settings(&defaults),
            PerformanceMonitorConfig::default()
        );
        assert_eq!(
            PerformanceControlConfig::default().heavy_threshold_milli(),
            defaults.heavy_threshold_milli
        );

        // A context window shorter than the sampling period.
        let mut broken = base;
        broken["performance"] = json!({"monitor": {"context_window_ms": 1_500}});
        let config = serde_json::from_value::<ActingdConfigFile>(broken).expect("typed config");
        let Err((code, refusal)) = config.assemble_or_refusal() else {
            panic!("the assembly is refused");
        };
        assert_eq!(code, ConfigCode::PerfConfigInvalid.code());
        assert!(refusal.is(code));
        assert_eq!(
            refusal.value("config_key"),
            Some(&json!("performance.monitor.context_window_ms"))
        );
    }
}
