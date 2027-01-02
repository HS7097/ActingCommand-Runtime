// SPDX-License-Identifier: AGPL-3.0-only

//! The defaults file `distribution/windows/actingd.defaults.json` (Workflow #387 model v1.2
//! §5.2): the lowest layer of every key whose `default` is `file`, compiled into the program and
//! shipped beside the example configuration. It is parsed by its own structure, with no
//! top-level required member; a member without parsing code is refused. Each section adds its
//! own member here (D1b ships the mechanism; D1c adds `recovery_ladder` and `host_claims`;
//! Workflow #385 P-c adds `performance`; Workflow #386 SR-1 adds `scheduling`; Workflow #383
//! AO-1 adds `ledger_observer`; Workflow #398 RD-2 adds `device_link`; Workflow #398 RD-5b adds
//! `device_state`; Workflow #390 DISC-1 adds `startup_discovery`; Workflow #406 T12 adds
//! `touch`; #411 A50 adds `emulator_control`; #411 A66 adds `watchdog`; PERF-B1 adds
//! `execution`; IDLE-1 adds `idle`; ROUT-L RL-1b adds `standard_packs`, the scheduler
//! workbench's two keys; Workflow #392 DA-4b-D adds `display_safe_area`; #422 LN-7c Q adds
//! `frame_retention_evidence_max_age_days`; Workflow #421 INST-1 adds `install`; RB-2 adds
//! `host`; STORE-FG-2 adds `store_foreground`; Workflow #407 PF-1 adds `artifact_store`;
//! Workflow #511 HOSTDESK-2 adds `emulator_host`; the console's live view, S2, adds `live_view`;
//! the adb gate, S0, adds `adb_gate`; #285 S12 adds `storage`).

use crate::adb_gate::AdbGateFile;
use crate::artifact_store::ArtifactStoreFile;
use crate::device_link::DeviceLinkFile;
use crate::device_state::DeviceStateFile;
use crate::display_safe_area::DisplaySafeAreaFile;
use crate::emulator_control::EmulatorControlFile;
use crate::emulator_host::EmulatorHostFile;
use crate::execution::ExecutionFile;
use crate::host::HostFile;
use crate::host_claims::HostClaimsFile;
use crate::idle::IdleFile;
use crate::install::InstallFile;
use crate::ledger_observer::LedgerObserverFile;
use crate::live_view::LiveViewFile;
use crate::performance::PerformanceFile;
use crate::recovery_ladder::RecoveryLadderFile;
use crate::resolve::member;
use crate::scheduling::SchedulingFile;
use crate::standard_packs::StandardPacksDefaultsFile;
use crate::startup_discovery::StartupDiscoveryFile;
use crate::storage::StorageFile;
use crate::store_foreground::StoreForegroundFile;
use crate::table::find_row;
use crate::touch::TouchFile;
use crate::value::parse_value;
use crate::watchdog::WatchdogFile;
use actingcommand_contract::FactScalar;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

/// The defaults file the program embeds; the build ships the same bytes.
pub const SHIPPED_DEFAULTS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../distribution/windows/actingd.defaults.json"
));

/// The defaults file's sections, each as strict as in the configuration file.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefaultsFile {
    #[serde(default)]
    pub recovery_ladder: Option<RecoveryLadderFile>,
    #[serde(default)]
    pub host_claims: Option<HostClaimsFile>,
    #[serde(default)]
    pub performance: Option<PerformanceFile>,
    #[serde(default)]
    pub scheduling: Option<SchedulingFile>,
    #[serde(default)]
    pub ledger_observer: Option<LedgerObserverFile>,
    /// Workflow #389 U-2: the two Lab options, `false` (not installed).
    #[serde(default)]
    pub lab_module_authoring: Option<bool>,
    #[serde(default)]
    pub lab_module_debugging: Option<bool>,
    #[serde(default)]
    pub device_link: Option<DeviceLinkFile>,
    #[serde(default)]
    pub device_state: Option<DeviceStateFile>,
    #[serde(default)]
    pub startup_discovery: Option<StartupDiscoveryFile>,
    #[serde(default)]
    pub touch: Option<TouchFile>,
    /// #411 A50.
    #[serde(default)]
    pub emulator_control: Option<EmulatorControlFile>,
    /// Workflow #511 HOSTDESK-2: `foreground`, the background desktop's name and 5 s; HOSTDESK-3:
    /// 10 minutes between placement attempts and 15 s for one.
    #[serde(default)]
    pub emulator_host: Option<EmulatorHostFile>,
    /// #411 A66.
    #[serde(default)]
    pub watchdog: Option<WatchdogFile>,
    /// PERF-B1 (Workflow #407 B1).
    #[serde(default)]
    pub execution: Option<ExecutionFile>,
    /// IDLE-1.
    #[serde(default)]
    pub idle: Option<IdleFile>,
    /// ROUT-L RL-1b: `check_interval_ms` and `cached_generations` (no root).
    #[serde(default)]
    pub standard_packs: Option<StandardPacksDefaultsFile>,
    /// Workflow #392 DA-4b-D.
    #[serde(default)]
    pub display_safe_area: Option<DisplaySafeAreaFile>,
    /// #422 LN-7c Q: the evidence-frame rule's age, 15 days.
    #[serde(default)]
    pub frame_retention_evidence_max_age_days: Option<Value>,
    /// Workflow #421 INST-1.
    #[serde(default)]
    pub install: Option<InstallFile>,
    /// RB-2: both priorities `normal`.
    #[serde(default)]
    pub host: Option<HostFile>,
    /// STORE-FG-2: no store allowed (`[]`).
    #[serde(default)]
    pub store_foreground: Option<StoreForegroundFile>,
    /// The console's live view, S2: two views, 2560 pixels for the original tier, and the frames a
    /// second each performance level allows; S6: a stream managed for the views for no application
    /// (`[]`), its rates, its next try and its linger; since 0.12.206: what a window that takes the
    /// device over goes by, two minutes, five of refreshes alone, and pictures of three seconds, an
    /// iPhone's of ten; and on the live video itself five minutes of presence alone, three seconds
    /// behind the device at most, three seconds of frames kept, a picture 0.4 seconds after a press
    /// and a window kept five seconds longer than its gesture.
    #[serde(default)]
    pub live_view: Option<LiveViewFile>,
    /// Workflow #407 PF-1: a capacity decision per 1 MiB of a stream.
    #[serde(default)]
    pub artifact_store: Option<ArtifactStoreFile>,
    /// #285 S12: a reading every half hour, a warning below 32 GiB and below thirty days, said
    /// again once a day; since 0.12.206: ledger holds taken 4 096 records wider at each end, 256 of them
    /// at most.
    #[serde(default)]
    pub storage: Option<StorageFile>,
    /// Since 0.12.195: adb's own server port, 5037; since 0.12.197: a gate before another port refuses
    /// who does not pass (`enforce`), and nobody is on its list (`[]`).
    #[serde(default)]
    pub adb_gate: Option<AdbGateFile>,
}

/// A defaults file that is not a JSON object of known sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultsInvalid;

impl DefaultsFile {
    /// Parses a defaults file: its sections, and the JSON the file layer reads defaults from.
    pub fn parse(text: &str) -> Result<(Self, Value), DefaultsInvalid> {
        let value = serde_json::from_str::<Value>(text).map_err(|_| DefaultsInvalid)?;
        if !value.is_object() {
            return Err(DefaultsInvalid);
        }
        let sections = Self::deserialize(&value).map_err(|_| DefaultsInvalid)?;
        Ok((sections, value))
    }

    /// The embedded defaults file, parsed.
    pub fn shipped() -> Result<(Self, Value), DefaultsInvalid> {
        Self::parse(SHIPPED_DEFAULTS)
    }
}

/// The embedded defaults file as JSON, parsed once; `None` when it does not parse (a start
/// then refuses it, `DefaultsFile::shipped`).
pub(crate) fn shipped_json() -> Option<&'static Value> {
    static PARSED: OnceLock<Option<Value>> = OnceLock::new();
    PARSED
        .get_or_init(|| DefaultsFile::shipped().ok().map(|(_, value)| value))
        .as_ref()
}

/// The defaults file's value of `key`, as the key table reads it: the lowest layer of a key
/// whose `default` is the file, for a configuration in effect that does not carry the key (a
/// host started without actingd's manifest).
pub(crate) fn shipped_scalar(key: &str) -> Option<FactScalar> {
    let (row, _) = find_row(key)?;
    let value = member(shipped_json()?, key)?;
    parse_value(row, key, value).ok()
}

/// `sha256:<hex>` of `bytes`: how `config.selection` names the configuration and defaults files.
pub fn sha256_text(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

/// The digest of the embedded defaults file (§5.2, §5.7).
pub fn shipped_defaults_sha256() -> String {
    sha256_text(SHIPPED_DEFAULTS.as_bytes())
}
