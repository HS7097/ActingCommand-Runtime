// SPDX-License-Identifier: AGPL-3.0-only

//! The configuration in effect (Workflow #387 model v1.2 §5.6-§5.9): the file layer actingd
//! assembled (the configuration manifest) with the instruction layer over it. An instruction
//! changes only a settable key, takes effect at once and is kept as one `host.config_overrides`
//! row; a start restores the rows by the "later change wins" rule of §12 question 3.
//!
//! Workflow #429 R-1 (A.6 rule 4, since 0.12.31): a key whose default is none (`DefaultSource::
//! None`) is a key of the configuration whether or not the file writes it, once its instance (a
//! per-instance key) or its section (an exact key) is: an instruction may set it over no base,
//! recorded as `base_source` `default` with `base_json` `null`. Such a setting holds no file
//! value and lives only while an instruction value is set; a start keeps that value while the
//! file still does not write the key, and voids it (`config_override_superseded`) once it does.

use crate::action_gap::{self, ActionGapConfig};
use crate::agent_wake::AgentWakeConfig;
use crate::codes::{ConfigCode, ConfigValueProblem};
use crate::defaults::shipped_scalar;
use crate::device_group::{self, DeviceAction};
use crate::device_link::DeviceLinkConfig;
use crate::device_state::DeviceStateConfig;
use crate::display_safe_area::DisplaySafeAreaConfig;
use crate::execution::{CaptureCadenceConfig, LoadingModeConfig};
use crate::external_runners::{self, ExternalRunners};
use crate::host::HostProcessConfig;
use crate::idle::IdleConfig;
use crate::instance::BackendKindRules;
use crate::ledger_observer::LedgerObserverConfig;
use crate::live_view::LiveViewConfig;
use crate::recovery_ladder::LadderConfig;
use crate::scheduling::{
    BlackoutConfig, BlackoutEntry, ExpectedRuntimeConfig, FactRefreshConfig, InstancePoolLineSet,
    PackAdmissionConfig, RandomDelay, RemedyConfig, SchedulingConfig, TaskHeldConfig,
};
use crate::startup_discovery::StartupDiscoveryConfig;
use crate::storage::{StorageConfig, StorageLedgerHolds};
use crate::store_foreground::StoreForegroundConfig;
use crate::table::{
    DefaultSource, INSTANCE_SECTION, KeyName, KeyRange, KeyRow, find_row, instance_key, rows,
};
use crate::touch::TouchConfig;
use crate::value::{canonical_json, parse_value, scalar_json};
use crate::{
    adb_gate, agent_wake, capacity_thresholds, device_link, device_state, display_safe_area,
    emulator_control, emulator_host, execution, host, host_claims, idle, instance, ledger_observer,
    live_view, performance, recovery_ladder, scheduling, startup_discovery, store_foreground,
    touch,
};
use actingcommand_contract::outcome::{BlackoutSource, Outcome};
use actingcommand_contract::{
    CONFIG_TOP_LEVEL_SECTION, CapacityThresholds, ConfigParameter, ConfigParameterSource,
    ConfigSettingChange, ConfigSubsystem, ConfiguredSetting, FactScalar, InstanceDeviceKind,
    RecoveryRung, RuntimeConfigManifest, config_parameter_fact_section, config_parameter_section,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

/// The `host.config_overrides` row field naming the overridden key.
pub const OVERRIDE_CONFIG_KEY: &str = "config_key";
/// The row field holding the instruction value, canonical JSON text.
pub const OVERRIDE_VALUE_JSON: &str = "value_json";
/// The row field holding the file-layer value the instruction overrode, canonical JSON text.
pub const OVERRIDE_BASE_JSON: &str = "base_json";
/// The row field naming where that overridden value came from: `explicit` or `default`.
pub const OVERRIDE_BASE_SOURCE: &str = "base_source";
/// The row field holding when the instruction was set.
pub const OVERRIDE_SET_UNIX_MS: &str = "set_unix_ms";
/// The row field naming the owner epoch the instruction was set in.
pub const OVERRIDE_SET_IN_OWNER_EPOCH: &str = "set_in_owner_epoch";
/// The row field naming the request that set the instruction.
pub const OVERRIDE_REQUEST_ID: &str = "request_id";
/// The row field naming the channel the instruction came through (written from U-2 on).
pub const OVERRIDE_CHANNEL: &str = "channel";

/// Workflow #429 R-1: the `base_json` of an instruction value set over a key the file does not
/// write, whose default is none: the canonical JSON of no value. No value of any key type is
/// this text (a key's value is a boolean, a number, a string, a list or an object).
const ABSENT_BASE_JSON: &str = "null";

/// The device layer's own bounds of the steps a recovery ladder's rungs take (M387 §4.2), in
/// milliseconds: a rung configured shorter than the device would time out every time, so the
/// `recovery_ladder` check refuses it. Device facts, not ladder values (Workflow #387 D1c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceBounds {
    /// Stopping the instance's assigned application (an ADB application command).
    pub application_stop_ms: u64,
    /// An emulator Stop through the control owner, its readiness wait included.
    pub emulator_stop_ms: u64,
    /// An emulator Start through the control owner, its readiness wait included.
    pub emulator_start_ms: u64,
}

/// Facts of other crates a whole-section check reads (§5.1, §5.3): the caller fills them in,
/// so this crate depends on neither the scheduler nor the device layer. Workflow #429 R-3: no
/// longer `Copy`, since it holds the discovery-bound instances.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CheckContext {
    /// `scheduler.maximum_client_heartbeat_interval_ms` in effect (§4.3).
    pub maximum_client_heartbeat_interval_ms: u64,
    /// Workflow #387 D1c (D1b deviation 14): the device layer's bounds the `recovery_ladder`
    /// check reads (§4.2).
    pub device: DeviceBounds,
    /// #402 HS-1 (HS-M §2.1): the backends each kind of device has, from the device layer's own
    /// rule, which the whole-instance backend check reads; none until the caller fills them in
    /// ([`Self::with_backends`]), so an unfilled context refuses every backend in effect.
    pub backends: BackendKindRules,
    /// Workflow #429 R-3 (register §1.272): the registry ids of the instances whose emulator the
    /// Runtime can start, those bound by discovery, as the host's registry holds them
    /// ([`Self::with_discovery_bound`]); `start_emulator` `true` on any other instance is
    /// `discovery_binding_required`. `None` until the caller fills them in: a context that does not
    /// know the instances (actingd's check of the file, which refuses that value earlier with its
    /// own code) does not ask the rule.
    pub discovery_bound: Option<BTreeSet<String>>,
    /// #428 SCHED-C1e (register §1.299 SC1-12): per registry id, the pools the active catalog
    /// generation gives the instance with a declared valuation, each by the id its
    /// `scheduling.pool_lines` names them by ([`Self::with_valued_pools`]); an instruction's
    /// `scheduling.pool_lines` names only those (`config_value_invalid`, `section_check`). `None`
    /// until the caller fills them in: a context that does not know the generation (a start's
    /// restore, actingd's check of the file) does not ask the rule, so a start keeps such a value.
    pub valued_pools: Option<BTreeMap<String, BTreeSet<String>>>,
    /// Workflow #526 standby (`contracts/runtime-config.md`, "The standby package"): the
    /// `instance.<instance id>.idle.standby_package` keys whose package, as the instruction names
    /// it, the host judged unfit to be a standby package ([`Self::with_standby_refused`]); an
    /// instruction that sets one of them is `config_value_invalid` (`standby_package_unfit`). Empty
    /// until the caller fills them in: a context that judged no package (a start's restore,
    /// actingd's check of the file) does not ask the rule, so a start keeps such a value, and each
    /// run of the package asks it again.
    pub standby_refused: BTreeSet<String>,
}

impl CheckContext {
    pub const fn new(maximum_client_heartbeat_interval_ms: u64, device: DeviceBounds) -> Self {
        Self {
            maximum_client_heartbeat_interval_ms,
            device,
            backends: BackendKindRules::NONE,
            discovery_bound: None,
            valued_pools: None,
            standby_refused: BTreeSet::new(),
        }
    }

    /// Workflow #526 standby: the context with the `idle.standby_package` keys of an instruction
    /// whose package the host judged unfit.
    pub fn with_standby_refused(self, keys: BTreeSet<String>) -> Self {
        Self {
            standby_refused: keys,
            ..self
        }
    }

    /// #428 SCHED-C1e: the context with, per registry id, the pools the active generation gives
    /// the instance with a declared valuation; an instance it does not name has none.
    pub fn with_valued_pools(self, pools: BTreeMap<String, BTreeSet<String>>) -> Self {
        Self {
            valued_pools: Some(pools),
            ..self
        }
    }

    /// #402 HS-1: the context with the backends each kind of device has. Workflow #429 R-3: no
    /// longer `const`, since the context holds a set.
    pub fn with_backends(self, backends: BackendKindRules) -> Self {
        Self { backends, ..self }
    }

    /// Workflow #429 R-3: the context with the registry ids of the instances bound by discovery.
    pub fn with_discovery_bound(self, instances: BTreeSet<String>) -> Self {
        Self {
            discovery_bound: Some(instances),
            ..self
        }
    }
}

/// Why a key or a value is refused: the code, the key it concerns, why the value is refused
/// and, for a bounded key, its range (§5.6 checks: "带 `config_key` 与原因").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFailure {
    code: ConfigCode,
    config_key: String,
    problem: Option<ConfigValueProblem>,
    range: Option<(i64, i64)>,
    /// Workflow #386 SR-1: the member of a blackout entry that breaks a rule (a JSON pointer into
    /// the configuration file), the entry's id when it has a usable one and (Workflow #386
    /// SR-4a1) the list it is in, the values of `blackout_config_invalid`. This member and
    /// `pointer` are rarely set, so both are boxed: that keeps the failure well under clippy's
    /// `result_large_err` size (88 of 128 bytes on 64-bit, with `external_runner`).
    blackout: Option<Box<(String, Option<String>, BlackoutSource)>>,
    /// Workflow #411 B15 R3: the JSON pointer, into the refused key's value, of the remedy choice
    /// row (and member) that breaks a rule. Not an outcome value: `config_value_invalid` declares
    /// no pointer key.
    pointer: Option<Box<str>>,
    /// Workflow #501 S2 fix round 2: the external runner a refusal of the `external_runners`
    /// section's shape concerns and, for its program or an entry of its `files`, the file's place
    /// (`external_runner`, `external_runner_file`). Boxed as `blackout` is.
    external_runner: Option<Box<RunnerAtFault>>,
}

/// What a refusal of the `external_runners` section names beside its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunnerAtFault {
    pub(crate) runner: String,
    /// The file's place, for a mistake of the runner's program or of an entry of its `files`.
    pub(crate) file: Option<usize>,
    /// External runners R1: the other runner it cannot be registered beside, by identifier (`keys`,
    /// its entry's key).
    pub(crate) beside: Option<String>,
    /// External runners R1: the application that other one is attached to, when it is, or the one
    /// the runner names and the configuration does not have; a text an alias can be.
    pub(crate) alias: Option<String>,
}

impl RunnerAtFault {
    fn with_values(&self, outcome: Outcome) -> Outcome {
        let outcome = outcome.external_runner(self.runner.clone());
        let outcome = match self.file {
            Some(file) => outcome.external_runner_file(file),
            None => outcome,
        };
        let outcome = match &self.beside {
            Some(other) => outcome.keys([external_runners::runner_key(other)]),
            None => outcome,
        };
        match &self.alias {
            Some(alias) => outcome.alias(alias.clone()),
            None => outcome,
        }
    }
}

impl ConfigFailure {
    pub fn new(code: ConfigCode, config_key: impl Into<String>) -> Self {
        Self {
            code,
            config_key: config_key.into(),
            problem: None,
            range: None,
            blackout: None,
            pointer: None,
            external_runner: None,
        }
    }

    /// Workflow #501 S2 fix round 2: the failure naming the external runner `runner` and, for a
    /// mistake of one of its files, the file by its place (0 the program, n the n-th entry of
    /// `files`), never by its path.
    pub fn with_external_runner(mut self, runner: &str, file: Option<usize>) -> Self {
        self.external_runner = Some(Box::new(RunnerAtFault {
            runner: runner.to_owned(),
            file,
            beside: None,
            alias: None,
        }));
        self
    }

    /// External runners R1: the failure naming everything of `at_fault`.
    pub(crate) fn of_runner_at_fault(mut self, at_fault: RunnerAtFault) -> Self {
        self.external_runner = Some(Box::new(at_fault));
        self
    }

    /// Workflow #411 B15 R3: the failure with the JSON pointer, into the key's value, of the
    /// part that breaks the rule.
    pub fn with_pointer(mut self, pointer: impl Into<String>) -> Self {
        self.pointer = Some(pointer.into().into_boxed_str());
        self
    }

    /// Workflow #411 B15 R3: the JSON pointer, into the refused key's value, of the remedy choice
    /// row (and member) that breaks a rule.
    pub fn pointer(&self) -> Option<&str> {
        self.pointer.as_deref()
    }

    /// Workflow #386 SR-1: `blackout_config_invalid` for the blackout entry member at `field` of
    /// the key `config_key` (`scheduling.blackout.host`, or Workflow #386 SR-4a1 an instance's
    /// `instance.<instance id>.scheduling.blackout`), with the entry's id when it has a usable
    /// one and the list it is in.
    pub fn blackout(
        config_key: impl Into<String>,
        field: impl Into<String>,
        blackout_id: Option<String>,
        source: BlackoutSource,
    ) -> Self {
        Self {
            blackout: Some(Box::new((field.into(), blackout_id, source))),
            ..Self::new(ConfigCode::BlackoutConfigInvalid, config_key)
        }
    }

    /// `config_value_invalid` for `config_key`, for `problem`.
    pub fn invalid_value(config_key: impl Into<String>, problem: ConfigValueProblem) -> Self {
        Self::with_problem(ConfigCode::ConfigValueInvalid, config_key, problem)
    }

    /// `code` for `config_key`, for `problem`.
    pub fn with_problem(
        code: ConfigCode,
        config_key: impl Into<String>,
        problem: ConfigValueProblem,
    ) -> Self {
        Self {
            problem: Some(problem),
            ..Self::new(code, config_key)
        }
    }

    /// The failure as an instruction meets it (M387 §5.6): a section's broken rule refuses the
    /// whole request as `config_value_invalid`, keeping its key and why.
    fn into_instruction(self) -> Self {
        match self.code {
            ConfigCode::RecoveryLadderConfigInvalid
            | ConfigCode::PerfConfigInvalid
            | ConfigCode::AgentWakeConfigInvalid
            | ConfigCode::BlackoutConfigInvalid => Self {
                code: ConfigCode::ConfigValueInvalid,
                problem: self.problem.or(Some(ConfigValueProblem::SectionCheck)),
                blackout: None,
                ..self
            },
            _ => self,
        }
    }

    /// The failure with the key's integer range, when it has one.
    pub fn with_range(mut self, range: KeyRange) -> Self {
        if let KeyRange::Integer { min, max } = range {
            self.range = Some((min, max));
        }
        self
    }

    pub const fn failure_code(&self) -> ConfigCode {
        self.code
    }

    pub fn config_key(&self) -> &str {
        &self.config_key
    }

    pub const fn problem(&self) -> Option<ConfigValueProblem> {
        self.problem
    }

    /// Workflow #386 SR-1: the member pointer of a blackout entry that breaks a rule.
    pub fn field(&self) -> Option<&str> {
        self.blackout.as_deref().map(|(field, _, _)| field.as_str())
    }

    /// Workflow #386 SR-1: the id of a blackout entry that breaks a rule, when it has one.
    pub fn blackout_id(&self) -> Option<&str> {
        self.blackout
            .as_deref()
            .and_then(|(_, id, _)| id.as_deref())
    }

    /// Workflow #386 SR-4a1: the list of a blackout entry that breaks a rule.
    pub fn blackout_source(&self) -> Option<BlackoutSource> {
        self.blackout.as_deref().map(|(_, _, source)| *source)
    }

    /// `outcome` with this failure's values: `config_key`, `config_value_problem` when the value
    /// is refused and, for a bounded key, `range_min` and `range_max`; for
    /// `blackout_config_invalid` (Workflow #386 SR-1) `field`, `blackout_id` and (SR-4a1)
    /// `blackout_source` instead, the keys that code declares. Workflow #501 S2 fix round 2: for a
    /// refusal of an external runner's shape also `external_runner` and, for one of its files,
    /// `external_runner_file`. External runners R1: and `keys` with the other runner's key and
    /// `alias` with the application, for a refusal that is of either.
    pub fn with_values(&self, outcome: Outcome) -> Outcome {
        if let Some((field, blackout_id, source)) = self.blackout.as_deref() {
            let outcome = outcome.field(field.clone()).blackout_source(*source);
            return match blackout_id {
                Some(blackout_id) => outcome.blackout_id(blackout_id.clone()),
                None => outcome,
            };
        }
        let outcome = outcome.config_key(self.config_key.clone());
        let outcome = match self.problem {
            Some(problem) => outcome.config_value_problem(problem),
            None => outcome,
        };
        let outcome = match self.external_runner.as_deref() {
            Some(at_fault) => at_fault.with_values(outcome),
            None => outcome,
        };
        match self.range {
            Some((min, max)) => outcome.range_min(min).range_max(max),
            None => outcome,
        }
    }

    /// This failure as an outcome of its own.
    pub fn outcome(&self) -> Outcome {
        self.with_values(Outcome::new(self.code))
    }
}

/// Who set an instruction and when: the request's identity, kept on its row (§5.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionStamp {
    pub set_unix_ms: u64,
    pub set_in_owner_epoch: String,
    pub request_id: String,
    /// Workflow #389 U-2: the channel the instruction came through, when the request passed the
    /// door bound to one.
    pub channel: Option<actingcommand_contract::RuntimeChannel>,
}

/// One instruction value with what it overrode (§5.7 `host.config_overrides` row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstructionValue {
    pub value: FactScalar,
    pub value_json: String,
    pub base_json: String,
    pub base_source: ConfigParameterSource,
    pub stamp: InstructionStamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Setting {
    key: String,
    row: &'static KeyRow,
    instance: Option<String>,
    /// The file-layer value; `None` (Workflow #429 R-1) for a key whose default is none that the
    /// file does not write, a setting that exists only while an instruction value is set.
    file_value: Option<FactScalar>,
    file_source: ConfigParameterSource,
    instruction: Option<InstructionValue>,
}

impl Setting {
    /// The canonical JSON of the file-layer value; (Workflow #429 R-1) `null` for a key the file
    /// does not write.
    fn file_json(&self) -> Option<String> {
        match &self.file_value {
            None => Some(ABSENT_BASE_JSON.to_owned()),
            Some(value) => {
                scalar_json(self.row.value_type, value).map(|value| canonical_json(&value))
            }
        }
    }
}

/// What one `ConfigureSettings` leads to: the configuration afterwards, each changed key as it
/// is in effect afterwards (the receipt, §5.6), the sections it checked whole (§5.3) and (Workflow
/// #515 INSTANCE-FACTS) the fact sections whose `config.parameters.<fact section>` fact it records
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedSettings {
    pub config: EffectiveConfig,
    pub settings: Vec<ConfiguredSetting>,
    /// The sections whose whole-section checks the change passed: each changed key's section
    /// (`config_parameter_section`, `instance` for every per-instance key) and the section of each
    /// key whose default is a changed key.
    pub sections: BTreeSet<String>,
    /// Workflow #515 INSTANCE-FACTS: the fact sections (`config_parameter_fact_section`) whose
    /// fact the change records again: each changed key's (one instance's own for a per-instance
    /// key, so a change of one instance's key records that instance's fact alone), and for a
    /// changed key that is the default of a per-instance key the fact of every instance that has
    /// that key, an exact key's otherwise.
    pub fact_sections: BTreeSet<String>,
}

/// One instruction value a start did not restore as it was (§5.7): `config_override_superseded`,
/// `config_override_base_changed` (restored) or `config_override_dropped`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreNote {
    pub note: ConfigCode,
    pub config_key: String,
}

impl RestoreNote {
    pub fn outcome(&self) -> Outcome {
        Outcome::new(self.note).config_key(self.config_key.clone())
    }

    /// #421 S2-IF: whether the value was restored all the same: kept over a default that
    /// changed (`config_override_base_changed`). A dropped or superseded value was not.
    pub fn restored(&self) -> bool {
        self.note == ConfigCode::ConfigOverrideBaseChanged
    }
}

/// A `host.config_overrides` record that is not the shape this build writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverridesInvalid;

/// The configuration in effect.
#[derive(Debug, Default, Eq)]
pub struct EffectiveConfig {
    subsystems: Vec<ConfigSubsystem>,
    settings: Vec<Setting>,
    /// First positions in `settings`, sorted by key. The settings themselves stay in manifest
    /// order and remain the only source of values, including instructions and section defaults.
    first_by_key: Vec<usize>,
    /// Derived only from this snapshot. Keep the result out of cold snapshots and their identity.
    blackout: OnceLock<Box<Result<BlackoutConfig, ConfigFailure>>>,
}

impl PartialEq for EffectiveConfig {
    fn eq(&self, other: &Self) -> bool {
        self.subsystems == other.subsystems
            && self.settings == other.settings
            && self.first_by_key == other.first_by_key
    }
}

impl Clone for EffectiveConfig {
    fn clone(&self) -> Self {
        // `apply` edits the clone. Never carry a projection across that boundary.
        Self {
            subsystems: self.subsystems.clone(),
            settings: self.settings.clone(),
            first_by_key: self.first_by_key.clone(),
            blackout: OnceLock::new(),
        }
    }
}

impl EffectiveConfig {
    /// The file layer as actingd assembled it, without any instruction value. Every key must
    /// be in the key table (`config_key_unknown`).
    pub fn from_manifest(manifest: &RuntimeConfigManifest) -> Result<Self, ConfigFailure> {
        let settings = manifest
            .parameters
            .iter()
            .map(|parameter| {
                let (row, instance) = find_row(&parameter.key).ok_or_else(|| {
                    ConfigFailure::new(ConfigCode::ConfigKeyUnknown, parameter.key.clone())
                })?;
                Ok(Setting {
                    key: parameter.key.clone(),
                    row,
                    instance: instance.map(str::to_owned),
                    file_value: Some(parameter.value.clone()),
                    file_source: parameter.source,
                    instruction: None,
                })
            })
            .collect::<Result<Vec<_>, ConfigFailure>>()?;
        Ok(Self {
            subsystems: manifest.subsystems.clone(),
            first_by_key: Self::index_settings(&settings),
            settings,
            blackout: OnceLock::new(),
        })
    }

    /// The whole-section check of every section (§5.3): the file layer at start, before any
    /// instruction value is restored.
    pub fn check(&self, context: &CheckContext) -> Result<(), ConfigFailure> {
        let sections = self
            .settings
            .iter()
            .map(|setting| config_parameter_section(&setting.key).to_owned())
            .collect::<BTreeSet<_>>();
        self.check_sections(&sections, context)
    }

    /// The manifest as it is in effect: each key's effective value and source (§5.9).
    pub fn manifest(&self) -> RuntimeConfigManifest {
        RuntimeConfigManifest {
            subsystems: self.subsystems.clone(),
            parameters: self
                .settings
                .iter()
                .filter_map(|setting| self.parameter(setting))
                .collect(),
        }
    }

    /// A setting's value in effect and its source: its instruction value; otherwise, for a key
    /// whose default is a section-level key and that the file does not name, that key's
    /// instruction value (Workflow #387 D1c, §5.5 `section:` takes the section key's value in
    /// effect); otherwise its file-layer value. `None` (Workflow #429 R-1) for a key the file
    /// does not write and no instruction sets: it is not in effect.
    fn effective<'a>(
        &'a self,
        setting: &'a Setting,
    ) -> Option<(&'a FactScalar, ConfigParameterSource)> {
        if let Some(instruction) = &setting.instruction {
            return Some((&instruction.value, ConfigParameterSource::Instruction));
        }
        if setting.file_source == ConfigParameterSource::Default
            && let DefaultSource::Section(section_key) = setting.row.default
            && let Some(instruction) = self
                .setting(section_key)
                .and_then(|section| section.instruction.as_ref())
        {
            return Some((&instruction.value, ConfigParameterSource::Default));
        }
        setting
            .file_value
            .as_ref()
            .map(|value| (value, setting.file_source))
    }

    fn parameter(&self, setting: &Setting) -> Option<ConfigParameter> {
        let (value, source) = self.effective(setting)?;
        Some(ConfigParameter {
            key: setting.key.clone(),
            value: value.clone(),
            source,
            settable: setting.row.settable.is_settable(),
        })
    }

    /// The effective value of `key`, when the configuration has the key.
    pub fn value(&self, key: &str) -> Option<&FactScalar> {
        self.setting(key)
            .and_then(|setting| self.effective(setting))
            .map(|(value, _)| value)
    }

    /// The effective value of `key`, or the defaults file's when the configuration does not
    /// carry the key (a host started without actingd's manifest; §5.2: the lowest layer).
    fn value_or_shipped(&self, key: &str) -> Option<FactScalar> {
        self.value(key).cloned().or_else(|| shipped_scalar(key))
    }

    /// Workflow #387 D1c: the `recovery_ladder` section in effect, read and checked whole
    /// (§5.3) with the facts of other crates in `context`. Workflow #398 RD-4 (model-398 §6.2):
    /// with each instance's `recovery_ladder_profile` in effect, which must name one of the
    /// section's profiles.
    pub fn recovery_ladder(&self, context: &CheckContext) -> Result<LadderConfig, ConfigFailure> {
        let mut ladder = LadderConfig::parse(&|key: &str| self.value_or_shipped(key), context)?;
        for setting in &self.settings {
            if setting.row.name == KeyName::PerInstance(instance::RECOVERY_LADDER_PROFILE)
                && let Some(instance) = setting.instance.as_deref()
                && let Some((profile, _)) = self.effective(setting)
            {
                ladder.bind_instance_profile(instance, profile)?;
            }
        }
        Ok(ladder)
    }

    /// #422 LN-7c Q: `frame_retention_evidence_max_age_days` in effect, in days; the frame cleaner
    /// reads it at each pass start.
    pub fn frame_retention_evidence_max_age_days(&self) -> Result<u64, ConfigFailure> {
        crate::frame_retention::evidence_max_age_days(&|key: &str| self.value_or_shipped(key))
    }

    /// `frame_retention_diagnostic_max_age_days` in effect, in days; `None` when neither the
    /// configuration file nor an instruction sets it (it has no default anywhere), so the frame
    /// cleaner leaves every diagnostic JSON object as it is. The cleaner reads it at each pass
    /// start.
    pub fn frame_retention_diagnostic_max_age_days(&self) -> Result<Option<u64>, ConfigFailure> {
        crate::frame_retention::diagnostic_max_age_days(&|key: &str| self.value(key).cloned())
    }

    /// Workflow #513: the frame classes' two dedup switches in effect, `frame_retention_dedup_error`
    /// and `frame_retention_dedup_lab`, each `None` when the configuration does not carry it (a host
    /// started without actingd's manifest); the frame cleaner takes them at each pass start.
    pub fn frame_retention_dedup(&self) -> Result<(Option<bool>, Option<bool>), ConfigFailure> {
        let switch =
            |name: &str| crate::frame_retention::dedup(name, &|key: &str| self.value(key).cloned());
        Ok((
            switch(crate::frame_retention::DEDUP_ERROR)?,
            switch(crate::frame_retention::DEDUP_LAB)?,
        ))
    }

    /// Workflow #513: the `capacity_thresholds` pair in effect, checked whole; `None` when the
    /// configuration does not carry it (a host started without actingd's manifest). The host's
    /// capacity monitor takes it at start, once the instruction values are restored, and before a
    /// change of it is answered.
    pub fn capacity_thresholds(&self) -> Result<Option<CapacityThresholds>, ConfigFailure> {
        capacity_thresholds::in_effect(&|key: &str| self.value(key).cloned())
    }

    /// Workflow #513: `performance.monitor.sample_interval_ms` in effect, in milliseconds; `None`
    /// when the configuration does not carry the key (a host started without actingd's manifest).
    /// The performance tick takes it for the sleep that follows it.
    pub fn performance_sample_interval_ms(&self) -> Result<Option<u64>, ConfigFailure> {
        performance::monitor::sample_interval_ms(&|key: &str| self.value(key).cloned())
    }

    /// Workflow #387 D1c: `host_claims.renewal_slack_ms` in effect, in milliseconds.
    pub fn renewal_slack_ms(&self) -> Result<u64, ConfigFailure> {
        host_claims::renewal_slack_ms(&|key: &str| self.value_or_shipped(key))
    }

    /// #411 A64 (ruling C-43): `host_claims.run_end_grace_ms` in effect, in milliseconds.
    pub fn run_end_grace_ms(&self) -> Result<u64, ConfigFailure> {
        host_claims::run_end_grace_ms(&|key: &str| self.value_or_shipped(key))
    }

    /// #411 A50: `emulator_control.restart_exit_wait_ms` in effect, in milliseconds: how long a
    /// restart waits for its old VM to exit before it launches.
    pub fn restart_exit_wait_ms(&self) -> Result<u64, ConfigFailure> {
        emulator_control::restart_exit_wait_ms(&|key: &str| self.value_or_shipped(key))
    }

    /// #503 EMU-UNSTOP: `emulator_control.end_unstoppable_instance` in effect: whether a restart
    /// whose old emulator still runs at `restart_exit_wait_ms` ends the instance's one own emulator
    /// process, and every Stop reads the instance's processes first.
    pub fn end_unstoppable_instance(&self) -> Result<bool, ConfigFailure> {
        emulator_control::end_unstoppable_instance(&|key: &str| self.value_or_shipped(key))
    }

    /// emu-watch: the emulator watch's keys of the `emulator_control` section in effect
    /// (`watch_enabled`, `watch_interval_ms`, `restart_attempts`, `restart_window_ms`).
    pub fn emulator_watch(&self) -> Result<emulator_control::EmulatorWatchConfig, ConfigFailure> {
        emulator_control::EmulatorWatchConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// #503 MEM: the automatic emulator starts' gate keys of the `emulator_control` section in
    /// effect (`start_commit_reserve_bytes`, `start_spacing_ms`; #503 MEM-R the relief line's two;
    /// #503 MEM-4 `start_ramp_ms` and `start_ramp_reserve_bytes`; #503 MEM-5
    /// `start_memory_reserve_bytes` and `start_memory_wait_ms`).
    pub fn emulator_start_gate(
        &self,
    ) -> Result<emulator_control::EmulatorStartGateConfig, ConfigFailure> {
        emulator_control::EmulatorStartGateConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #511 HOSTDESK-2: the `emulator_host` section in effect (`next_start`,
    /// `background_desktop`, `duplicate_confirm_ms`), checked whole.
    pub fn emulator_host(&self) -> Result<emulator_host::EmulatorHostConfig, ConfigFailure> {
        emulator_host::EmulatorHostConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #385 P-c: the `performance` section in effect, checked whole (PERF §4.1,
    /// §10.4).
    pub fn check_performance(&self) -> Result<(), ConfigFailure> {
        performance::check(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #385 P-m: what the shadow measurement reads from the `performance` section in
    /// effect (PERF §3, §4, §10). The curve counts as a person's when its value in effect does
    /// not come from the defaults file: then the learning view has no cap (§4.5.3).
    pub fn performance_measurement(
        &self,
    ) -> Result<performance::PerformanceMeasurement, ConfigFailure> {
        let user_curve = self
            .setting(performance::pacing::CURVE)
            .and_then(|setting| self.effective(setting))
            .is_some_and(|(_, source)| source != ConfigParameterSource::Default);
        performance::measurement(&|key: &str| self.value_or_shipped(key), user_curve)
    }

    /// Workflow #386 SR-1: the `scheduling` section in effect, read and checked whole.
    pub fn scheduling(&self) -> Result<SchedulingConfig, ConfigFailure> {
        SchedulingConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// The host's blackout keys for repeated silence checks. The first read checks the whole
    /// section, including rules outside `blackout`; later reads yield the same values or failure.
    pub fn scheduling_blackout(&self) -> Result<BlackoutConfig, ConfigFailure> {
        self.blackout
            .get_or_init(|| Box::new(self.scheduling().map(|section| section.blackout)))
            .as_ref()
            .clone()
    }

    /// Workflow #383 AO-1: the `ledger_observer` section in effect, read and checked whole
    /// (`contracts/ledger-observer.md` §15); the host builds the ledger writer's failure plan
    /// from it before the ledger opens.
    pub fn ledger_observer(&self) -> Result<LedgerObserverConfig, ConfigFailure> {
        LedgerObserverConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #398 RD-2: the `device_link` section in effect, read and checked whole
    /// (model-398 §4.6); the host reads it at every link change and watch restart.
    pub fn device_link(&self) -> Result<DeviceLinkConfig, ConfigFailure> {
        DeviceLinkConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #398 RD-5b: the `device_state` section in effect, read and checked whole
    /// (model-398 §7.8); the host reads it at every sample, start gate and input of a handset.
    pub fn device_state(&self) -> Result<DeviceStateConfig, ConfigFailure> {
        DeviceStateConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #390 DISC-1: the `startup_discovery` section in effect; the host hands it to the
    /// provider startup, which reads it once before any instruction value is restored.
    pub fn startup_discovery(&self) -> Result<StartupDiscoveryConfig, ConfigFailure> {
        StartupDiscoveryConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #406 T12: the `touch` section in effect; the host reads it at each step of a
    /// run (the kernel's `touch_sampling()`) and at each choice of a press's landing point.
    pub fn touch(&self) -> Result<TouchConfig, ConfigFailure> {
        TouchConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// RB-2: the `host` section in effect, the memory and I/O priority actingd gives its own
    /// process at start, before the ledger opens.
    pub fn host_process(&self) -> Result<HostProcessConfig, ConfigFailure> {
        HostProcessConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Since 0.12.195: the `adb_gate` section in effect: the port of the adb server the Runtime uses
    /// from its start on, which the start reads once, at the assembly, and (since 0.12.197) the rules
    /// the adb gate judges by, which the host reads each time it asks the gate.
    pub fn adb_gate(&self) -> Result<adb_gate::AdbGateConfig, ConfigFailure> {
        adb_gate::in_effect(&|key: &str| self.value_or_shipped(key))
    }

    /// STORE-FG-2: the `store_foreground` section in effect, the store applications a store
    /// update package may tap in, checked whole; the host reads it at a store run's start and at
    /// each of its store taps.
    pub fn store_foreground(&self) -> Result<StoreForegroundConfig, ConfigFailure> {
        StoreForegroundConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// The console's live view, S2: the `live_view` section in effect, checked whole; the host
    /// reads it at each `OpenLiveView`. That `control.hold_ms` is a lease the scheduler takes is the
    /// section check's, which knows the scheduler's bounds.
    pub fn live_view(&self) -> Result<LiveViewConfig, ConfigFailure> {
        LiveViewConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #432 AGT-1a: the `agent_wake` section in effect, checked whole; `None` for a
    /// configuration that does not carry the section.
    pub fn agent_wake(&self) -> Result<Option<AgentWakeConfig>, ConfigFailure> {
        if !self
            .settings
            .iter()
            .any(|setting| config_parameter_section(&setting.key) == agent_wake::SECTION)
        {
            return Ok(None);
        }
        AgentWakeConfig::parse(&|key: &str| self.value(key).cloned()).map(Some)
    }

    /// Workflow #501 S2 (`contracts/runtime-config.md`, "External runners"): the
    /// `external_runners` section in effect, checked whole; no runner for a configuration that
    /// does not carry it. Not settable, so it is the configuration file's, as the start read it;
    /// the host rechecks a runner's files from it before each start of its program.
    pub fn external_runners(&self) -> Result<ExternalRunners, ConfigFailure> {
        ExternalRunners::in_effect(self.value_or_shipped(external_runners::EXTERNAL_RUNNERS))
    }

    /// Workflow #501 P2 fix round 1: whether the entry of the instance whose registry id is
    /// `instance_id` declares a handset (`device.kind` `handset`), whatever its binding; an entry
    /// that names no kind declares an emulator, as the ladder's profile reads it.
    pub fn declares_handset(&self, instance_id: &str) -> bool {
        matches!(
            self.value(&instance_key(instance_id, instance::DEVICE_KIND)),
            Some(FactScalar::String(kind)) if kind == instance::HANDSET
        )
    }

    /// PERF-B1 (Workflow #407 B1): the `execution.capture` keys in effect, the kernel's capture
    /// cadence, which the host hands the kernel with each step's pacing.
    pub fn capture_cadence(&self) -> Result<CaptureCadenceConfig, ConfigFailure> {
        CaptureCadenceConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// LOAD-3 (register §1.260): `execution.loading.mode` in effect for the instance whose registry
    /// id is `instance_id`, its own when the configuration carries one, otherwise the section's.
    /// The host hands it to the kernel with each step's pacing.
    pub fn loading_mode(&self, instance_id: &str) -> Result<LoadingModeConfig, ConfigFailure> {
        execution::instance_loading_mode(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// LOAD-3: the section's `execution.loading.mode` in effect.
    pub fn loading_mode_section(&self) -> Result<LoadingModeConfig, ConfigFailure> {
        execution::section_loading_mode(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #392 RM-1 (`contracts/runtime-config.md`, "A second comparison on a resampled
    /// frame"): `execution.smoothed_retry.enabled` in effect, whether a template that did not reach
    /// its bar on a frame the frame gate resampled is compared once more, both sides smoothed;
    /// `false` unless the configuration turns it on (the defaults file's value). The host reads it
    /// whenever it prepares a package or an observation, as it reads an instance's template
    /// allowance.
    pub fn smoothed_retry_enabled(&self) -> Result<bool, ConfigFailure> {
        execution::smoothed_retry_enabled(&|key: &str| self.value_or_shipped(key))
    }

    /// SCAN-MEASURED (`contracts/runtime-config.md`, "A scan's need from what it measured"):
    /// `execution.scan.measured_margin_milli` in effect, in thousandths: the margin by which a
    /// select step's scan multiplies the longest projection it has measured to take the need of
    /// its later viewports (the defaults file's 1500 unless the configuration sets another). The
    /// host hands it to the kernel with each step's pacing.
    pub fn scan_measured_margin_milli(&self) -> Result<u32, ConfigFailure> {
        execution::scan_measured_margin_milli(&|key: &str| self.value_or_shipped(key))
    }

    /// STILL-1: `execution.capture.still_limit_ms` in effect for the instance whose registry id is
    /// `instance_id`, its own when the configuration carries one, otherwise the section's; 0 is
    /// off. The host hands it to the kernel with each step's pacing.
    pub fn still_limit_ms(&self, instance_id: &str) -> Result<u64, ConfigFailure> {
        execution::instance_still_limit_ms(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// #479 TPL-ALLOW: the template score allowance in effect for the instance whose registry id
    /// is `instance_id`, in thousandths: its own `instance.<instance_id>.execution.
    /// template_allowance_milli` when the configuration carries one, otherwise 0 (none; there is
    /// no section key and no shipped default). The host reads it when it prepares a package for
    /// the instance.
    pub fn template_allowance_milli(&self, instance_id: &str) -> Result<u32, ConfigFailure> {
        execution::instance_template_allowance_milli(
            &|key: &str| self.value(key).cloned(),
            instance_id,
        )
    }

    /// Workflow #392 DA-V: the template variants in effect for the instance whose registry id is
    /// `instance_id`, in order: its own `instance.<instance_id>.execution.template_variants` when
    /// the configuration carries them, otherwise none (there is no section key and no shipped
    /// default). The host reads them when it prepares a package for the instance.
    pub fn template_variants(&self, instance_id: &str) -> Result<Vec<String>, ConfigFailure> {
        execution::instance_template_variants(&|key: &str| self.value(key).cloned(), instance_id)
    }

    /// Workflow #392 DA-2b-B: the display layout rule in effect for the instance whose registry
    /// id is `instance_id`: its own `instance.<instance_id>.display_layout.*` when the
    /// configuration carries them, otherwise none (there is no section key and no shipped
    /// default). The host reads it when it prepares a run for the instance whose game declares no
    /// display layout. Workflow #522 C2b: a rule by `calibrated` is none here; the host reads
    /// [`Self::display_layout_setting`].
    pub fn display_layout_rule(
        &self,
        instance_id: &str,
    ) -> Result<Option<crate::display_layout::InstanceDisplayRule>, ConfigFailure> {
        crate::display_layout::instance_rule(&|key: &str| self.value(key).cloned(), instance_id)
    }

    /// Workflow #522 C2b (`contracts/runtime-config.md`, "An instance's display layout"): the
    /// instance's display rule as its configuration gives it, a rule by `calibrated` (with its
    /// anchor area and generation) included; none, refusals and every other rule as
    /// [`Self::display_layout_rule`] gives them.
    pub fn display_layout_setting(
        &self,
        instance_id: &str,
    ) -> Result<Option<crate::display_layout::InstanceDisplaySetting>, ConfigFailure> {
        crate::display_layout::instance_setting(&|key: &str| self.value(key).cloned(), instance_id)
    }

    /// Workflow #407 PF-1: `artifact_store.stream_admit_chunk_bytes` in effect, the bytes one
    /// capacity decision covers on a stream, which the host hands the store.
    pub fn stream_admit_chunk_bytes(&self) -> Result<u64, ConfigFailure> {
        crate::artifact_store::stream_admit_chunk_bytes(&|key: &str| self.value_or_shipped(key))
    }

    /// #285 S12: the `storage` section in effect; the host reads it at each of its looks at how much
    /// is stored.
    pub fn storage(&self) -> Result<StorageConfig, ConfigFailure> {
        StorageConfig::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #285: `storage.ledger_holds.*` in effect; the host reads them at each `LedgerHold` and
    /// `LedgerHoldView`.
    pub fn storage_ledger_holds(&self) -> Result<StorageLedgerHolds, ConfigFailure> {
        StorageLedgerHolds::parse(&|key: &str| self.value_or_shipped(key))
    }

    /// ACT-1, ACT-2 (register §1.250): the section's `execution.action_gap` keys in effect,
    /// checked whole.
    pub fn action_gap_section(&self) -> Result<ActionGapConfig, ConfigFailure> {
        action_gap::section(&|key: &str| self.value_or_shipped(key))
    }

    /// ACT-1, ACT-2 (register §1.250): the `execution.action_gap` keys in effect for the instance
    /// whose registry id is `instance_id`, checked whole: each its own when the configuration
    /// carries it, otherwise the section's. The host reads them at each step of a contained run.
    pub fn action_gap(&self, instance_id: &str) -> Result<ActionGapConfig, ConfigFailure> {
        action_gap::instance(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// Workflow #386 SR-1: `scheduling.recognition.sample_timeout_retries` in effect, the base
    /// number of observe-only retries the host hands the kernel at each step.
    pub fn sample_timeout_retries(&self) -> Result<u32, ConfigFailure> {
        scheduling::sample_timeout_retries(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #384 D2-S2: `scheduling.fact_refresh.recognition_join_timeout_ms` in effect, in
    /// milliseconds: how long a successful run waits for the readings it handed to recognition.
    pub fn recognition_join_timeout_ms(&self) -> Result<u64, ConfigFailure> {
        scheduling::recognition_join_timeout_ms(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #384 D2-S4: the `scheduling.fact_refresh` pace in effect (`enabled`,
    /// `min_interval_ms`, `daily_limit`, `failure_backoff_ms`, `max_consecutive_failures`).
    pub fn fact_refresh(&self) -> Result<FactRefreshConfig, ConfigFailure> {
        scheduling::fact_refresh(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #336 PKG-S3: `scheduling.suspension.lift_check_min_interval_ms` in effect, in
    /// milliseconds: the least time between two measurements of one package by the suspension
    /// lift checks.
    pub fn lift_check_min_interval_ms(&self) -> Result<u64, ConfigFailure> {
        scheduling::lift_check_min_interval_ms(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #463 U1b: `scheduling.suspension.break_in_runs` and
    /// `scheduling.suspension.break_in_ms` in effect: a pair's break-in of one package content
    /// lasts at least that many settled runs and at least that many milliseconds since the first.
    pub fn break_in(&self) -> Result<(u32, u64), ConfigFailure> {
        scheduling::break_in(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #427-A: `scheduling.parallel.enabled` in effect, read by actingd at the start of
    /// every policy round: whether the round hands its admitted scheduled runs to the instance
    /// workers.
    pub fn scheduling_parallel_enabled(&self) -> Result<bool, ConfigFailure> {
        scheduling::parallel_enabled(&|key: &str| self.value_or_shipped(key))
    }

    /// ROUT-L RL-1b (frozen model v1.0 §3.8): `standard_packs.check_interval_ms` and
    /// `standard_packs.cached_generations` in effect, read at each check of the scheduler
    /// workbench.
    pub fn standard_pack_workbench(
        &self,
    ) -> Result<crate::StandardPackWorkbenchConfig, ConfigFailure> {
        crate::standard_packs::workbench(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #386 SR-3: the `scheduling.pack_admission` keys in effect (the admission check of
    /// `check-config` and of the background after start, and the suspend codes).
    pub fn pack_admission(&self) -> Result<PackAdmissionConfig, ConfigFailure> {
        scheduling::pack_admission(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #411 B15 R3 (model-b15 §5.2): the remedy keys in effect for the instance whose
    /// registry id is `instance_id`: `scheduling.remedy.enabled` and `.max_per_round`, and the
    /// choice rows of `instance.<instance_id>.scheduling.remedy.choices` in effect, which is the
    /// section's list unless the instance sets its own (that list then replaces the section's as
    /// a whole).
    pub fn remedy(&self, instance_id: &str) -> Result<RemedyConfig, ConfigFailure> {
        scheduling::remedy(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// Workflow #386 SR-4a1 (SCH-M §3.2 D-1): the own blackout entries of the instance whose
    /// registry id is `instance_id`, from `instance.<instance_id>.scheduling.blackout` in effect;
    /// none when the configuration carries no list for it.
    pub fn instance_blackouts(
        &self,
        instance_id: &str,
    ) -> Result<Vec<BlackoutEntry>, ConfigFailure> {
        scheduling::instance_blackouts(&|key: &str| self.value(key).cloned(), instance_id, || {
            self.instance_index(instance_id)
        })
    }

    /// Workflow #386 SR-4a1 (SCH-M §3.2 D-6): the day-boundary switch in effect for the instance
    /// whose registry id is `instance_id`: `instance.<instance_id>.scheduling.day_boundary.quiet`
    /// when the configuration carries it, otherwise `scheduling.day_boundary.quiet`.
    pub fn day_boundary_quiet(&self, instance_id: &str) -> Result<bool, ConfigFailure> {
        scheduling::day_boundary_quiet(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// Workflow #386 SR-4a1: the position of the instance whose registry id is `instance_id`
    /// among the instances the configuration names, in the order of their first key: the order of
    /// the file's `instances` (the file layer renders each instance's keys together, in that
    /// order). An instance the configuration does not name takes the next position.
    fn instance_index(&self, instance_id: &str) -> usize {
        let mut seen: Vec<&str> = Vec::new();
        for instance in self
            .settings
            .iter()
            .filter_map(|setting| setting.instance.as_deref())
        {
            if instance == instance_id {
                return seen.len();
            }
            if !seen.contains(&instance) {
                seen.push(instance);
            }
        }
        seen.len()
    }

    /// SCH-M ED-1 (§3.4 "Configuration"): the expected-duration keys in effect for the instance
    /// whose registry id is `instance_id`: each of `enabled`, `runs` and `margin_ms` the instance's
    /// own `instance.<instance_id>.scheduling.expected_runtime.<member>` when the configuration
    /// carries it, otherwise the section's `scheduling.expected_runtime.<member>`.
    pub fn expected_runtime(
        &self,
        instance_id: &str,
    ) -> Result<ExpectedRuntimeConfig, ConfigFailure> {
        scheduling::instance_expected_runtime(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// SS-4 (register §1.231): whether the no-progress guard is on for the instance whose registry
    /// id is `instance_id`: its own `instance.<instance_id>.scheduling.no_progress.enabled` when
    /// the configuration carries it, otherwise the section's `scheduling.no_progress.enabled`.
    pub fn no_progress_enabled(&self, instance_id: &str) -> Result<bool, ConfigFailure> {
        scheduling::instance_no_progress_enabled(
            &|key: &str| self.value_or_shipped(key),
            instance_id,
        )
    }

    /// Workflow #522 BOOK-B4a-3: whether an evaluation reads the resource book of the instance
    /// whose registry id is `instance_id`: its own
    /// `instance.<instance_id>.scheduling.resource_book.enabled` when the configuration carries it,
    /// otherwise the section's `scheduling.resource_book.enabled`.
    pub fn resource_book_enabled(&self, instance_id: &str) -> Result<bool, ConfigFailure> {
        scheduling::instance_resource_book_enabled(
            &|key: &str| self.value_or_shipped(key),
            instance_id,
        )
    }

    /// Workflow #522 BOOK-B4b-4b: whether a row of the resource book of the instance whose registry id
    /// is `instance_id` may stand for the runs before it: its own
    /// `instance.<instance_id>.scheduling.resource_book.spending` when the configuration carries it,
    /// otherwise the section's `scheduling.resource_book.spending`; never where
    /// [`Self::resource_book_enabled`] of the instance is off.
    pub fn resource_book_spending(&self, instance_id: &str) -> Result<bool, ConfigFailure> {
        scheduling::instance_resource_book_spending(
            &|key: &str| self.value_or_shipped(key),
            instance_id,
        )
    }

    /// Workflow #438 HELD-1 (register §1.322 HELD-R8): the held-record keys in effect for the
    /// instance whose registry id is `instance_id`: each of `enabled` and `after_ms` its own
    /// `instance.<instance_id>.scheduling.task_held.<member>` when the configuration carries it,
    /// otherwise the section's `scheduling.task_held.<member>`.
    pub fn task_held(&self, instance_id: &str) -> Result<TaskHeldConfig, ConfigFailure> {
        scheduling::instance_task_held(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// #428 SCHED-C1e (register §1.299 SC1-12): the own pool lines of the instance whose registry
    /// id is `instance_id`, by pool id, from `instance.<instance_id>.scheduling.pool_lines` in
    /// effect; none when the configuration carries no value for it (each pool's catalog lines
    /// are then in effect).
    pub fn pool_lines(
        &self,
        instance_id: &str,
    ) -> Result<BTreeMap<String, InstancePoolLineSet>, ConfigFailure> {
        scheduling::instance_pool_lines(&|key: &str| self.value(key).cloned(), instance_id)
    }

    /// IDLE-1: the `idle` section in effect, checked whole.
    pub fn idle_section(&self) -> Result<IdleConfig, ConfigFailure> {
        idle::section(&|key: &str| self.value_or_shipped(key))
    }

    /// IDLE-1: the idle keys in effect for the instance whose registry id is `instance_id`: each
    /// of `action`, `min_gap_ms`, `close_app_wake_lead_ms` and `stop_emulator_wake_lead_ms` the
    /// instance's own `instance.<instance_id>.idle.<member>` when the configuration carries it,
    /// otherwise the section's `idle.<member>`; checked whole (each wake lead below the gap).
    pub fn idle(&self, instance_id: &str) -> Result<IdleConfig, ConfigFailure> {
        idle::instance_idle(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// Workflow #526 standby: the standby package in effect for the instance whose registry id is
    /// `instance_id`: its own `instance.<instance_id>.idle.standby_package` when the configuration
    /// carries it, otherwise none (there is no section key and no shipped default): the instance
    /// then rests by its game's return-home package. The host reads it at every idle check.
    pub fn standby_package(&self, instance_id: &str) -> Result<Option<String>, ConfigFailure> {
        idle::instance_standby_package(&|key: &str| self.value(key).cloned(), instance_id)
    }

    /// Workflow #526 rest here: the gaps by which the idle check moves the device of several of the
    /// instance whose registry id is `instance_id` to it, when its own
    /// `instance.<instance_id>.idle.rest_device_here` in effect is `true`; none otherwise. The host
    /// reads it at every idle check of a member of a group of several.
    pub fn rest_device_here(
        &self,
        instance_id: &str,
    ) -> Result<Option<idle::RestDeviceHere>, ConfigFailure> {
        idle::instance_rest_here(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// Workflow #392 DA-4b-D: the `display_safe_area` section in effect, checked whole.
    pub fn display_safe_area_section(&self) -> Result<DisplaySafeAreaConfig, ConfigFailure> {
        display_safe_area::section(&|key: &str| self.value_or_shipped(key))
    }

    /// Workflow #392 DA-4b-D: the `display_safe_area` keys in effect for the instance whose
    /// registry id is `instance_id`: the directory and the check interval, and the model of the
    /// instance's own `instance.<instance_id>.display_safe_area.model` when the configuration
    /// carries it, otherwise the section's `display_safe_area.model`; checked whole.
    pub fn display_safe_area(
        &self,
        instance_id: &str,
    ) -> Result<DisplaySafeAreaConfig, ConfigFailure> {
        display_safe_area::instance(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// Workflow #405 D1: the random delay in effect for the instance whose registry id is
    /// `instance_id`: `enabled`, `min_ms` and `max_ms`, each the instance's own
    /// `instance.<instance_id>.scheduling.random_delay.<member>` when the configuration carries
    /// it, otherwise the section's `scheduling.random_delay.<member>`; `min_ms` above `max_ms` as
    /// the pair is in effect is `config_value_invalid` (`section_check`) for the `min_ms` key read.
    pub fn random_delay(&self, instance_id: &str) -> Result<RandomDelay, ConfigFailure> {
        scheduling::instance_random_delay(&|key: &str| self.value_or_shipped(key), instance_id)
    }

    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "The configuration form"): the device
    /// groups of several members, each `device_group` value two or more instances name, with
    /// those instances' registry ids in the order of the file's `instances`. A value one instance
    /// names alone is a group of one and is not listed.
    pub fn device_groups_of_several(&self) -> BTreeMap<String, Vec<String>> {
        let mut groups = BTreeMap::<String, Vec<String>>::new();
        for setting in &self.settings {
            if setting.row.name == KeyName::PerInstance(device_group::DEVICE_GROUP)
                && let Some(instance) = setting.instance.as_deref()
                && let Some((FactScalar::String(name), _)) = self.effective(setting)
            {
                groups
                    .entry(name.clone())
                    .or_default()
                    .push(instance.to_owned());
            }
        }
        groups.retain(|_, members| members.len() > 1);
        groups
    }

    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "Device-level actions"): the first
    /// device-level action the first slice does not make group-aware that the instance whose
    /// registry id is `instance_id` turns on with the values in effect, with the key whose value
    /// turns it on; `None` when it turns none on. In order: `start_emulator` `true` (the
    /// instance's key); an `idle.action` in effect that closes or stops something (the instance's
    /// own key, or the section's `idle.action` when the instance takes it; Workflow #526 A3a,
    /// `actingd-config` revision 58: every value but `none` and `return_home`,
    /// [`idle::NEVER_CLOSING_TOKENS`], since the idle check rests a device of several by its member
    /// in front); a ladder profile in effect whose rungs hold `emulator_restart`: the instance's
    /// own `recovery_ladder_profile` (its key), else its kind's profile
    /// (`recovery_ladder.kind_profiles`), else the section's `recovery_ladder.rungs`.
    pub fn device_action_in_effect(
        &self,
        instance_id: &str,
        context: &CheckContext,
    ) -> Result<Option<(DeviceAction, String)>, ConfigFailure> {
        let start_key = instance_key(instance_id, instance::START_EMULATOR);
        if self.value(&start_key) == Some(&FactScalar::Boolean(true)) {
            return Ok(Some((DeviceAction::StartEmulator, start_key)));
        }
        let idle_key = instance_key(instance_id, idle::ACTION);
        let (action, action_key) = match self
            .setting(&idle_key)
            .and_then(|setting| self.effective(setting))
        {
            Some((value, ConfigParameterSource::Default)) => {
                (Some(value.clone()), idle::ACTION.to_owned())
            }
            Some((value, _)) => (Some(value.clone()), idle_key),
            None => (self.value_or_shipped(idle::ACTION), idle::ACTION.to_owned()),
        };
        let never_closing = matches!(
            &action,
            Some(FactScalar::String(word)) if idle::NEVER_CLOSING_TOKENS.contains(&word.as_str())
        );
        if !never_closing {
            return Ok(Some((DeviceAction::IdleAction, action_key)));
        }
        let ladder = self.recovery_ladder(context)?;
        let kind = match self.value(&instance_key(instance_id, instance::DEVICE_KIND)) {
            Some(FactScalar::String(kind)) if kind == instance::HANDSET => {
                InstanceDeviceKind::Handset
            }
            _ => InstanceDeviceKind::Emulator,
        };
        let profile_key = instance_key(instance_id, instance::RECOVERY_LADDER_PROFILE);
        let own_profile = self.value(&profile_key).is_some();
        let (rungs, rungs_key) = match ladder.profile_for(instance_id, kind) {
            Some(profile) if own_profile => (&profile.rungs, profile_key),
            Some(profile) => (&profile.rungs, recovery_ladder::KIND_PROFILES.to_owned()),
            None => (&ladder.rungs, recovery_ladder::RUNGS.to_owned()),
        };
        if rungs
            .iter()
            .any(|rung| rung.action() == RecoveryRung::EmulatorRestart)
        {
            return Ok(Some((DeviceAction::EmulatorRestartRung, rungs_key)));
        }
        Ok(None)
    }

    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "The configuration form"): the
    /// whole-instance check of the device groups. A member of a group of several that turns on a
    /// device-level action with the values in effect is `config_value_invalid` (`section_check`)
    /// on the key whose value turns it on ([`Self::device_action_in_effect`]). Workflow #526 rest
    /// here: so is a second member a group is rested on (`idle.rest_device_here` `true`), on that
    /// member's key, in the order of the file's `instances`; fix round 3: and one beside
    /// `device_state.in_use_gate` `true` ([`Self::check_rest_beside_use_gate`]).
    fn check_device_groups(&self, context: &CheckContext) -> Result<(), ConfigFailure> {
        for members in self.device_groups_of_several().values() {
            for member in members {
                if let Some((_, key)) = self.device_action_in_effect(member, context)? {
                    return Err(ConfigFailure::invalid_value(
                        key,
                        ConfigValueProblem::SectionCheck,
                    ));
                }
            }
            if let [_, second, ..] = self.rested_on(members)?.as_slice() {
                return Err(ConfigFailure::invalid_value(
                    instance_key(second, idle::REST_DEVICE_HERE),
                    ConfigValueProblem::SectionCheck,
                ));
            }
        }
        self.check_rest_beside_use_gate()
    }

    /// Workflow #526 rest here, fix round 3 (`contracts/device-group.md`, "The member the device rests
    /// on"): a device of several is not rested on a member while `device_state.in_use_gate` is `true`:
    /// the application a move uncovers would hold the whole device as somebody's, and nobody is there
    /// to close it. `config_value_invalid` (`section_check`) on that member's
    /// `idle.rest_device_here`, whichever of the two keys was set last.
    fn check_rest_beside_use_gate(&self) -> Result<(), ConfigFailure> {
        match self.rested_on_beside_use_gate()?.first() {
            Some(member) => Err(ConfigFailure::invalid_value(
                instance_key(member, idle::REST_DEVICE_HERE),
                ConfigValueProblem::SectionCheck,
            )),
            None => Ok(()),
        }
    }

    /// Workflow #526 rest here, fix round 3: every member a device group of several is rested on while
    /// `device_state.in_use_gate` in effect is `true`; none while it is not.
    fn rested_on_beside_use_gate(&self) -> Result<Vec<String>, ConfigFailure> {
        let mut rested_on = Vec::new();
        if self.value_or_shipped(device_state::IN_USE_GATE) == Some(FactScalar::Boolean(true)) {
            for members in self.device_groups_of_several().values() {
                rested_on.extend(self.rested_on(members)?.into_iter().cloned());
            }
        }
        Ok(rested_on)
    }

    /// Workflow #526 rest here: the members of `members` whose `idle.rest_device_here` in effect is
    /// `true`, in their order.
    fn rested_on<'a>(&self, members: &'a [String]) -> Result<Vec<&'a String>, ConfigFailure> {
        let read = |key: &str| self.value(key).cloned();
        let mut rested_on = Vec::new();
        for member in members {
            if idle::instance_rests_device(&read, member)? {
                rested_on.push(member);
            }
        }
        Ok(rested_on)
    }

    /// The instruction value of `key`, when one is in effect.
    pub fn instruction(&self, key: &str) -> Option<&InstructionValue> {
        self.setting(key)
            .and_then(|setting| setting.instruction.as_ref())
    }

    fn index_settings(settings: &[Setting]) -> Vec<usize> {
        let mut positions = (0..settings.len()).collect::<Vec<_>>();
        // Break ties by manifest position so a repeated key still reads its first setting.
        positions.sort_unstable_by_key(|&at| (settings[at].key.as_str(), at));
        positions.dedup_by_key(|at| settings[*at].key.as_str());
        positions
    }

    /// The slot in `first_by_key`, or the slot to insert there when the key is absent.
    fn key_slot(&self, key: &str) -> Result<usize, usize> {
        self.first_by_key
            .binary_search_by(|&at| self.settings[at].key.as_str().cmp(key))
    }

    fn setting(&self, key: &str) -> Option<&Setting> {
        let slot = self.key_slot(key).ok()?;
        Some(&self.settings[self.first_by_key[slot]])
    }

    /// Applies one `ConfigureSettings`, all changes or none (§5.6): every key in the key table
    /// (`config_key_unknown`), settable (`config_key_not_settable`), each value of the key's
    /// type and range and every changed section whole (`config_value_invalid`). A change without
    /// a value returns the key to its file-layer value. Workflow #429 R-1: a key whose default is
    /// none is in the configuration once its instance or section is, so an instruction sets it
    /// whether or not the file writes it (over `base_json` `null` when it does not); clearing it
    /// then leaves the key unset, and its receipt entry is `null` (text) from `default`. Workflow
    /// #429 R-2: `performance.pacing.mode` `full` is `config_value_invalid` (`out_of_range`), a
    /// file-only choice. #402 HS-1: before any key is looked at, a request that names a backend
    /// key names only the backend keys of one instance (`config_value_invalid`,
    /// `backend_switch_not_alone`), and a changed instance's backends pass the whole-instance
    /// backend check with the rest of the per-instance section. Workflow #429 R-3: so does each
    /// instance's `start_emulator`, `true` only on an instance `context` names as bound by
    /// discovery (`config_value_invalid`, `discovery_binding_required`).
    pub fn apply(
        &self,
        changes: &[ConfigSettingChange],
        stamp: &InstructionStamp,
        context: &CheckContext,
    ) -> Result<AppliedSettings, ConfigFailure> {
        instance::check_backend_change(changes)?;
        let mut next = self.clone();
        let mut seen = BTreeSet::new();
        let mut sections = BTreeSet::new();
        let mut fact_sections = BTreeSet::new();
        for change in changes {
            if !seen.insert(change.key.as_str()) {
                return Err(ConfigFailure::invalid_value(
                    change.key.clone(),
                    ConfigValueProblem::RepeatedKey,
                ));
            }
            let at = next.setting_position(&change.key).ok_or_else(|| {
                ConfigFailure::new(ConfigCode::ConfigKeyUnknown, change.key.clone())
            })?;
            let setting = &mut next.settings[at];
            if !setting.row.settable.is_settable() {
                return Err(ConfigFailure::new(
                    ConfigCode::ConfigKeyNotSettable,
                    change.key.clone(),
                ));
            }
            setting.instruction = match &change.value {
                None => None,
                Some(value) => {
                    let parsed = parse_value(setting.row, &change.key, value)?;
                    // Workflow #429 R-2: a value the file may hold but no instruction sets.
                    performance::pacing::check_instruction(&change.key, &parsed)?;
                    let base_json = setting.file_json().ok_or_else(|| {
                        ConfigFailure::invalid_value(
                            change.key.clone(),
                            ConfigValueProblem::WrongType,
                        )
                    })?;
                    Some(InstructionValue {
                        value: parsed,
                        value_json: canonical_json(value),
                        base_json,
                        base_source: base_source(setting.file_source),
                        stamp: stamp.clone(),
                    })
                }
            };
            sections.insert(config_parameter_section(&change.key).to_owned());
            fact_sections.insert(config_parameter_fact_section(&change.key).to_owned());
            // A key whose default is the changed one changes with it (§5.5 `section:`).
            for row in rows() {
                if matches!(row.default, DefaultSource::Section(key) if key == change.key) {
                    match row.name {
                        KeyName::PerInstance(_) => {
                            sections.insert(INSTANCE_SECTION.to_owned());
                            // Workflow #515 INSTANCE-FACTS: the key falls to every instance, so
                            // the fact of every instance that has it is recorded again.
                            fact_sections.extend(
                                next.settings
                                    .iter()
                                    .filter(|setting| setting.row.name == row.name)
                                    .map(|setting| {
                                        config_parameter_fact_section(&setting.key).to_owned()
                                    }),
                            );
                        }
                        KeyName::Exact(name) => {
                            sections.insert(config_parameter_section(name).to_owned());
                            fact_sections.insert(config_parameter_fact_section(name).to_owned());
                        }
                    }
                }
            }
        }
        next.drop_unset_unwritten();
        next.check_sections(&sections, context)
            .map_err(ConfigFailure::into_instruction)?;
        // #428 SCHED-C1e (`contracts/scheduling/README.md`, "Lines for one instance", *Checks*):
        // an instance's pool lines this request sets name only pools the active generation gives
        // the instance with a declared valuation, when the context knows them. A value set
        // before, and a start's restore, are not asked again.
        if let Some(valued) = &context.valued_pools {
            for change in changes.iter().filter(|change| change.value.is_some()) {
                check_valued_pools(&next, &change.key, valued)?;
            }
        }
        // Workflow #526 standby: a standby package this request names is one the host judged fit.
        // A value set before, and a start's restore, are not asked again.
        if let Some(refused) = changes
            .iter()
            .find(|change| change.value.is_some() && context.standby_refused.contains(&change.key))
        {
            return Err(ConfigFailure::invalid_value(
                refused.key.clone(),
                ConfigValueProblem::StandbyPackageUnfit,
            ));
        }
        let settings = changes
            .iter()
            .map(|change| {
                // Every key passed the checks above, so a key without a value in effect is one
                // whose default is none that the file does not write and this request cleared
                // (Workflow #429 R-1): `null`, the `base_json` its instruction was set over.
                let (value, source) = next
                    .setting(&change.key)
                    .and_then(|setting| next.effective(setting))
                    .map_or_else(
                        || {
                            (
                                FactScalar::String(ABSENT_BASE_JSON.to_owned()),
                                ConfigParameterSource::Default,
                            )
                        },
                        |(value, source)| (value.clone(), source),
                    );
                ConfiguredSetting {
                    key: change.key.clone(),
                    value,
                    source,
                }
            })
            .collect::<Vec<_>>();
        Ok(AppliedSettings {
            config: next,
            settings,
            sections,
            fact_sections,
        })
    }

    /// The whole-section checks of `sections` against the values in effect (§5.3), with the
    /// facts of other crates in `context`: the `recovery_ladder` section whole (D1c), the
    /// `host_claims` slack (D1c), the `performance` section whole (Workflow #385 P-c), the
    /// `scheduling` section whole (Workflow #386 SR-1), the `ledger_observer` section whole
    /// (Workflow #383 AO-1) and each
    /// instance of the per-instance section (D1b). Workflow #398 RD-4: a change of the
    /// per-instance section checks the `recovery_ladder` section too, which reads each
    /// instance's `recovery_ladder_profile`.
    fn check_sections(
        &self,
        sections: &BTreeSet<String>,
        context: &CheckContext,
    ) -> Result<(), ConfigFailure> {
        if sections.contains(recovery_ladder::SECTION) || sections.contains(INSTANCE_SECTION) {
            self.recovery_ladder(context)?;
        }
        if sections.contains(host_claims::SECTION) {
            self.renewal_slack_ms()?;
            self.run_end_grace_ms()?;
        }
        if sections.contains(performance::SECTION) {
            self.check_performance()?;
        }
        // Workflow #513: the hard threshold stays below the soft one, whichever was set.
        if sections.contains(capacity_thresholds::SECTION) {
            self.capacity_thresholds()?;
        }
        if sections.contains(scheduling::SECTION) {
            self.scheduling()?;
        }
        if sections.contains(ledger_observer::SECTION) {
            self.ledger_observer()?;
        }
        if sections.contains(device_link::SECTION) {
            self.device_link()?;
        }
        if sections.contains(device_state::SECTION) {
            self.device_state()?;
            // Workflow #526 rest here, fix round 3: `in_use_gate` may be what was set.
            self.check_rest_beside_use_gate()?;
        }
        if sections.contains(startup_discovery::SECTION) {
            self.startup_discovery()?;
        }
        if sections.contains(touch::SECTION) {
            self.touch()?;
        }
        if sections.contains(emulator_control::SECTION) {
            self.restart_exit_wait_ms()?;
            self.emulator_watch()?;
            self.emulator_start_gate()?;
            self.end_unstoppable_instance()?;
        }
        if sections.contains(emulator_host::SECTION) {
            self.emulator_host()?;
        }
        if sections.contains(execution::SECTION) {
            self.capture_cadence()?;
            execution::still_limit_ms(
                &|key: &str| self.value_or_shipped(key),
                execution::CAPTURE_STILL_LIMIT_MS,
            )?;
            // Workflow #392 RM-1: the second comparison's switch is a boolean.
            self.smoothed_retry_enabled()?;
            // SCAN-MEASURED: the scan margin is an integer within its range.
            self.scan_measured_margin_milli()?;
        }
        if sections.contains(crate::artifact_store::SECTION) {
            self.stream_admit_chunk_bytes()?;
        }
        if sections.contains(crate::storage::SECTION) {
            self.storage()?;
            self.storage_ledger_holds()?;
        }
        if sections.contains(idle::SECTION) {
            self.idle_section()?;
        }
        if sections.contains(display_safe_area::SECTION) {
            self.display_safe_area_section()?;
        }
        if sections.contains(host::SECTION) {
            self.host_process()?;
        }
        if sections.contains(adb_gate::SECTION) {
            self.adb_gate()?;
        }
        if sections.contains(store_foreground::SECTION) {
            self.store_foreground()?;
        }
        if sections.contains(live_view::SECTION) {
            self.live_view()?.control.check(context)?;
        }
        if sections.contains(agent_wake::SECTION) {
            self.agent_wake()?;
        }
        // Workflow #501 S2: `external_runners` is a top-level key.
        if sections.contains(CONFIG_TOP_LEVEL_SECTION) {
            self.external_runners()?;
        }
        // ACT-2: a change of either side may break `random_min_ms` at most `random_max_ms`.
        if sections.contains(execution::SECTION) || sections.contains(INSTANCE_SECTION) {
            self.action_gap_section()?;
            let instances = self
                .settings
                .iter()
                .filter_map(|setting| setting.instance.as_deref())
                .collect::<BTreeSet<_>>();
            for instance in instances {
                self.action_gap(instance)?;
            }
        }
        // LOAD-3: the section's loading mode, and each instance's in effect.
        if sections.contains(execution::SECTION) || sections.contains(INSTANCE_SECTION) {
            self.loading_mode_section()?;
            let instances = self
                .settings
                .iter()
                .filter_map(|setting| setting.instance.as_deref())
                .collect::<BTreeSet<_>>();
            for instance in instances {
                self.loading_mode(instance)?;
            }
        }
        // Workflow #437 MAPP-1: a member of a group of several turns on no device-level action
        // the first slice refuses there; a change of an instance's keys, of the `idle` section or
        // of the `recovery_ladder` section may turn one on.
        if sections.contains(INSTANCE_SECTION)
            || sections.contains(idle::SECTION)
            || sections.contains(recovery_ladder::SECTION)
        {
            self.check_device_groups(context)?;
        }
        if !sections.contains(INSTANCE_SECTION) {
            return Ok(());
        }
        let instances = self
            .settings
            .iter()
            .filter_map(|setting| setting.instance.as_deref())
            .collect::<BTreeSet<_>>();
        for instance in instances {
            instance::check_instance(instance, self.instance_index(instance), |key| {
                self.value(key).cloned()
            })?;
            // #402 HS-1: the instance's backends, by its kind of device.
            instance::check_backends(
                instance,
                |key| self.value(key).cloned(),
                self.file_names_backends(instance),
                &context.backends,
            )?;
            // Workflow #429 R-3: `start_emulator` on only a discovery-bound instance.
            instance::check_start_emulator(
                instance,
                |key| self.value(key).cloned(),
                context.discovery_bound.as_ref(),
            )?;
        }
        Ok(())
    }

    /// #402 HS-1: whether the file layer names a backend of the instance whose registry id is
    /// `instance_id` (a device instance's entry names both, a fixture's neither).
    pub(crate) fn file_names_backends(&self, instance_id: &str) -> bool {
        [instance::TOUCH_BACKEND, instance::CAPTURE_BACKEND]
            .iter()
            .any(|member| {
                self.setting(&instance_key(instance_id, member))
                    .is_some_and(|setting| setting.file_value.is_some())
            })
    }

    /// The `host.config_overrides` rows of the instruction values in effect, in manifest order
    /// (§5.7).
    pub fn override_rows(&self) -> Vec<BTreeMap<String, FactScalar>> {
        self.settings
            .iter()
            .filter_map(|setting| {
                let instruction = setting.instruction.as_ref()?;
                let mut row = BTreeMap::from([
                    (
                        OVERRIDE_CONFIG_KEY.to_owned(),
                        FactScalar::String(setting.key.clone()),
                    ),
                    (
                        OVERRIDE_VALUE_JSON.to_owned(),
                        FactScalar::String(instruction.value_json.clone()),
                    ),
                    (
                        OVERRIDE_BASE_JSON.to_owned(),
                        FactScalar::String(instruction.base_json.clone()),
                    ),
                    (
                        OVERRIDE_BASE_SOURCE.to_owned(),
                        FactScalar::String(instruction.base_source.as_str().to_owned()),
                    ),
                    (
                        OVERRIDE_SET_UNIX_MS.to_owned(),
                        FactScalar::TimestampMs(instruction.stamp.set_unix_ms),
                    ),
                    (
                        OVERRIDE_SET_IN_OWNER_EPOCH.to_owned(),
                        FactScalar::String(instruction.stamp.set_in_owner_epoch.clone()),
                    ),
                    (
                        OVERRIDE_REQUEST_ID.to_owned(),
                        FactScalar::String(instruction.stamp.request_id.clone()),
                    ),
                ]);
                if let Some(channel) = instruction.stamp.channel {
                    row.insert(
                        OVERRIDE_CHANNEL.to_owned(),
                        FactScalar::String(channel.as_str().to_owned()),
                    );
                }
                Some(row)
            })
            .collect()
    }

    /// Workflow #429 R-4 (A.6 rule 2; register §1.239; since 0.12.36): the version token of the
    /// configuration in effect, the `config_version` that `SettingsConfigured` and the read points
    /// answer and the `expected_version` of the next `ConfigureSettings`. It is the first 63 bits
    /// of the SHA-256 of every key in effect in manifest order (its key, value, source and whether
    /// it is settable) followed by the `host.config_overrides` rows of the instruction values in
    /// effect (every field, the stamps included), each part length-prefixed. So two
    /// configurations have one token exactly when they hold the same values from the same sources
    /// over the same instruction rows: a committed change gives another token (its row's stamp at
    /// the least), and a start that restores the same rows over the same file layer gives the token
    /// the previous start ended with. It is opaque: equal or not is all it says, never an order,
    /// never a ledger position.
    pub fn version(&self) -> u64 {
        let mut digest = Sha256::new();
        digest.update(CONFIG_VERSION_DOMAIN);
        let parameters = self.manifest().parameters;
        put_count(&mut digest, parameters.len());
        for parameter in &parameters {
            put_text(&mut digest, &parameter.key);
            put_scalar(&mut digest, &parameter.value);
            put_text(&mut digest, parameter.source.as_str());
            digest.update([u8::from(parameter.settable)]);
        }
        let rows = self.override_rows();
        put_count(&mut digest, rows.len());
        for row in &rows {
            put_count(&mut digest, row.len());
            for (field, value) in row {
                put_text(&mut digest, field);
                put_scalar(&mut digest, value);
            }
        }
        let bytes = digest.finalize();
        let mut head = [0_u8; 8];
        head.copy_from_slice(&bytes[..8]);
        u64::from_be_bytes(head) & CONFIG_VERSION_MASK
    }

    /// Restores the instruction values of a recorded `host.config_overrides` at start
    /// (§5.6, §5.7, §12 question 3: the later change wins), and returns one note per value not
    /// restored as it was:
    ///
    /// - the key no longer exists, is no longer settable, or its value no longer fits:
    ///   dropped (`config_override_dropped`);
    /// - it overrode an explicit value and the file changed or removed that value, or it
    ///   overrode a default and the file names the key now: dropped
    ///   (`config_override_superseded`);
    /// - it overrode a default that changed while the file still does not name the key: kept,
    ///   with the new default as what it overrides (`config_override_base_changed`);
    /// - otherwise: kept as it was.
    ///
    /// Workflow #429 R-1: a key whose default is none that the file does not write is still a key
    /// of the configuration while its instance or section is, its base `null`; so a value set over
    /// it (`base_source` `default`, `base_json` `null`) is kept while the file still does not
    /// write the key and superseded once it does, and a value set over an explicit value the file
    /// no longer writes is superseded.
    ///
    /// The restored values then pass the whole-section check of their sections with this
    /// start's file layer (§5.3); a section that fails it drops every value restored into it
    /// (`config_override_dropped`). Before it, #402 HS-1: an instance's restored backends its
    /// backend check refuses are dropped together; Workflow #429 R-3: a restored `start_emulator`
    /// `true` of an instance `context` does not name as bound by discovery is dropped alone;
    /// Workflow #526 rest here: restored values that rest one device of several on two members with
    /// this start's file layer (its entries or its groups changed) are dropped, that group's
    /// `idle.rest_device_here` alone; fix round 3: so are those that rest one on a member beside
    /// `device_state.in_use_gate`, or, where the file itself rests it there, that key's. A record not
    /// of the shape this build writes is refused whole.
    pub fn restore(
        &mut self,
        rows: &[BTreeMap<String, FactScalar>],
        context: &CheckContext,
    ) -> Result<Vec<RestoreNote>, OverridesInvalid> {
        // A later malformed row can stop restoration after earlier rows have taken effect.
        // Section rechecks below use the full readers, never the silence projection.
        self.blackout = OnceLock::new();
        let mut seen = BTreeSet::new();
        let mut notes = Vec::new();
        let mut restored_sections = BTreeSet::new();
        for row in rows {
            let recorded = RecordedOverride::parse(row)?;
            if !seen.insert(recorded.config_key.clone()) {
                return Err(OverridesInvalid);
            }
            let note = |code| RestoreNote {
                note: code,
                config_key: recorded.config_key.clone(),
            };
            let Some(at) = self.setting_position(&recorded.config_key) else {
                notes.push(note(ConfigCode::ConfigOverrideDropped));
                continue;
            };
            let setting = &mut self.settings[at];
            // Workflow #429 R-2: a value no instruction may set does not fit the key either.
            let value = serde_json::from_str::<Value>(&recorded.value_json)
                .ok()
                .and_then(|value| {
                    parse_value(setting.row, &recorded.config_key, &value)
                        .ok()
                        .filter(|parsed| {
                            performance::pacing::check_instruction(&recorded.config_key, parsed)
                                .is_ok()
                        })
                        .map(|parsed| (parsed, canonical_json(&value)))
                });
            let (Some((value, value_json)), Some(current_json), true) = (
                value,
                setting.file_json(),
                setting.row.settable.is_settable(),
            ) else {
                notes.push(note(ConfigCode::ConfigOverrideDropped));
                continue;
            };
            let file_names_key = setting.file_source == ConfigParameterSource::Explicit;
            let base_json = match recorded.base_source {
                ConfigParameterSource::Explicit
                    if file_names_key && current_json == recorded.base_json =>
                {
                    recorded.base_json.clone()
                }
                ConfigParameterSource::Default if !file_names_key => {
                    if current_json != recorded.base_json {
                        notes.push(note(ConfigCode::ConfigOverrideBaseChanged));
                    }
                    current_json
                }
                _ => {
                    notes.push(note(ConfigCode::ConfigOverrideSuperseded));
                    continue;
                }
            };
            setting.instruction = Some(InstructionValue {
                value,
                value_json,
                base_json,
                base_source: recorded.base_source,
                stamp: recorded.stamp,
            });
            restored_sections.insert(config_parameter_section(&recorded.config_key).to_owned());
        }
        // #402 HS-1 (HS-M §3.8): an instance whose restored backends break its whole-instance
        // backend check with this start's file layer (its kind, the Nemu pair) drops both of them
        // (`config_override_dropped`) and nothing else; the section check below then sees the
        // instance's file-layer backends.
        let restored_backends = self
            .settings
            .iter()
            .filter(|setting| {
                setting.instruction.is_some() && instance::is_backend_row(setting.row)
            })
            .filter_map(|setting| setting.instance.clone())
            .collect::<BTreeSet<_>>();
        for instance_id in restored_backends {
            if instance::check_backends(
                &instance_id,
                |key| self.value(key).cloned(),
                self.file_names_backends(&instance_id),
                &context.backends,
            )
            .is_ok()
            {
                continue;
            }
            for member in [instance::TOUCH_BACKEND, instance::CAPTURE_BACKEND] {
                let key = instance_key(&instance_id, member);
                if let Some(setting) = self.settings.iter_mut().find(|setting| setting.key == key)
                    && setting.instruction.take().is_some()
                {
                    notes.retain(|note| note.config_key != key);
                    notes.push(RestoreNote {
                        note: ConfigCode::ConfigOverrideDropped,
                        config_key: key,
                    });
                }
            }
        }
        // Workflow #429 R-3 (register §1.272): a restored `start_emulator` `true` of an instance
        // this start's context does not name as bound by discovery (its entry is a fixture's, a
        // handset's or bound by its port now) no longer fits: that value alone is dropped
        // (`config_override_dropped`), and the section check below sees the instance's file
        // layer.
        let restored_starts = self
            .settings
            .iter()
            .filter(|setting| {
                setting.instruction.is_some() && instance::is_start_emulator_row(setting.row)
            })
            .filter_map(|setting| setting.instance.clone())
            .collect::<BTreeSet<_>>();
        for instance_id in restored_starts {
            if instance::check_start_emulator(
                &instance_id,
                |key| self.value(key).cloned(),
                context.discovery_bound.as_ref(),
            )
            .is_ok()
            {
                continue;
            }
            let key = instance_key(&instance_id, instance::START_EMULATOR);
            if let Some(setting) = self.settings.iter_mut().find(|setting| setting.key == key)
                && setting.instruction.take().is_some()
            {
                notes.retain(|note| note.config_key != key);
                notes.push(RestoreNote {
                    note: ConfigCode::ConfigOverrideDropped,
                    config_key: key,
                });
            }
        }
        // Workflow #526 rest here (`contracts/device-group.md`, "The member the device rests on"): a
        // group whose members the restored values and this start's file layer rest it on twice keeps
        // the file's word: its restored `idle.rest_device_here` values are dropped
        // (`config_override_dropped`) and nothing else; the file layer alone passed its check.
        let rested_twice = self
            .device_groups_of_several()
            .into_values()
            .filter(|members| self.rested_on(members).is_ok_and(|on| on.len() > 1))
            .flatten()
            .map(|member| instance_key(&member, idle::REST_DEVICE_HERE))
            .collect::<BTreeSet<_>>();
        self.drop_restored(&rested_twice, &mut notes);
        // Fix round 3: likewise a device rested on a member beside `device_state.in_use_gate` keeps the
        // file's word: the restored `idle.rest_device_here` goes, and, where the file itself rests the
        // device there, the restored gate.
        let beside_gate = self
            .rested_on_beside_use_gate()
            .unwrap_or_default()
            .iter()
            .map(|member| instance_key(member, idle::REST_DEVICE_HERE))
            .collect::<BTreeSet<_>>();
        self.drop_restored(&beside_gate, &mut notes);
        if self.check_rest_beside_use_gate().is_err() {
            let gate = BTreeSet::from([device_state::IN_USE_GATE.to_owned()]);
            self.drop_restored(&gate, &mut notes);
        }
        for section in restored_sections {
            if self
                .check_sections(&BTreeSet::from([section.clone()]), context)
                .is_ok()
            {
                continue;
            }
            for setting in &mut self.settings {
                if config_parameter_section(&setting.key) == section
                    && setting.instruction.take().is_some()
                {
                    notes.retain(|note| note.config_key != setting.key);
                    notes.push(RestoreNote {
                        note: ConfigCode::ConfigOverrideDropped,
                        config_key: setting.key.clone(),
                    });
                }
            }
        }
        self.drop_unset_unwritten();
        Ok(notes)
    }

    /// Workflow #526 rest here: the values a start restored for `keys` dropped, each with its one note
    /// (`config_override_dropped`).
    fn drop_restored(&mut self, keys: &BTreeSet<String>, notes: &mut Vec<RestoreNote>) {
        for setting in &mut self.settings {
            if keys.contains(&setting.key) && setting.instruction.take().is_some() {
                notes.retain(|note| note.config_key != setting.key);
                notes.push(RestoreNote {
                    note: ConfigCode::ConfigOverrideDropped,
                    config_key: setting.key.clone(),
                });
            }
        }
    }

    /// Workflow #429 R-1 (A.6 rule 4): the position of `key`'s setting. A key whose default is
    /// none that the file does not write gets a setting without a file value first, when the key
    /// table has it and its instance (a per-instance key) or its section (an exact key) is in the
    /// configuration; it goes among that instance's or section's keys at its key-table place,
    /// where the file layer would have put it. `None` for any other key not in the configuration.
    fn setting_position(&mut self, key: &str) -> Option<usize> {
        let slot = match self.key_slot(key) {
            Ok(slot) => return Some(self.first_by_key[slot]),
            Err(slot) => slot,
        };
        let (row, instance) = find_row(key)?;
        if row.default != DefaultSource::None {
            return None;
        }
        let section = config_parameter_section(key);
        let together = |setting: &Setting| match instance {
            Some(instance) => setting.instance.as_deref() == Some(instance),
            None => setting.instance.is_none() && config_parameter_section(&setting.key) == section,
        };
        let last = self.settings.iter().rposition(&together)?;
        let place = |row: &KeyRow| rows().position(|other| other.name == row.name);
        let at = self
            .settings
            .iter()
            .position(|setting| together(setting) && place(setting.row) > place(row))
            .unwrap_or(last + 1);
        self.settings.insert(
            at,
            Setting {
                key: key.to_owned(),
                row,
                instance: instance.map(str::to_owned),
                file_value: None,
                file_source: ConfigParameterSource::Default,
                instruction: None,
            },
        );
        for position in &mut self.first_by_key {
            if *position >= at {
                *position += 1;
            }
        }
        self.first_by_key.insert(slot, at);
        Some(at)
    }

    /// Workflow #429 R-1: forgets each setting of a key the file does not write that no
    /// instruction value sets any more; such a key is not in effect.
    fn drop_unset_unwritten(&mut self) {
        let before = self.settings.len();
        self.settings
            .retain(|setting| setting.file_value.is_some() || setting.instruction.is_some());
        if self.settings.len() != before {
            self.first_by_key = Self::index_settings(&self.settings);
        }
    }
}

/// Workflow #429 R-4: the first bytes of the configuration version's digest, so that no other
/// digest of the same bytes is read as one.
const CONFIG_VERSION_DOMAIN: &[u8] = b"actingcommand.config_version.v1\n";
/// Workflow #429 R-4: the token keeps 63 bits, so it is a non-negative integer of every outcome
/// value and JSON reader (`current_version` is an outcome `integer`).
const CONFIG_VERSION_MASK: u64 = u64::MAX >> 1;

/// Workflow #429 R-4: a count of the version's digest, as eight bytes.
fn put_count(digest: &mut Sha256, count: usize) {
    digest.update(u64::try_from(count).unwrap_or(u64::MAX).to_be_bytes());
}

/// Workflow #429 R-4: a text of the version's digest, its byte length first.
fn put_text(digest: &mut Sha256, text: &str) {
    put_count(digest, text.len());
    digest.update(text.as_bytes());
}

/// Workflow #429 R-4: a scalar of the version's digest, its kind first.
fn put_scalar(digest: &mut Sha256, value: &FactScalar) {
    match value {
        FactScalar::Boolean(value) => digest.update([1, u8::from(*value)]),
        FactScalar::Integer(value) => {
            digest.update([2]);
            digest.update(value.to_be_bytes());
        }
        FactScalar::String(value) => {
            digest.update([3]);
            put_text(digest, value);
        }
        FactScalar::TimestampMs(value) => {
            digest.update([4]);
            digest.update(value.to_be_bytes());
        }
        FactScalar::DurationMs(value) => {
            digest.update([5]);
            digest.update(value.to_be_bytes());
        }
    }
}

/// What an instruction value overrode, as a row records it: `explicit` when the file named the
/// key, `default` for every other file-layer source (the restore rule tells only these two
/// apart, §12 question 3).
fn base_source(file_source: ConfigParameterSource) -> ConfigParameterSource {
    match file_source {
        ConfigParameterSource::Explicit => ConfigParameterSource::Explicit,
        ConfigParameterSource::Default
        | ConfigParameterSource::Discovered
        | ConfigParameterSource::Instruction => ConfigParameterSource::Default,
    }
}

/// #428 SCHED-C1e (`contracts/scheduling/README.md`, "Lines for one instance", *Checks*): when
/// `key` is an instance's `scheduling.pool_lines`, each pool its value in `config` names is one of
/// the pools `valued` gives that instance (by registry id; an instance it does not name has none);
/// otherwise `config_value_invalid` (`section_check`) for the key, with the JSON pointer of the
/// first such pool in the value (`/<pool id>`), which names it. Any other key passes.
fn check_valued_pools(
    config: &EffectiveConfig,
    key: &str,
    valued: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), ConfigFailure> {
    let Some((row, Some(instance))) = find_row(key) else {
        return Ok(());
    };
    if row.name != KeyName::PerInstance(scheduling::INSTANCE_POOL_LINES) {
        return Ok(());
    }
    let given = valued.get(instance);
    match config
        .pool_lines(instance)?
        .into_keys()
        .find(|pool_id| !given.is_some_and(|pools| pools.contains(pool_id)))
    {
        Some(pool_id) => Err(
            ConfigFailure::invalid_value(key, ConfigValueProblem::SectionCheck)
                .with_pointer(format!("/{pool_id}")),
        ),
        None => Ok(()),
    }
}

/// One recorded `host.config_overrides` row. Workflow #429 R-1: the row parser is unchanged since
/// 0.12.30, so the rollback test reads the rows R-1 writes with it as 0.12.30 does.
pub(crate) struct RecordedOverride {
    config_key: String,
    value_json: String,
    base_json: String,
    base_source: ConfigParameterSource,
    stamp: InstructionStamp,
}

impl RecordedOverride {
    pub(crate) fn parse(row: &BTreeMap<String, FactScalar>) -> Result<Self, OverridesInvalid> {
        const FIELDS: [&str; 8] = [
            OVERRIDE_CONFIG_KEY,
            OVERRIDE_VALUE_JSON,
            OVERRIDE_BASE_JSON,
            OVERRIDE_BASE_SOURCE,
            OVERRIDE_SET_UNIX_MS,
            OVERRIDE_SET_IN_OWNER_EPOCH,
            OVERRIDE_REQUEST_ID,
            OVERRIDE_CHANNEL,
        ];
        if row.keys().any(|field| !FIELDS.contains(&field.as_str())) {
            return Err(OverridesInvalid);
        }
        let text = |field: &str| match row.get(field) {
            Some(FactScalar::String(text)) => Ok(text.clone()),
            _ => Err(OverridesInvalid),
        };
        let base_source = match text(OVERRIDE_BASE_SOURCE)?.as_str() {
            source if source == ConfigParameterSource::Explicit.as_str() => {
                ConfigParameterSource::Explicit
            }
            source if source == ConfigParameterSource::Default.as_str() => {
                ConfigParameterSource::Default
            }
            _ => return Err(OverridesInvalid),
        };
        let set_unix_ms = match row.get(OVERRIDE_SET_UNIX_MS) {
            Some(FactScalar::TimestampMs(at)) => *at,
            _ => return Err(OverridesInvalid),
        };
        let channel = match row.get(OVERRIDE_CHANNEL) {
            None => None,
            Some(FactScalar::String(channel)) => Some(
                serde_json::from_value::<actingcommand_contract::RuntimeChannel>(Value::String(
                    channel.clone(),
                ))
                .map_err(|_| OverridesInvalid)?,
            ),
            Some(_) => return Err(OverridesInvalid),
        };
        // A key is a configuration key's spelling, the type of the outcome key `config_key`.
        let config_key = text(OVERRIDE_CONFIG_KEY)?;
        if config_key.is_empty()
            || !config_key.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'_' | b'.' | b':' | b'-')
            })
        {
            return Err(OverridesInvalid);
        }
        Ok(Self {
            config_key,
            value_json: text(OVERRIDE_VALUE_JSON)?,
            base_json: text(OVERRIDE_BASE_JSON)?,
            base_source,
            stamp: InstructionStamp {
                set_unix_ms,
                set_in_owner_epoch: text(OVERRIDE_SET_IN_OWNER_EPOCH)?,
                request_id: text(OVERRIDE_REQUEST_ID)?,
                channel,
            },
        })
    }
}
