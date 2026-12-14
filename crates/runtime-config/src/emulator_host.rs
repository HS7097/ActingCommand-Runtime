// SPDX-License-Identifier: AGPL-3.0-only

//! The `emulator_host` section (Workflow #511 HOSTDESK-2, since 0.12.114;
//! `contracts/runtime-config.md`, "The `emulator_host` section"; `contracts/emulator-control.md`,
//! "Where the emulator host runs"): where the emulator host program belongs, and how the start
//! decisions read where it runs.
//!
//! - `next_start` (`foreground` or `background`, default `foreground`, the vendor's own way): the
//!   desktop the host program's next start belongs on. Settable; the status shows it and why the
//!   host program's place differs from it, and HOSTDESK-3's placement (below) acts on it.
//! - `background_desktop` (a desktop name, default from the defaults file): the desktop
//!   `background` names. Only the configuration file changes it, at the next start
//!   (`config_key_not_settable`): a name is 1 to 64 ASCII letters, digits, `-`, `_` or `.`, and
//!   never the default desktop's (`Default`, in any case), else `out_of_range`.
//! - `duplicate_confirm_ms` (milliseconds `1000..=60000`, default `5000`): a read that finds only a
//!   service running twice (the emulators' windows all on one desktop or none) counts once a second
//!   read this long after it still finds it, since a service hand-over shows two for a moment.
//!   Settable, read at every such read.
//! - Workflow #511 HOSTDESK-3 (since 0.12.115, `actingd-config` revision 39, the release after
//!   the section's): since this slice a start decision places the host program on `next_start`'s
//!   desktop (`contracts/emulator-control.md`, "Where the emulator host runs"), so `next_start`
//!   takes effect at the next start decision that may place it.
//!   `placement_spacing_ms` (milliseconds `60000..=86400000`, default `600000`): how long after
//!   one placement attempt the next may be made, by time and never by count; settable, read at
//!   every placement. `placement_wait_ms` (milliseconds `1000..=20000`, default `15000`): the
//!   bound of one placement, the replaced host program's exit and the new one showing on the
//!   desktop included; its top keeps a placement inside the margin an automatic start's key is
//!   renewed by; settable, read at every placement.
//! - Workflow #511 HOSTDESK-HELD (since 0.12.155, no key added): `placement_spacing_ms` is also how
//!   long a held placement's word is told only once, and within it a busy process is not waited
//!   for. `placement_wait_ms` also bounds a placement's wait for a busy process that alone holds
//!   it: that wait ends a third of it after the placement began, so acting keeps the rest.
//!
//! No per-instance form: one host program serves every emulator of the host.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, NotSettable, Settable, ValueType,
};
use actingcommand_contract::{EmulatorHostTarget, FactScalar};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "emulator_host";
/// The desktop the host program's next start belongs on.
pub const NEXT_START: &str = "emulator_host.next_start";
/// The desktop `background` names.
pub const BACKGROUND_DESKTOP: &str = "emulator_host.background_desktop";
/// How long after a read that finds only a service running twice a second read confirms it, in
/// milliseconds.
pub const DUPLICATE_CONFIRM_MS: &str = "emulator_host.duplicate_confirm_ms";
/// Workflow #511 HOSTDESK-3: how long after one placement attempt the next may be made, in
/// milliseconds.
pub const PLACEMENT_SPACING_MS: &str = "emulator_host.placement_spacing_ms";
/// Workflow #511 HOSTDESK-3: the bound of one placement of the host program, in milliseconds.
pub const PLACEMENT_WAIT_MS: &str = "emulator_host.placement_wait_ms";

/// The words of `next_start`. Schema.
const NEXT_START_TOKENS: &[&str] = &["foreground", "background"];
/// The longest `background_desktop`, in bytes. Schema.
pub const BACKGROUND_DESKTOP_MAX_BYTES: usize = 64;
/// The smallest `duplicate_confirm_ms`: one second.
const DUPLICATE_CONFIRM_MIN_MS: i64 = 1_000;
/// The largest `duplicate_confirm_ms`: one minute.
const DUPLICATE_CONFIRM_MAX_MS: i64 = 60_000;
/// The bounds of `duplicate_confirm_ms`. Schema, not a threshold.
const DUPLICATE_CONFIRM_RANGE: KeyRange = KeyRange::Integer {
    min: DUPLICATE_CONFIRM_MIN_MS,
    max: DUPLICATE_CONFIRM_MAX_MS,
};
/// The bounds of `placement_spacing_ms`: one minute to one day. Schema, not a threshold.
const PLACEMENT_SPACING_RANGE: KeyRange = KeyRange::Integer {
    min: 60_000,
    max: 86_400_000,
};
/// The bounds of `placement_wait_ms`: one to twenty seconds, the top inside the margin an
/// automatic start's key is renewed by. Schema, not a threshold.
const PLACEMENT_WAIT_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 20_000,
};
/// The window station's default desktop, which `background_desktop` may never name.
const DEFAULT_DESKTOP: &str = "Default";

/// The section as the configuration file and the defaults file write it: every member may be
/// left out and none is unknown (M387 §5.3).
// Interface anchor `actingd-config` revision 38 (contracts/component-interfaces.md; Workflow #511
// HOSTDESK-2): a Runtime before HOSTDESK-2 refuses a file that names the section, because the file
// denies unknown members; a file that does not name it keeps its revision.
// Interface anchor `actingd-config` revision 39 (contracts/component-interfaces.md; Workflow #511
// HOSTDESK-3): a Runtime before HOSTDESK-3 refuses a section that names `placement_spacing_ms` or
// `placement_wait_ms`, because the section denies unknown members; a file that names neither keeps
// its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_start: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    background_desktop: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duplicate_confirm_ms: Option<Value>,
    /// Workflow #511 HOSTDESK-3 (`actingd-config` revision 39).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    placement_spacing_ms: Option<Value>,
    /// Workflow #511 HOSTDESK-3 (`actingd-config` revision 39).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    placement_wait_ms: Option<Value>,
}

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[
    KeyRow {
        name: KeyName::Exact(NEXT_START),
        file_path: FilePath::Key,
        value_type: ValueType::String,
        range: KeyRange::Tokens(NEXT_START_TOKENS),
        default: DefaultSource::File,
        // Read by the status at every answer that carries `emulator_host`, and by the host
        // program's next start; an instruction takes effect there.
        settable: Settable::Yes,
        reader: "HOSTDESK-2",
        since: "0.12.114",
    },
    KeyRow {
        name: KeyName::Exact(BACKGROUND_DESKTOP),
        file_path: FilePath::Key,
        value_type: ValueType::String,
        range: KeyRange::Any,
        default: DefaultSource::File,
        // A static member of the configuration file: only the file changes it, at the next start.
        settable: Settable::No(NotSettable::ReadAtAssembly),
        reader: "HOSTDESK-2",
        since: "0.12.114",
    },
    KeyRow {
        name: KeyName::Exact(DUPLICATE_CONFIRM_MS),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range: DUPLICATE_CONFIRM_RANGE,
        default: DefaultSource::File,
        // Read at every read that finds only a service running twice.
        settable: Settable::Yes,
        reader: "HOSTDESK-2",
        since: "0.12.114",
    },
    KeyRow {
        name: KeyName::Exact(PLACEMENT_SPACING_MS),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range: PLACEMENT_SPACING_RANGE,
        default: DefaultSource::File,
        // Read at every placement of the host program.
        settable: Settable::Yes,
        reader: "HOSTDESK-3",
        since: "0.12.115",
    },
    KeyRow {
        name: KeyName::Exact(PLACEMENT_WAIT_MS),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range: PLACEMENT_WAIT_RANGE,
        default: DefaultSource::File,
        // Read at every placement of the host program.
        settable: Settable::Yes,
        reader: "HOSTDESK-3",
        since: "0.12.115",
    },
];

/// The `emulator_host` section in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulatorHostConfig {
    /// `emulator_host.next_start`.
    pub next_start: EmulatorHostTarget,
    /// `emulator_host.background_desktop`.
    pub background_desktop: String,
    /// `emulator_host.duplicate_confirm_ms` (`1000..=60000`).
    pub duplicate_confirm_ms: u64,
    /// Workflow #511 HOSTDESK-3: `emulator_host.placement_spacing_ms` (`60000..=86400000`).
    pub placement_spacing_ms: u64,
    /// Workflow #511 HOSTDESK-3: `emulator_host.placement_wait_ms` (`1000..=20000`).
    pub placement_wait_ms: u64,
}

/// Workflow #511 HOSTDESK-3: the milliseconds of the key `key` from `value`, of its type and
/// within `range`; `config_value_invalid` with the range otherwise.
fn milliseconds(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    key: &str,
    range: KeyRange,
) -> Result<u64, ConfigFailure> {
    let invalid = |problem| ConfigFailure::invalid_value(key, problem).with_range(range);
    let number = match value(key) {
        Some(FactScalar::DurationMs(ms)) => i128::from(ms),
        Some(FactScalar::Integer(number)) => i128::from(number),
        _ => return Err(invalid(ConfigValueProblem::WrongType)),
    };
    let KeyRange::Integer { min, max } = range else {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    };
    if !(i128::from(min)..=i128::from(max)).contains(&number) {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u64::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}

/// Whether `name` may be `background_desktop`: 1 to [`BACKGROUND_DESKTOP_MAX_BYTES`] ASCII
/// letters, digits, `-`, `_` or `.`, and not the default desktop's name in any case.
fn background_desktop_valid(name: &str) -> bool {
    (1..=BACKGROUND_DESKTOP_MAX_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        && !name.eq_ignore_ascii_case(DEFAULT_DESKTOP)
}

impl EmulatorHostConfig {
    /// The section from `value` (the configuration in effect), each key of its type and within
    /// its range; `config_value_invalid` for the first key that is not.
    pub(crate) fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let next_start = match value(NEXT_START) {
            Some(FactScalar::String(text)) => {
                EmulatorHostTarget::from_token(&text).ok_or_else(|| {
                    ConfigFailure::invalid_value(NEXT_START, ConfigValueProblem::OutOfRange)
                        .with_range(KeyRange::Tokens(NEXT_START_TOKENS))
                })?
            }
            _ => {
                return Err(ConfigFailure::invalid_value(
                    NEXT_START,
                    ConfigValueProblem::WrongType,
                ));
            }
        };
        let background_desktop = match value(BACKGROUND_DESKTOP) {
            Some(FactScalar::String(text)) if background_desktop_valid(&text) => text,
            Some(FactScalar::String(_)) => {
                return Err(ConfigFailure::invalid_value(
                    BACKGROUND_DESKTOP,
                    ConfigValueProblem::OutOfRange,
                ));
            }
            _ => {
                return Err(ConfigFailure::invalid_value(
                    BACKGROUND_DESKTOP,
                    ConfigValueProblem::WrongType,
                ));
            }
        };
        let invalid_confirm = |problem| {
            ConfigFailure::invalid_value(DUPLICATE_CONFIRM_MS, problem)
                .with_range(DUPLICATE_CONFIRM_RANGE)
        };
        let duplicate_confirm_ms = match value(DUPLICATE_CONFIRM_MS) {
            Some(FactScalar::DurationMs(ms)) => i128::from(ms),
            Some(FactScalar::Integer(number)) => i128::from(number),
            _ => return Err(invalid_confirm(ConfigValueProblem::WrongType)),
        };
        if !(i128::from(DUPLICATE_CONFIRM_MIN_MS)..=i128::from(DUPLICATE_CONFIRM_MAX_MS))
            .contains(&duplicate_confirm_ms)
        {
            return Err(invalid_confirm(ConfigValueProblem::OutOfRange));
        }
        Ok(Self {
            next_start,
            background_desktop,
            duplicate_confirm_ms: u64::try_from(duplicate_confirm_ms)
                .map_err(|_| invalid_confirm(ConfigValueProblem::OutOfRange))?,
            placement_spacing_ms: milliseconds(
                value,
                PLACEMENT_SPACING_MS,
                PLACEMENT_SPACING_RANGE,
            )?,
            placement_wait_ms: milliseconds(value, PLACEMENT_WAIT_MS, PLACEMENT_WAIT_RANGE)?,
        })
    }
}
