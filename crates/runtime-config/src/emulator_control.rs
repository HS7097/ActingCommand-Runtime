// SPDX-License-Identifier: AGPL-3.0-only

//! The `emulator_control` section (#411 A50; `contracts/v012-register.md` §1.158): how the
//! Runtime's emulator control behaves around the vendor's commands.
//!
//! - `restart_exit_wait_ms`: how long a restart (an operator's, or the ladder's emulator-restart
//!   rung) whose Stop's readiness wait expired waits for the emulator status to read the old VM
//!   stopped before it launches; still running at the bound, the restart fails and launches
//!   nothing.
//!
//! Host-wide; read at every restart, so an instruction may change it while the Runtime runs. Its
//! default lives in the defaults file. A value outside its range is `config_value_invalid`
//! (`out_of_range`) at start, in `check-config` and in an instruction.
//!
//! emu-watch (Alice's ruling 35: starting the emulators belongs to the Runtime; review item 5)
//! adds the emulator watch's keys:
//!
//! - `watch_enabled` (default `true`): whether the Runtime polls the emulator status of its
//!   discovery-bound instances;
//! - `watch_interval_ms` (default 60 000): the time between two polls;
//! - `restart_attempts` (default 3) and `restart_window_ms` (default 30 min): at most that many
//!   starts of one instance's stopped emulator by the watch within that window.
//!
//! The watch reads them at every tick, so an instruction may change each while the Runtime runs.
//!
//! #503 MEM (`contracts/emulator-control.md`, "Commit headroom and spacing"; register §1.556;
//! `actingd-config` revision 36) adds the start gate of the automatic emulator starts:
//!
//! - `start_commit_reserve_bytes` (default 17 179 869 184, 16 GiB; `0` turns the headroom check
//!   off): an automatic start whose turn has come waits while the host's available commit is below
//!   it;
//! - `start_spacing_ms` (default 120 000 since 0.12.190, 30 000 before; `0..=600000`, `0` no
//!   spacing): an automatic start waits until this long after the latest emulator Start of any kind
//!   returned.
//!
//! The claim that holds the start turn reads both at every tick of its wait, so an instruction
//! changes each while the Runtime runs. No per-instance form.
//!
//! #503 MEM-R (`contracts/emulator-control.md`, "Relief below the start gate"; register §1.561;
//! `actingd-config` revision 37) adds the relief line under the reserve:
//!
//! - `relief_commit_bytes` (default 6 442 450 944, 6 GiB; `0` turns relief off): when the host's
//!   available commit has stayed below the line in effect (the lesser of this key and
//!   `start_commit_reserve_bytes`; relief is off while either is `0`) at every sample for
//!   `relief_confirm_ms`, the Runtime stops one emulator that runs nothing, by the idle plan's stop;
//! - `relief_confirm_ms` (default 30 000; `0..=600000`): how long.
//!
//! The performance monitor's sample reads both at every sample, so an instruction changes each
//! while the Runtime runs. No per-instance form.
//!
//! #503 MEM-4 (`contracts/emulator-control.md`, "Commit headroom and spacing"; `actingd-config`
//! revision 41) adds the share of the emulators just started to the start gate's reserve:
//!
//! - `start_ramp_ms` (default 300 000; `0..=3600000`, `0` counts none): how long after an
//!   emulator's Start of any kind returned the gate still counts it, unless a Stop has returned it
//!   stopped (a failed Stop leaves it counted);
//! - `start_ramp_reserve_bytes` (default 6 442 450 944, 6 GiB; `0` adds none): what the gate adds
//!   to `start_commit_reserve_bytes` for each emulator it counts, of another instance than the
//!   asker's.
//!
//! The gate reads both at every ask, as the other two; either `0`, or the reserve `0`, turns the
//! share off. No per-instance form.
//!
//! #503 EMU-UNSTOP (`contracts/emulator-control.md`, "Restart"; `actingd-config` revision 43) adds
//! the end of an instance's own emulator process that the vendor's stop could not stop:
//!
//! - `end_unstoppable_instance` (default `true`): a restart whose old emulator still runs at
//!   `restart_exit_wait_ms` ends the instance's one own emulator process and waits again, and every
//!   Stop reads the instance's own processes first; `false` leaves both out, as before 0.12.128.
//!   EMU-HANG H1 (0.12.139; the coordinator's rulings of 12-06): an automatic single Stop (the idle
//!   action's `stop_emulator`, relief's among them) whose readiness wait expired waits and ends the
//!   same way; with `false` it still waits, ends nothing, and fails with `unread`. A person's, an
//!   agent's or the Lab's single `stop` never ends a process.
//!
//! Read at every Stop and at every such restart or automatic Stop, so an instruction changes it
//! while the Runtime runs. No per-instance form.
//!
//! #503 MEM-5 (`contracts/emulator-control.md`, "Physical memory"; `actingd-config` revision 66)
//! adds the physical memory an automatic start waits for:
//!
//! - `start_memory_reserve_bytes` (default 10 737 418 240, 10 GiB; `0` checks nothing and reads
//!   nothing): an automatic start whose turn has come, the commit and the spacing letting it go on,
//!   waits while the host's available physical memory is below it;
//! - `start_memory_wait_ms` (default 600 000; `1000..=3600000`): how long at most; then the start
//!   goes on all the same. No `0`: the wait always has an end, and `start_memory_reserve_bytes` `0`
//!   is what turns the check off.
//!
//! The claim that holds the start turn reads both at every tick of its wait, as the gate's others.
//! The ladder's emulator-restart rung is not held by them. No per-instance form.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType};
use actingcommand_contract::FactScalar;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "emulator_control";
/// How long a restart waits for its old VM to exit before it launches, in milliseconds.
pub const RESTART_EXIT_WAIT_MS: &str = "emulator_control.restart_exit_wait_ms";
/// emu-watch: whether the Runtime polls the emulator status of its discovery-bound instances.
pub const WATCH_ENABLED: &str = "emulator_control.watch_enabled";
/// emu-watch: the time between two polls of the emulator status, in milliseconds.
pub const WATCH_INTERVAL_MS: &str = "emulator_control.watch_interval_ms";
/// emu-watch: the most starts of one instance's stopped emulator by the watch within
/// `restart_window_ms`.
pub const RESTART_ATTEMPTS: &str = "emulator_control.restart_attempts";
/// emu-watch: the window `restart_attempts` counts in, in milliseconds.
pub const RESTART_WINDOW_MS: &str = "emulator_control.restart_window_ms";
/// #503 MEM: the commit, in bytes, the host must have available before an automatic emulator start
/// goes on; `0` checks nothing.
pub const START_COMMIT_RESERVE_BYTES: &str = "emulator_control.start_commit_reserve_bytes";
/// #503 MEM: how long after the latest emulator Start of any kind returned an automatic start may
/// go on, in milliseconds; `0` spaces nothing.
pub const START_SPACING_MS: &str = "emulator_control.start_spacing_ms";
/// #503 MEM-R: the relief line, in bytes: below the lesser of it and the reserve for the confirm
/// time, the Runtime stops one emulator that runs nothing; `0` turns relief off.
pub const RELIEF_COMMIT_BYTES: &str = "emulator_control.relief_commit_bytes";
/// #503 MEM-R: how long the available commit stays below the relief line at every sample before
/// relief acts, in milliseconds.
pub const RELIEF_CONFIRM_MS: &str = "emulator_control.relief_confirm_ms";
/// #503 MEM-4: how long after an emulator's Start returned the start gate counts its share, in
/// milliseconds; `0` counts none.
pub const START_RAMP_MS: &str = "emulator_control.start_ramp_ms";
/// #503 MEM-4: the share, in bytes, the start gate adds to the reserve for each emulator it counts;
/// `0` adds none.
pub const START_RAMP_RESERVE_BYTES: &str = "emulator_control.start_ramp_reserve_bytes";
/// #503 EMU-UNSTOP: whether a restart whose old emulator still runs at `restart_exit_wait_ms` ends
/// the instance's one own emulator process, and every Stop reads the instance's processes first.
/// EMU-HANG H1: also an automatic single Stop (the idle action's `stop_emulator`) whose readiness
/// wait expired.
pub const END_UNSTOPPABLE_INSTANCE: &str = "emulator_control.end_unstoppable_instance";
/// #503 MEM-5: the physical memory, in bytes, the host must have available before an automatic
/// emulator start goes on, or the start waits at most `start_memory_wait_ms`; `0` checks nothing.
pub const START_MEMORY_RESERVE_BYTES: &str = "emulator_control.start_memory_reserve_bytes";
/// #503 MEM-5: how long at most an automatic emulator start waits for that memory before it goes on
/// all the same, in milliseconds.
pub const START_MEMORY_WAIT_MS: &str = "emulator_control.start_memory_wait_ms";

/// The smallest `restart_exit_wait_ms`: one second.
pub const RESTART_EXIT_WAIT_MIN_MS: i64 = 1_000;
/// The largest `restart_exit_wait_ms`: five minutes. The client's receipt wait of a restart
/// adds it, twice since #503 EMU-UNSTOP (`runtime-client`, `EMULATOR_RESTART_RESPONSE_TIMEOUT`).
pub const RESTART_EXIT_WAIT_MAX_MS: i64 = 300_000;
/// The bounds of `restart_exit_wait_ms`. Schema.
pub const RESTART_EXIT_WAIT_RANGE: KeyRange = KeyRange::Integer {
    min: RESTART_EXIT_WAIT_MIN_MS,
    max: RESTART_EXIT_WAIT_MAX_MS,
};

/// emu-watch: the bounds of `watch_interval_ms`, five seconds to one hour. Schema.
const WATCH_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 5_000,
    max: 3_600_000,
};
/// emu-watch: the bounds of `restart_attempts`. Schema.
const RESTART_ATTEMPTS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 100 };
/// emu-watch: the bounds of `restart_window_ms`, one minute to one day. Schema.
const RESTART_WINDOW_RANGE: KeyRange = KeyRange::Integer {
    min: 60_000,
    max: 86_400_000,
};
/// #503 MEM: the bounds of `start_commit_reserve_bytes`, none (`0`) to one tebibyte. Schema, not a
/// threshold.
const START_COMMIT_RESERVE_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 1 << 40,
};
/// #503 MEM: the bounds of `start_spacing_ms`, none (`0`) to ten minutes. Schema, not a threshold.
const START_SPACING_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 600_000,
};
/// #503 MEM-R: the bounds of `relief_commit_bytes`, none (`0`) to one tebibyte, as the reserve's.
/// Schema, not a threshold.
const RELIEF_COMMIT_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 1 << 40,
};
/// #503 MEM-R: the bounds of `relief_confirm_ms`, none (`0`, the first sample below the line) to
/// ten minutes. Schema, not a threshold.
const RELIEF_CONFIRM_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 600_000,
};
/// #503 MEM-4: the bounds of `start_ramp_ms`, none (`0`) to one hour. Schema, not a threshold.
const START_RAMP_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 3_600_000,
};
/// #503 MEM-4: the bounds of `start_ramp_reserve_bytes`, none (`0`) to one tebibyte, as the
/// reserve's. Schema, not a threshold.
const START_RAMP_RESERVE_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 1 << 40,
};
/// #503 MEM-5: the bounds of `start_memory_reserve_bytes`, none (`0`) to one tebibyte, as the
/// commit reserve's. Schema, not a threshold.
const START_MEMORY_RESERVE_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 1 << 40,
};
/// #503 MEM-5: the bounds of `start_memory_wait_ms`, one second to one hour: never none, so that
/// the wait always ends. Schema, not a threshold.
const START_MEMORY_WAIT_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 3_600_000,
};

/// The section as the configuration file and the defaults file write it: every member may be
/// left out and none is unknown (M387 §5.3).
// Interface anchor `actingd-config` revision 8 (contracts/component-interfaces.md): a Runtime
// before #411 A50 refuses a file that names the section, because the file denies unknown
// members; a file that does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorControlFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restart_exit_wait_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 11 (contracts/component-interfaces.md): a
    // Runtime before emu-watch refuses a file that names one of the watch's members, because the
    // section denies unknown members; a file that names none keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    watch_enabled: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    watch_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restart_attempts: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restart_window_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 36 (contracts/component-interfaces.md; #503 MEM):
    // a Runtime before #503 MEM refuses a file that names either member, because the section
    // denies unknown members; a file that names neither keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_commit_reserve_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_spacing_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 37 (contracts/component-interfaces.md; #503
    // MEM-R): a Runtime before #503 MEM-R refuses a file that names either member, because the
    // section denies unknown members; a file that names neither keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relief_commit_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relief_confirm_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 41 (contracts/component-interfaces.md; #503
    // MEM-4): a Runtime before #503 MEM-4 refuses a file that names either member, because the
    // section denies unknown members; a file that names neither keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_ramp_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_ramp_reserve_bytes: Option<Value>,
    // Interface anchor `actingd-config` revision 43 (contracts/component-interfaces.md; #503
    // EMU-UNSTOP): a Runtime before #503 EMU-UNSTOP refuses a file that names the member, because
    // the section denies unknown members; a file that does not name it keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end_unstoppable_instance: Option<Value>,
    // Interface anchor `actingd-config` revision 66 (contracts/component-interfaces.md; #503
    // MEM-5): a Runtime before #503 MEM-5 refuses a file that names either member, because the
    // section denies unknown members; a file that names neither keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_memory_reserve_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_memory_wait_ms: Option<Value>,
}

/// emu-watch: a key of the watch, read at every tick of the watch, so an instruction takes
/// effect at the next one.
const fn watch_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "EMU-W",
        since: "0.12.12",
    }
}

/// #503 MEM: a key of the start gate, read at every tick of an automatic start's claim that holds
/// the start turn, so an instruction takes effect at the next one.
const fn start_gate_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "MEM",
        since: "0.12.102",
    }
}

/// #503 MEM-R: a key of the relief below the start gate, read at every sample of the performance
/// monitor, so an instruction takes effect at the next one.
const fn relief_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "MEM-R",
        since: "0.12.105",
    }
}

/// #503 MEM-4: a key of the share of the emulators just started, read at every ask of the start
/// gate, so an instruction takes effect at the next one.
const fn ramp_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "MEM-4",
        since: "0.12.120",
    }
}

/// #503 MEM-5: a key of the physical memory an automatic start waits for, read at every tick of the
/// claim that holds the start turn, so an instruction takes effect at the next one.
const fn start_memory_row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "MEM-5",
        since: "0.12.190",
    }
}

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[
    KeyRow {
        name: KeyName::Exact(RESTART_EXIT_WAIT_MS),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range: RESTART_EXIT_WAIT_RANGE,
        default: DefaultSource::File,
        // Read at every restart, so an instruction takes effect at the next one.
        settable: Settable::Yes,
        reader: "A50",
        since: "0.12.9",
    },
    watch_row(WATCH_ENABLED, ValueType::Boolean, KeyRange::Any),
    watch_row(
        WATCH_INTERVAL_MS,
        ValueType::DurationMs,
        WATCH_INTERVAL_RANGE,
    ),
    watch_row(RESTART_ATTEMPTS, ValueType::Integer, RESTART_ATTEMPTS_RANGE),
    watch_row(
        RESTART_WINDOW_MS,
        ValueType::DurationMs,
        RESTART_WINDOW_RANGE,
    ),
    start_gate_row(
        START_COMMIT_RESERVE_BYTES,
        ValueType::Integer,
        START_COMMIT_RESERVE_RANGE,
    ),
    start_gate_row(START_SPACING_MS, ValueType::DurationMs, START_SPACING_RANGE),
    relief_row(RELIEF_COMMIT_BYTES, ValueType::Integer, RELIEF_COMMIT_RANGE),
    relief_row(
        RELIEF_CONFIRM_MS,
        ValueType::DurationMs,
        RELIEF_CONFIRM_RANGE,
    ),
    ramp_row(START_RAMP_MS, ValueType::DurationMs, START_RAMP_RANGE),
    ramp_row(
        START_RAMP_RESERVE_BYTES,
        ValueType::Integer,
        START_RAMP_RESERVE_RANGE,
    ),
    KeyRow {
        name: KeyName::Exact(END_UNSTOPPABLE_INSTANCE),
        file_path: FilePath::Key,
        value_type: ValueType::Boolean,
        range: KeyRange::Any,
        default: DefaultSource::File,
        // Read at every Stop and at every restart whose old emulator still runs at its bound, so
        // an instruction takes effect at the next one.
        settable: Settable::Yes,
        reader: "EMU-UNSTOP",
        since: "0.12.128",
    },
    start_memory_row(
        START_MEMORY_RESERVE_BYTES,
        ValueType::Integer,
        START_MEMORY_RESERVE_RANGE,
    ),
    start_memory_row(
        START_MEMORY_WAIT_MS,
        ValueType::DurationMs,
        START_MEMORY_WAIT_RANGE,
    ),
];

/// `restart_exit_wait_ms` in effect, within its range; `config_value_invalid` otherwise.
pub(crate) fn restart_exit_wait_ms(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<u64, ConfigFailure> {
    let invalid = |problem| {
        ConfigFailure::invalid_value(RESTART_EXIT_WAIT_MS, problem)
            .with_range(RESTART_EXIT_WAIT_RANGE)
    };
    let number = match value(RESTART_EXIT_WAIT_MS) {
        Some(FactScalar::DurationMs(ms)) => i128::from(ms),
        Some(FactScalar::Integer(number)) => i128::from(number),
        _ => return Err(invalid(ConfigValueProblem::WrongType)),
    };
    if !(i128::from(RESTART_EXIT_WAIT_MIN_MS)..=i128::from(RESTART_EXIT_WAIT_MAX_MS))
        .contains(&number)
    {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u64::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}

/// #503 EMU-UNSTOP: `end_unstoppable_instance` in effect; `config_value_invalid` (`wrong_type`)
/// when it is no boolean.
pub(crate) fn end_unstoppable_instance(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<bool, ConfigFailure> {
    match value(END_UNSTOPPABLE_INSTANCE) {
        Some(FactScalar::Boolean(end)) => Ok(end),
        _ => Err(ConfigFailure::invalid_value(
            END_UNSTOPPABLE_INSTANCE,
            ConfigValueProblem::WrongType,
        )),
    }
}

/// emu-watch: the emulator watch's keys of the section in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmulatorWatchConfig {
    /// Whether the Runtime polls the emulator status of its discovery-bound instances.
    pub enabled: bool,
    /// The time between two polls, in milliseconds (`5000..=3600000`).
    pub interval_ms: u64,
    /// The most starts of one instance's stopped emulator by the watch within `restart_window_ms`
    /// (`1..=100`).
    pub restart_attempts: u32,
    /// The window `restart_attempts` counts in, in milliseconds (`60000..=86400000`).
    pub restart_window_ms: u64,
}

impl EmulatorWatchConfig {
    /// The watch's keys from `value` (the configuration in effect), each of its type and within
    /// its range; `config_value_invalid` for the first key that is not.
    pub(crate) fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let enabled = match value(WATCH_ENABLED) {
            Some(FactScalar::Boolean(enabled)) => enabled,
            _ => {
                return Err(ConfigFailure::invalid_value(
                    WATCH_ENABLED,
                    ConfigValueProblem::WrongType,
                ));
            }
        };
        let restart_attempts = bounded(value, RESTART_ATTEMPTS, RESTART_ATTEMPTS_RANGE)?;
        Ok(Self {
            enabled,
            interval_ms: bounded(value, WATCH_INTERVAL_MS, WATCH_INTERVAL_RANGE)?,
            restart_attempts: u32::try_from(restart_attempts).map_err(|_| {
                ConfigFailure::invalid_value(RESTART_ATTEMPTS, ConfigValueProblem::OutOfRange)
                    .with_range(RESTART_ATTEMPTS_RANGE)
            })?,
            restart_window_ms: bounded(value, RESTART_WINDOW_MS, RESTART_WINDOW_RANGE)?,
        })
    }
}

/// #503 MEM: the start gate's keys of the section in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmulatorStartGateConfig {
    /// The commit, in bytes, the host must have available before an automatic emulator start goes
    /// on (`0..=1099511627776`; `0` checks nothing).
    pub commit_reserve_bytes: u64,
    /// How long after the latest emulator Start of any kind returned an automatic start may go on,
    /// in milliseconds (`0..=600000`; `0` spaces nothing).
    pub spacing_ms: u64,
    /// #503 MEM-R: the relief line, in bytes (`0..=1099511627776`; `0` turns relief off).
    pub relief_commit_bytes: u64,
    /// #503 MEM-R: how long the available commit stays below the line in effect at every sample
    /// before relief acts, in milliseconds (`0..=600000`).
    pub relief_confirm_ms: u64,
    /// #503 MEM-4: how long after an emulator's Start returned the gate counts its share, in
    /// milliseconds (`0..=3600000`; `0` counts none).
    pub ramp_ms: u64,
    /// #503 MEM-4: the share, in bytes, the gate adds to the reserve for each emulator it counts
    /// (`0..=1099511627776`; `0` adds none).
    pub ramp_reserve_bytes: u64,
    /// #503 MEM-5: the physical memory, in bytes, the host must have available before an automatic
    /// emulator start goes on (`0..=1099511627776`; `0` checks nothing).
    pub memory_reserve_bytes: u64,
    /// #503 MEM-5: how long at most an automatic start waits for that memory before it goes on all
    /// the same, in milliseconds (`1000..=3600000`).
    pub memory_wait_ms: u64,
}

impl EmulatorStartGateConfig {
    /// The start gate's keys from `value` (the configuration in effect), each of its type and
    /// within its range; `config_value_invalid` for the first key that is not.
    pub(crate) fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        Ok(Self {
            commit_reserve_bytes: bounded(
                value,
                START_COMMIT_RESERVE_BYTES,
                START_COMMIT_RESERVE_RANGE,
            )?,
            spacing_ms: bounded(value, START_SPACING_MS, START_SPACING_RANGE)?,
            relief_commit_bytes: bounded(value, RELIEF_COMMIT_BYTES, RELIEF_COMMIT_RANGE)?,
            relief_confirm_ms: bounded(value, RELIEF_CONFIRM_MS, RELIEF_CONFIRM_RANGE)?,
            ramp_ms: bounded(value, START_RAMP_MS, START_RAMP_RANGE)?,
            ramp_reserve_bytes: bounded(value, START_RAMP_RESERVE_BYTES, START_RAMP_RESERVE_RANGE)?,
            memory_reserve_bytes: bounded(
                value,
                START_MEMORY_RESERVE_BYTES,
                START_MEMORY_RESERVE_RANGE,
            )?,
            memory_wait_ms: bounded(value, START_MEMORY_WAIT_MS, START_MEMORY_WAIT_RANGE)?,
        })
    }

    /// #503 MEM-4: the window and the share of each emulator the gate counts in it, in effect: the
    /// gate requires `commit_reserve_bytes` plus `ramp_reserve_bytes` for each emulator of another
    /// instance than the asker's whose Start returned within `ramp_ms` and that no Stop has
    /// returned stopped since. None (the share off, the gate the reserve alone) while either key
    /// or the reserve is `0`.
    pub fn ramp_in_effect(&self) -> Option<(u64, u64)> {
        if self.ramp_ms == 0 || self.ramp_reserve_bytes == 0 || self.commit_reserve_bytes == 0 {
            None
        } else {
            Some((self.ramp_ms, self.ramp_reserve_bytes))
        }
    }

    /// #503 MEM-R: the relief line in effect, in bytes: the lesser of `relief_commit_bytes` and
    /// `commit_reserve_bytes`; none (relief off) while either is `0`, since without the start gate
    /// an emulator relief stopped would be started again at once.
    pub fn relief_line_bytes(&self) -> Option<u64> {
        if self.relief_commit_bytes == 0 || self.commit_reserve_bytes == 0 {
            None
        } else {
            Some(self.relief_commit_bytes.min(self.commit_reserve_bytes))
        }
    }
}

/// The number `key` holds (an integer or a number of milliseconds), within `range`;
/// `config_value_invalid` for `key` otherwise.
fn bounded(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    key: &str,
    range: KeyRange,
) -> Result<u64, ConfigFailure> {
    let invalid = |problem| ConfigFailure::invalid_value(key, problem).with_range(range);
    let number = match value(key) {
        Some(FactScalar::Integer(number)) => i128::from(number),
        Some(FactScalar::DurationMs(ms)) => i128::from(ms),
        _ => return Err(invalid(ConfigValueProblem::WrongType)),
    };
    let within = match range {
        KeyRange::Integer { min, max } => (i128::from(min)..=i128::from(max)).contains(&number),
        KeyRange::Any | KeyRange::Tokens(_) => true,
    };
    if !within {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u64::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}
