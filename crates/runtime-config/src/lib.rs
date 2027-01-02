// SPDX-License-Identifier: AGPL-3.0-only

//! The Runtime's shared configuration mechanism (Workflow #387 D1b, frozen model v1.2 §5).
//!
//! - The key table: one row per configuration key with its file location, type, range, default
//!   source, whether an instruction may change it while the Runtime runs, its reader and since
//!   when (§5.5). One file per section (§5.1).
//! - The defaults file `actingd.defaults.json`, compiled in (§5.2).
//! - The file layer of the rows this crate resolves: defaults ⊕ file, a list replaced whole
//!   (§5.3).
//! - The configuration in effect: the file layer ⊕ instruction values, changed by
//!   `ConfigureSettings` (all changes or none) and restored at start (§5.6, §5.7, §12 question 3).
//! - The sections (D1c): `recovery_ladder` (§3, §4, §7), `host_claims` (§4.3) and
//!   `standard_packs` (Workflow #373 NAV-6, moved here); `performance` (Workflow #385 P-c, PERF
//!   §10; Workflow #429 R-2 adds `performance.presets` and the current preset,
//!   [`performance::presets`]); `scheduling` (Workflow #386 SR-1, with Workflow #405's random
//!   delay and Workflow #411
//!   B15 R3's remedy keys);
//!   `ledger_observer` (Workflow #383 AO-1, `contracts/ledger-observer.md` §15); the two Lab
//!   options `lab_module_authoring` and `lab_module_debugging` (Workflow #389 U-2); `device_link`
//!   (Workflow #398 RD-2, model-398 §4.6); `device_state` (Workflow #398 RD-5b, model-398 §7.8);
//!   `startup_discovery` (Workflow #390 DISC-1); `touch` (Workflow #406 T12);
//!   `emulator_control` (#411 A50; emu-watch adds the emulator watch's keys, #503 MEM the
//!   automatic starts' commit reserve and spacing, #503 MEM-R the relief line under it and its
//!   confirm time, #503 MEM-4 the share of the emulators just started, #503 EMU-UNSTOP the switch
//!   of the end of an instance's own emulator process); `emulator_host` (Workflow #511 HOSTDESK-2: the desktop the emulator host
//!   program's next start belongs on, the background desktop's name, and how long a second read
//!   takes to confirm a service running twice); `watchdog` (#411
//!   A66, read by the watchdog and `actingctl` from the configuration file,
//!   [`watchdog::start_window_ms`]); `execution` (PERF-B1, Workflow #407 B1: the kernel's
//!   capture cadence); `artifact_store` (Workflow #407 PF-1: how many bytes of a stream one
//!   capacity decision covers); `storage` (since 0.12.206: what a person's ledger holds go by; and
//!   #285 S12: how often the Runtime reads how much it stores,
//!   and the two lines it warns at); `idle` (IDLE-1, Alice's ruling 41: the idle action of an instance
//!   with
//!   no task soon, also per instance); `display_safe_area` (Workflow #392 DA-4b-D, Alice's
//!   ruling 69: the declared safe areas' directory and each instance's device model); `install`
//!   (Workflow #421 INST-1, read by `actingctl install` from the configuration file,
//!   [`install::settings`]); `host` (RB-2, Alice's ruling of 2026-10-29: the memory and I/O
//!   priority actingd gives its own process at start); `adb_gate` (since 0.12.195: the port of the
//!   adb server the Runtime and its programs use, read by the Lab and the deploy check from the
//!   configuration document, [`adb_gate::server_port`]; since 0.12.197: and the rules of the adb gate
//!   before it, read by the watchdog there too, [`adb_gate::of_file`]); `store_foreground` (STORE-FG-2: the store
//!   applications a store update package may tap in, only from the configuration file);
//!   `live_view` (the console's live view, S2: how many views may be open, the frames a second
//!   each performance level allows them and the original tier's largest picture; S6: the stream
//!   the Runtime manages for them, for whose device, its rates, its next try and its linger; since
//!   0.12.206: how long a window that took the device over keeps it, how old a picture a person
//!   may act on, and what a press on the live video itself goes by);
//!   `agent_wake` (Workflow #432 AGT-1a: the Runtime's messages to registered channels, whole or
//!   absent, with no default anywhere); `external_runners` (Workflow #501 S2: the programs an
//!   external step may run, with the digests of their files, only from the configuration file;
//!   the one section whose files this crate reads, read-only, [`ExternalRunners::unavailable`]
//!   and [`ExternalRunners::recheck`]).
//!
//! - Workflow #429 R-4 (since 0.12.36): the settings' version ([`EffectiveConfig::version`]), the
//!   token `ConfigureSettings.expected_version` compares, and the console's tiers of the keys
//!   ([`ui_tier()`]).
//! - #402 HS-1 (since 0.12.39): each instance's `touch_backend` and `capture_backend` rows, read
//!   only until HS-2, and their whole-instance check, whose backends of each kind of device the
//!   caller fills in ([`CheckContext::with_backends`], [`BackendKindRules`]).
//! - #402 HS-2 (since 0.12.39): both rows settable; the host switches the instance's backends
//!   when an instruction changes them ([`backend_switch_instance`]).
//! - Workflow #429 R-3 (since 0.12.39): each instance's `start_emulator` settable, `true` only on
//!   an instance bound by discovery, as the caller names them
//!   ([`CheckContext::with_discovery_bound`]).
//! - Workflow #429 BX-1 (since 0.12.39), a client surface: a blackout entry's parser and shape
//!   ([`BlackoutListKey`], [`BlackoutEntry::parse`], [`BlackoutEntry::parse_list`],
//!   [`BlackoutEntry::to_json`], [`BlackoutEntry::list_json`]), with which the console builds and
//!   checks the entries it sends through `ConfigureSettings`.
//! - #428 SCHED-C1e (register §1.299 SC1-12, since 0.12.54): each instance's own pool lines
//!   (`instance.<instance id>.scheduling.pool_lines`, [`EffectiveConfig::pool_lines`]); an
//!   instruction names only pools the active generation gives the instance with a declared
//!   valuation, as the caller names them ([`CheckContext::with_valued_pools`]).
//!
//! actingd reads the files and hands the assembled manifest to the host; the host applies
//! instructions through this crate. It depends on the contract only (§5.1).

#![forbid(unsafe_code)]

// ACT-1, ACT-2 (Workflow #407): `execution.action_gap.*`, how a step goes on after its input.
pub mod action_gap;
// Since 0.12.195: `adb_gate.*`, the adb server the Runtime and its programs use, and since 0.12.197
// what the gate before it judges by.
pub mod adb_gate;
// Workflow #432 AGT-1a: `agent_wake.*`, whole or absent; no section, no keys and no rows.
pub mod agent_wake;
// Workflow #513: `capacity_thresholds.*` in effect, which an instruction may change.
pub mod capacity_thresholds;
mod codes;
mod defaults;
// Workflow #437 MAPP-1: an instance entry's `device_group` and the device-level actions a member
// of a group of several may not turn on.
pub mod device_group;
pub mod device_link;
pub mod device_state;
// Workflow #392 DA-2b-B: an instance's own display layout rule, `instance.<id>.display_layout.*`.
pub mod display_layout;
pub mod display_safe_area;
mod effective;
pub mod emulator_control;
// Workflow #511 HOSTDESK-2: `emulator_host.*`, where the emulator host program belongs.
pub mod emulator_host;
pub mod execution;
mod existing;
// Workflow #501 S2: `external_runners`, the programs an external step may run on this machine.
pub mod external_runners;
pub mod frame_retention;
// Workflow #407 PF-1: `artifact_store.*`, how many bytes of a stream one capacity decision covers.
pub mod artifact_store;
// RB-2: `host.*`, the memory and I/O priority actingd gives its own process at start.
pub mod host;
mod host_claims;
pub mod idle;
// Workflow #421 INST-1: `install.*`, read by `actingctl install` from the configuration file.
pub mod install;
mod instance;
pub mod lab_module;
pub mod ledger_observer;
// The console's live view, S2: `live_view.*`, the bounds of the console's live views.
pub mod live_view;
pub mod performance;
pub mod recovery_ladder;
mod resolve;
// External runners R1: when two folders of `external_runners` are one copy of a program.
mod runner_home;
pub mod scheduling;
mod standard_packs;
pub mod startup_discovery;
// #285 S12: `storage.*`, how often the Runtime reads how much it stores, and when it warns; and since
// 0.12.206 what its ledger holds go by.
pub mod storage;
// STORE-FG-2: `store_foreground.*`, the store applications a store update package may tap in.
pub mod store_foreground;
mod table;
pub mod touch;
// Workflow #429 R-4: the console's three tiers of the keys.
mod ui_tier;
mod value;
pub mod watchdog;

pub use action_gap::{ActionGapConfig, ActionGapFile, ActionGapKind, ActionGapMode};
pub use adb_gate::AdbGateFile;
pub use agent_wake::{AgentWakeConfig, AgentWakeFile};
pub use codes::{ConfigCode, ConfigValueProblem};
pub use defaults::{
    DefaultsFile, DefaultsInvalid, SHIPPED_DEFAULTS, sha256_text, shipped_defaults_sha256,
};
pub use device_group::{DEVICE_GROUP, DeviceAction};
pub use device_link::{DeviceLinkConfig, DeviceLinkFile, OfflineAction};
pub use device_state::{
    AsleepScreenAction, DeviceStateConfig, DeviceStateFile, KeyguardInsecureAction, ThermalLevel,
};
pub use display_layout::{
    InstanceCalibratedRule, InstanceDisplayCalibrationFile, InstanceDisplayLayoutFile,
    InstanceDisplayLayoutScaleFile, InstanceDisplayRule, InstanceDisplaySetting,
};
pub use display_safe_area::{
    DisplaySafeAreaConfig, DisplaySafeAreaFile, InstanceDisplaySafeAreaFile,
};
pub use effective::{
    AppliedSettings, CheckContext, ConfigFailure, DeviceBounds, EffectiveConfig, InstructionStamp,
    InstructionValue, OVERRIDE_BASE_JSON, OVERRIDE_BASE_SOURCE, OVERRIDE_CHANNEL,
    OVERRIDE_CONFIG_KEY, OVERRIDE_REQUEST_ID, OVERRIDE_SET_IN_OWNER_EPOCH, OVERRIDE_SET_UNIX_MS,
    OVERRIDE_VALUE_JSON, OverridesInvalid, RestoreNote,
};
pub use emulator_control::{
    END_UNSTOPPABLE_INSTANCE as EMULATOR_END_UNSTOPPABLE_INSTANCE, EmulatorControlFile,
    EmulatorStartGateConfig, EmulatorWatchConfig,
    RESTART_EXIT_WAIT_MAX_MS as EMULATOR_RESTART_EXIT_WAIT_MAX_MS,
    RESTART_EXIT_WAIT_MS as EMULATOR_RESTART_EXIT_WAIT_MS,
};
pub use emulator_host::{EmulatorHostConfig, EmulatorHostFile};
pub use execution::{
    CaptureCadenceConfig, ExecutionCaptureFile, ExecutionFile, InstanceExecutionCaptureFile,
    InstanceExecutionFile, LoadingFile, LoadingModeConfig, ScanFile, SmoothedRetryFile,
};
pub use external_runners::{
    DeviceAccess, EXTERNAL_RUNNERS, ExternalRunner, ExternalRunners, HOME_PLACEHOLDER, OneCopy,
    ProbeLevel, RunnerDescription, RunnerFile, RunnerPart, RunnerProbe, RunnerRefusal,
    VerifiedRunner, adb_guard, home_in_text, listed_sha256, listed_tool, names_another_folder,
    names_folder_left, path_in_home, runner_home_valid,
};
pub use host::{HostFile, HostProcessConfig, ProcessPriorityLevel};
pub use host_claims::{HostClaimsFile, RENEWAL_SLACK_MS, RUN_END_GRACE_MS};
pub use idle::{AutoGaps, IdleAction, IdleConfig, IdleFile, InstanceIdleFile, RestDeviceHere};
pub use instance::{
    BackendKindRules, CAPTURE_BACKEND, CAPTURE_BACKEND_TOKENS, DEVICE_KIND, DEVICE_KIND_TOKENS,
    DEVICE_SYSTEM, DEVICE_SYSTEM_TOKENS, DeviceBackends, HANDSET as DEVICE_KIND_HANDSET,
    RECOGNITION_PACKAGE, RECOVERY_LADDER_PROFILE, START_EMULATOR, START_PAUSED, STUCK_RECOVERY,
    STUCK_RECOVERY_COOLDOWN_SECS, TOUCH_BACKEND, TOUCH_BACKEND_TOKENS, backend_switch_instance,
};
pub use ledger_observer::{CaptureTiers, LedgerObserverConfig, LedgerObserverFile};
pub use live_view::{
    LiveViewConfig, LiveViewControlSettings, LiveViewDisplayStream, LiveViewFile, LiveViewLevelFps,
};
pub use performance::PerformanceFile;
pub use recovery_ladder::{
    AlreadyRunning, BurstWindow, BusyConfig, BusyOutcomeConfig, BusyScreenConfig, CodePattern,
    CooldownOpensOn, DirectRuns, EntryUnavailable, FenceRecheckConfig, HoldConfig, LadderConfig,
    LadderProfile, LadderRules, MatchedBy, OnExhausted, PreparationSuperseded, RecoveryLadderFile,
    RungConfig, StartBeyondProfile, TriggerItem, TriggerVerdict, ladder_class_of,
};
pub use resolve::{file_value, member, render_parameters};
pub use scheduling::{
    BlackoutConfig, BlackoutEntry, BlackoutListKey, BlackoutWindow, CostCommitConfig,
    EvaluationRetryConfig, ExpectedRuntimeConfig, FactRefreshConfig, FeatureLockConfig,
    InstancePoolLineSet, InstanceSchedulingFile, PacingStage, PackAdmissionConfig, PoolLineValue,
    QuietHorizon, RandomDelay, RealtimeRunOutConfig, RemedyChoiceRow, RemedyConfig, RerunConfig,
    RerunExpiry, SchedulingConfig, SchedulingFile, TaskHeldConfig, UnavailableProbeConfig,
};
pub use standard_packs::{
    CACHED_GENERATIONS as STANDARD_PACKS_CACHED_GENERATIONS,
    CHECK_INTERVAL_MS as STANDARD_PACKS_CHECK_INTERVAL_MS, ROOT as STANDARD_PACKS_ROOT,
    StandardPackWorkbenchConfig, StandardPacksDefaultsFile, StandardPacksFile,
};
pub use startup_discovery::{StartupDiscoveryConfig, StartupDiscoveryFile};
pub use storage::{StorageConfig, StorageFile, StorageLedgerHolds};
pub use store_foreground::{StoreForegroundConfig, StoreForegroundFile};
pub use table::{
    DefaultSource, FilePath, INSTANCE_SECTION, KeyName, KeyRange, KeyRow, NotSettable, Settable,
    ValueType, assembly_rows, find_row, instance_key, mechanism_rows, rows,
};
pub use touch::{TouchConfig, TouchFile};
pub use ui_tier::{MAX_ADVANCED_KEYS, UI_TIERS, UiTier, ui_tier};
pub use value::{canonical_json, parse_value, scalar_json};

/// Annotates the rows the start-up assembly built with whether an instruction may change them
/// (§5.5 `settable`); a key the key table does not have is `config_key_unknown`.
pub fn annotate_settable(
    parameters: &mut [actingcommand_contract::ConfigParameter],
) -> Result<(), ConfigFailure> {
    for parameter in parameters {
        let (row, _) = find_row(&parameter.key).ok_or_else(|| {
            ConfigFailure::new(ConfigCode::ConfigKeyUnknown, parameter.key.clone())
        })?;
        parameter.settable = row.settable.is_settable();
    }
    Ok(())
}

// Workflow #398 RD-2.
#[cfg(test)]
mod device_link_tests;
// Workflow #398 RD-5b.
#[cfg(test)]
mod device_state_tests;
// SCH-M ED-1.
#[cfg(test)]
mod ed1_tests;
// IDLE-1.
#[cfg(test)]
mod idle1_tests;
// IDLE-2: `idle.action` `auto` and its two thresholds.
#[cfg(test)]
mod idle2_auto_tests;
#[cfg(test)]
mod ladder_tests;
// Workflow #383 AO-1.
#[cfg(test)]
mod ledger_observer_tests;
// Workflow #386 SR-1.
#[cfg(test)]
mod perf_tests;
// Workflow #429 R-1.
#[cfg(test)]
mod r1_tests;
// Workflow #429 R-2.
#[cfg(test)]
mod r2_tests;
// Workflow #429 R-4.
#[cfg(test)]
mod r4_tests;
// Workflow #398 RD-4.
#[cfg(test)]
mod rd4_tests;
#[cfg(test)]
mod scheduling_tests;
// Workflow #386 SR-4a1.
#[cfg(test)]
mod sr4a1_tests;
#[cfg(test)]
mod tests;
// Workflow #406 T12.
#[cfg(test)]
mod touch_tests;

// #411 B37 (A35-S1, host key 137): the busy hold's configuration keys.
#[cfg(test)]
mod gate_411_b37;

// PERF-B1 (Workflow #407 B1): the `execution.capture` keys.
#[cfg(test)]
mod gate_407_b1;

// STILL-1 (Workflow #407, register §1.249): the still limit's key, off by default and per instance.
#[cfg(test)]
mod gate_still1;

// #479 TPL-ALLOW: the template allowance's key, per instance only, none by default.
#[cfg(test)]
mod gate_479_tpl_allow;

// #503 MEM-4: the start gate's two keys of the share of the emulators just started.
#[cfg(test)]
mod gate_503_mem4;

// #503 MEM-5: the two keys of the physical memory an automatic start waits for, and the spacing's
// default.
#[cfg(test)]
mod gate_503_mem5;

// #503 EMU-UNSTOP: the switch of the end of an instance's own emulator process.
#[cfg(test)]
mod gate_503_emu_unstop;

// Workflow #392 DA-2b-B: an instance's display layout rule, per instance only, none by default.
#[cfg(test)]
mod gate_392_da2b_b;

// Workflow #392 DA-V: an instance's template variants, per instance only, none by default.
#[cfg(test)]
mod gate_392_da_v;

// Workflow #392 RM-1: the switch of the second comparison on a resampled frame, on by default.
#[cfg(test)]
mod gate_392_rm1;

// SCAN-MEASURED: the margin a select's scan takes its later viewports' need at, 1500 by default.
#[cfg(test)]
mod gate_scan_measured;

// Workflow #522 S1: an instance's rule that gives its factor, `display_layout.scale.factor_milli`.
#[cfg(test)]
mod gate_522_s1;

// Workflow #522 C2b: an instance's rule by `calibrated` and `display_layout.calibration.generation`.
#[cfg(test)]
mod gate_522_c2b;

// Workflow #515 INSTANCE-FACTS: each instance's rows are a fact of their own; an instruction
// records again only the facts whose rows it changes.
#[cfg(test)]
mod gate_515_instance_facts;

// ACT-1, ACT-2 (Workflow #407, register §1.250): the `execution.action_gap` keys.
#[cfg(test)]
mod gate_act2;

// LOAD-3 (Workflow #407, register §1.260): `execution.loading.mode`, off by default and per
// instance.
#[cfg(test)]
mod gate_load3;

// #422 LN-7c Q: the evidence-frame rule's age and the frame queries' pace and chunk.
#[cfg(test)]
mod gate_ln7c_q;

// The frame cleaner's age for the diagnostic JSON objects of ended runs, none by default.
#[cfg(test)]
mod gate_diag_evict;

// Workflow #513: the dedup switches, the capacity thresholds and the sampling period, settable.
#[cfg(test)]
mod gate_513_hot2;

// STORE-FG-2 (T10): the `store_foreground` section's key.
#[cfg(test)]
mod gate_store_fg2;

// #285 S12: the `storage` section's keys and the wake rules' kind `storage_low`.
#[cfg(test)]
mod gate_285_s12;

// Workflow #285: what the ledger holds go by, the `storage.ledger_holds` keys.
#[cfg(test)]
mod gate_285_r6;

// The console's live view, S6: the `live_view.display_stream` keys.
#[cfg(test)]
mod gate_live_view_s6;

// Window control's times and its pictures' ages: the `live_view.control` keys.
#[cfg(test)]
mod gate_live_view_control;

// Workflow #526 A1: the value `return_home` of `idle.action`.
#[cfg(test)]
mod gate_526_a1;

// Workflow #526 A3a: a device group's member takes `return_home` as it takes `none`, and is
// refused `close_app`, `auto` and `stop_emulator` as before.
#[cfg(test)]
mod gate_526_a3a;

// Workflow #526 standby: an instance's standby package, per instance only, none by default.
#[cfg(test)]
mod gate_526_standby;

// Workflow #526 rest here: a device of several rests on one member at most.
#[cfg(test)]
mod gate_526_standby_here;

// SS-4 (register §1.231, test 5): the no-progress switch, on by default and per instance.
#[cfg(test)]
mod gate_ss4;

// Workflow #522 BOOK-B4a-3: the resource book switch, off by default and per instance.
#[cfg(test)]
mod gate_522_book_b4a;

// Workflow #522 BOOK-B4b-4b: the second resource book switch, off by default and nothing alone.
#[cfg(test)]
mod gate_522_book_b4b4b;

// A realtime takeover handed over: how long its battle runs out, the looks at it and the rounds that
// press its resume.
#[cfg(test)]
mod gate_realtime_hand_over;

// Workflow #432 AGT-1a: the `agent_wake` section's checks and settable keys.
#[cfg(test)]
mod gate_agt_1a;

// Workflow #432 AGT-2b: the shape of a daily summary rule.
#[cfg(test)]
mod gate_agt_2b;

// Since 0.12.205: a wake rule's kinds of what went wrong.
#[cfg(test)]
mod gate_agt_3;

// #402 HS-1 (register §1.267): the two backend rows and the whole-instance backend check.
#[cfg(test)]
mod gate_hs1;

// Workflow #429 R-3 (register §1.272): `start_emulator` settable, on a discovery-bound instance.
#[cfg(test)]
mod gate_r3;

// Workflow #429 BX-1 (register §1.273): the blackout entry's parser and shape for clients.
#[cfg(test)]
mod gate_bx1;

// #428 SCHED-C1e (register §1.299 SC1-12): each instance's own pool lines, their checks, the
// instruction's valued pools and the restore at start.
#[cfg(test)]
mod gate_sched_c1e;

// Workflow #437 MAPP-1 (register §1.328): the `device_group` row and the instruction rule of a
// member of a group of several.
#[cfg(test)]
mod gate_mapp1;
