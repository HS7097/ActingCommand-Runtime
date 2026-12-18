// SPDX-License-Identifier: AGPL-3.0-only

//! The `execution` section (PERF-B1, Workflow #407 B1; `contracts/v012-register.md` §1.177): the
//! keys the contained-task kernel takes from the configuration, so far its capture cadence
//! (`execution.capture.*`). The register's planned `execution.defaults.*` (the kernel's fallback
//! defaults, PERF §10.4) would join it.
//!
//! - `capture.max_interval_ms`: the largest capture interval a package may declare (its control's
//!   `capture_interval_ms`, a step's `expect_after.interval_ms`, a transition's `interval_ms`); a
//!   run refuses a package that declares a longer one before its first capture;
//! - `capture.backoff_enabled`: whether a step's wait for a page doubles its pause after each
//!   frame that is unchanged from the one before it, returning to the declared interval at the
//!   first changed frame;
//! - `capture.idle_ceiling_ms`: the longest pause that back-off reaches, unless the declared
//!   interval is longer;
//! - `capture.still_limit_ms` (STILL-1, Workflow #407, register §1.249): how long a page wait or a
//!   page-graph confirmation may see unchanged frames, none of them what it accepts, before it
//!   ends; 0, the default, switches it off. Also per instance
//!   (`instance.<instance id>.execution.capture.still_limit_ms`, defaulting to the section's).
//!
//! - `loading.mode` (LOAD-3, Workflow #407, register §1.260): how a step's waits treat the
//!   package's loading pages: `off` (the default) as before they existed, `shadow` evaluating and
//!   recording them without changing any decision, `on` pausing on them. Also per instance
//!   (`instance.<instance id>.execution.loading.mode`; an instance that names none takes the
//!   section's).
//!
//! - `template_allowance_milli` (#479 TPL-ALLOW, `contracts/runtime-config.md`, "Template
//!   allowance"): per instance only (`instance.<instance id>.execution.template_allowance_milli`,
//!   in the entry's `execution` member), the instance's template score allowance in thousandths,
//!   integer 0 to 80; no default row: an instance that names none, or whose instruction is
//!   cleared, has none (0). Settable: the host reads it when it prepares a package for the
//!   instance, so an instruction takes effect at the instance's next run and next observation.
//!
//! - `template_variants` (Workflow #392 DA-V, `contracts/runtime-config.md`, "Template
//!   variants"): per instance only (`instance.<instance id>.execution.template_variants`, in the
//!   entry's `execution` member), the instance's template variants in order, a list of 1 to 4
//!   variant names, none twice; no default row: an instance that names none, or whose instruction
//!   is cleared, has none. Settable: the host reads it when it prepares a package for the
//!   instance, as the allowance.
//!
//! - `smoothed_retry.enabled` (Workflow #392 RM-1, `contracts/runtime-config.md`, "A second
//!   comparison on a resampled frame"; `actingd-config` revision 48): whether a template of a
//!   `ccoeff_normed` package that did not reach its bar on a frame the display adapter's frame gate
//!   resampled is compared once more, both sides smoothed; boolean, default `false` from the
//!   defaults file (fix round 1, the coordinator's ruling of 12-06, item 20: the second comparison
//!   also lifts templates that differ only in a detail, so it is turned on once saved frames have
//!   been checked offline), settable, no per-instance form. The host reads it whenever it prepares
//!   a package or an observation, so an instruction takes effect at the next one; `false` judges
//!   every frame as before.
//!
//! - `scan.measured_margin_milli` (SCAN-MEASURED, `contracts/runtime-config.md`, "A scan's need
//!   from what it measured"; `actingd-config` revision 51): the margin, in thousandths, by which a
//!   select step's scan multiplies the longest candidate projection it has measured to take the
//!   need of every viewport it reads after its first, where that is less than the layout's
//!   declared worst need; integer `1000..=5000`, default 1500 from the defaults file, settable, no
//!   per-instance form. The host hands it to the kernel with each step's pacing, so an
//!   instruction takes effect at the next step.
//!
//! Host-wide but for those per-instance keys. The host hands every key to the kernel with each
//! step's pacing, so an instruction may change each while the Runtime runs: the ceiling takes
//! effect at the next run, the back-off, the still limit and the loading mode at the next step.
//! Every default lives in the defaults file. A value outside its range is `config_value_invalid`
//! (`out_of_range`) at start, in `check-config` and in an instruction; a value of another type is
//! `wrong_type`.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{
    DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType, instance_key,
};
use actingcommand_contract::{FactScalar, MAX_INSTANCE_TEMPLATE_VARIANTS, template_variant_name};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "execution";
/// The largest capture interval a package may declare, in milliseconds.
pub const CAPTURE_MAX_INTERVAL_MS: &str = "execution.capture.max_interval_ms";
/// Whether a step's wait for a page lengthens its pause over unchanged frames.
pub const CAPTURE_BACKOFF_ENABLED: &str = "execution.capture.backoff_enabled";
/// The longest pause the back-off reaches, in milliseconds.
pub const CAPTURE_IDLE_CEILING_MS: &str = "execution.capture.idle_ceiling_ms";
/// STILL-1: how long a wait may see unchanged frames it does not accept, in milliseconds; 0 is
/// off. Also per instance (`instance.<instance id>.execution.capture.still_limit_ms`).
pub const CAPTURE_STILL_LIMIT_MS: &str = "execution.capture.still_limit_ms";
/// LOAD-3: how a step's waits treat the package's loading pages, one of [`LOADING_MODE_TOKENS`].
/// Also per instance (`instance.<instance id>.execution.loading.mode`).
pub const LOADING_MODE: &str = "execution.loading.mode";
/// The values of [`LOADING_MODE`].
pub const LOADING_MODE_TOKENS: &[&str] = &["off", "shadow", "on"];
/// #479 TPL-ALLOW: an instance's template score allowance, in thousandths, its entry's
/// `execution.template_allowance_milli` (`instance.<instance id>.execution.template_allowance_milli`).
/// Per instance only: no section key holds one for every instance.
pub const TEMPLATE_ALLOWANCE_MILLI: &str = "execution.template_allowance_milli";
/// #479 TPL-ALLOW: the bounds of the allowance, in thousandths. Schema, and the only place a
/// bound of it is written: 0 (none) to 80, eight points of a normalized score.
pub const TEMPLATE_ALLOWANCE_RANGE: KeyRange = KeyRange::Integer { min: 0, max: 80 };
/// Workflow #392 DA-V: an instance's template variants, in order, its entry's
/// `execution.template_variants` (`instance.<instance id>.execution.template_variants`). Per
/// instance only: no section key holds them for every instance.
pub const TEMPLATE_VARIANTS: &str = "execution.template_variants";
/// Workflow #392 RM-1: whether a template that did not reach its bar on a frame the frame gate
/// resampled is compared once more, both sides smoothed. Host-wide only.
pub const SMOOTHED_RETRY_ENABLED: &str = "execution.smoothed_retry.enabled";
/// SCAN-MEASURED: the margin, in thousandths, by which a select step's scan multiplies the longest
/// projection it has measured to take the need of its later viewports. Host-wide only.
pub const SCAN_MEASURED_MARGIN_MILLI: &str = "execution.scan.measured_margin_milli";
/// SCAN-MEASURED: the bounds of the margin, in thousandths. Schema: at least the measured time
/// itself (1000, no margin), at most five times it.
pub const SCAN_MEASURED_MARGIN_RANGE: KeyRange = KeyRange::Integer {
    min: 1_000,
    max: 5_000,
};

/// The bounds of `capture.max_interval_ms`. Schema: at least the 5 000 ms every package was held
/// to before PERF-B1, so no configuration refuses a package that was admitted before; at most the
/// longest wait a step may declare (`expect_after.timeout_ms`).
pub const CAPTURE_MAX_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 5_000,
    max: actingcommand_contract::MAX_POSTCONDITION_TIMEOUT_MS as i64,
};
/// The bounds of `capture.idle_ceiling_ms`. Schema: at least the 50 ms capture interval of a
/// package that declares none (below it the back-off could lengthen nothing; the switch turns it
/// off), at most the default ceiling of a declared interval, so a still screen is still looked at
/// once a minute.
pub const CAPTURE_IDLE_CEILING_RANGE: KeyRange = KeyRange::Integer {
    min: 50,
    max: 60_000,
};
/// The least `capture.still_limit_ms` that is on, in milliseconds. Schema: a limit below half a
/// minute would end the waits of ordinary loading screens.
const CAPTURE_STILL_LIMIT_MIN_ON_MS: u64 = 30_000;
/// The bounds of `capture.still_limit_ms` in the key table: 0 (off) to the longest wait a step may
/// declare, above which it could never end one. The table holds one range per key, so
/// [`still_limit_ms`] refuses a value between 0 and [`CAPTURE_STILL_LIMIT_ON_RANGE`].
pub const CAPTURE_STILL_LIMIT_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: actingcommand_contract::MAX_POSTCONDITION_TIMEOUT_MS as i64,
};
/// The bounds of `capture.still_limit_ms` when it is on.
pub const CAPTURE_STILL_LIMIT_ON_RANGE: KeyRange = KeyRange::Integer {
    min: CAPTURE_STILL_LIMIT_MIN_ON_MS as i64,
    max: actingcommand_contract::MAX_POSTCONDITION_TIMEOUT_MS as i64,
};

/// The section as the configuration file and the defaults file write it: every member may be
/// left out and none is unknown (M387 §5.3).
// Interface anchor `actingd-config` revision 11 (contracts/component-interfaces.md): a Runtime
// before PERF-B1 refuses a file that names the section, because the file denies unknown members;
// a file that does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture: Option<ExecutionCaptureFile>,
    // ACT-1, ACT-2 (register §1.250; `action_gap.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action_gap: Option<crate::action_gap::ActionGapFile>,
    // LOAD-3 (register §1.260): within `actingd-config` revision 24, no second step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loading: Option<LoadingFile>,
    // Workflow #392 RM-1. Interface anchor `actingd-config` revision 48
    // (contracts/component-interfaces.md): a Runtime before it refuses a file that names the
    // member, because the section denies unknown members; a file that does not name it keeps its
    // revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    smoothed_retry: Option<SmoothedRetryFile>,
    // SCAN-MEASURED. Interface anchor `actingd-config` revision 51
    // (contracts/component-interfaces.md): a Runtime before it refuses a file that names the
    // member, because the section denies unknown members; a file that does not name it keeps its
    // revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scan: Option<ScanFile>,
}

/// Workflow #392 RM-1: the `execution.smoothed_retry` member of the section.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SmoothedRetryFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    enabled: Option<Value>,
}

/// SCAN-MEASURED: the `execution.scan` member of the section.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScanFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    measured_margin_milli: Option<Value>,
}

/// LOAD-3: the `execution.loading` member of the section and of an instance's `execution` member.
// Interface anchor `actingd-config` revision 24 (contracts/component-interfaces.md; LOAD-3): a
// Runtime before LOAD-3 refuses a file that names it, because the section and the entries deny
// unknown members.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LoadingFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<Value>,
}

/// The `execution.capture` member.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionCaptureFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backoff_enabled: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    idle_ceiling_ms: Option<Value>,
    // Interface anchor `actingd-config` revision 24 (contracts/component-interfaces.md; STILL-1):
    // a Runtime before STILL-1 refuses a file that names it, because the member denies unknown
    // members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    still_limit_ms: Option<Value>,
}

/// STILL-1, ACT-1, ACT-2: the `execution` member of an `instances[]` entry: the instance's own
/// still limit and its own `action_gap` keys.
// Interface anchor `actingd-config` revision 24 (contracts/component-interfaces.md; STILL-1, ACT-1,
// ACT-2): a Runtime before them refuses an entry that names it, because the entry denies unknown
// members.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceExecutionFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture: Option<InstanceExecutionCaptureFile>,
    // ACT-1, ACT-2 (register §1.250; `action_gap.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    action_gap: Option<crate::action_gap::ActionGapFile>,
    // LOAD-3 (register §1.260): the instance's own loading mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loading: Option<LoadingFile>,
    // #479 TPL-ALLOW: the instance's template score allowance, in thousandths. Interface anchor
    // `actingd-config` revision 40 (contracts/component-interfaces.md): a Runtime before it refuses
    // an entry that names it, because the member denies unknown members; an entry that does not
    // keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template_allowance_milli: Option<Value>,
    // Workflow #392 DA-V: the instance's template variants, in order. Interface anchor
    // `actingd-config` revision 47 (contracts/component-interfaces.md): a Runtime before it refuses
    // an entry that names it, because the member denies unknown members; an entry that does not
    // keeps its revision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    template_variants: Option<Value>,
}

/// STILL-1: the `execution.capture` member of an `instances[]` entry.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceExecutionCaptureFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    still_limit_ms: Option<Value>,
}

const fn row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        // Handed to the kernel with each step's pacing, so an instruction takes effect at the
        // next run (the ceiling) or step (the back-off).
        settable: Settable::Yes,
        reader: "PERF-B1",
        since: "0.12.12",
    }
}

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[
    row(
        CAPTURE_MAX_INTERVAL_MS,
        ValueType::DurationMs,
        CAPTURE_MAX_INTERVAL_RANGE,
    ),
    row(CAPTURE_BACKOFF_ENABLED, ValueType::Boolean, KeyRange::Any),
    row(
        CAPTURE_IDLE_CEILING_MS,
        ValueType::DurationMs,
        CAPTURE_IDLE_CEILING_RANGE,
    ),
    // STILL-1: handed to the kernel with each step's pacing, so an instruction takes effect at the
    // next step.
    KeyRow {
        name: KeyName::Exact(CAPTURE_STILL_LIMIT_MS),
        file_path: FilePath::Key,
        value_type: ValueType::DurationMs,
        range: CAPTURE_STILL_LIMIT_RANGE,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "STILL-1",
        since: "0.12.37",
    },
    // LOAD-3: handed to the kernel with each step's pacing, so an instruction takes effect at the
    // next step.
    KeyRow {
        name: KeyName::Exact(LOADING_MODE),
        file_path: FilePath::Key,
        value_type: ValueType::String,
        range: KeyRange::Tokens(LOADING_MODE_TOKENS),
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "LOAD-3",
        since: "0.12.37",
    },
    // Workflow #392 RM-1: read whenever the host prepares a package or an observation, so an
    // instruction takes effect at the next one.
    KeyRow {
        name: KeyName::Exact(SMOOTHED_RETRY_ENABLED),
        file_path: FilePath::Key,
        value_type: ValueType::Boolean,
        range: KeyRange::Any,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "#392 RM-1",
        since: "0.12.141",
    },
    // SCAN-MEASURED: handed to the kernel with each step's pacing, so an instruction takes effect
    // at the next step.
    KeyRow {
        name: KeyName::Exact(SCAN_MEASURED_MARGIN_MILLI),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: SCAN_MEASURED_MARGIN_RANGE,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "SCAN-MEASURED",
        since: "0.12.169",
    },
];

/// Workflow #392 RM-1: `smoothed_retry.enabled` in effect; `config_value_invalid` (`wrong_type`)
/// when it is no boolean.
pub(crate) fn smoothed_retry_enabled(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<bool, ConfigFailure> {
    match value(SMOOTHED_RETRY_ENABLED) {
        Some(FactScalar::Boolean(enabled)) => Ok(enabled),
        _ => Err(ConfigFailure::invalid_value(
            SMOOTHED_RETRY_ENABLED,
            ConfigValueProblem::WrongType,
        )),
    }
}

/// SCAN-MEASURED: `scan.measured_margin_milli` in effect, in thousandths, within
/// [`SCAN_MEASURED_MARGIN_RANGE`]; `config_value_invalid` for the key otherwise (`wrong_type`,
/// `out_of_range` with the range).
pub(crate) fn scan_measured_margin_milli(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<u32, ConfigFailure> {
    let invalid = |problem| {
        ConfigFailure::invalid_value(SCAN_MEASURED_MARGIN_MILLI, problem)
            .with_range(SCAN_MEASURED_MARGIN_RANGE)
    };
    let number = match value(SCAN_MEASURED_MARGIN_MILLI) {
        Some(FactScalar::Integer(number)) => number,
        _ => return Err(invalid(ConfigValueProblem::WrongType)),
    };
    let within = match SCAN_MEASURED_MARGIN_RANGE {
        KeyRange::Integer { min, max } => (min..=max).contains(&number),
        KeyRange::Any | KeyRange::Tokens(_) => true,
    };
    if !within {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u32::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}

/// LOAD-3: the instance's own loading mode, named as the section-level key it overrides. No
/// default: an instance that names none reads the section's and reports no row of its own.
pub(crate) const INSTANCE_LOADING_MODE_ROW: KeyRow = KeyRow {
    name: KeyName::PerInstance(LOADING_MODE),
    file_path: FilePath::InstanceMember,
    value_type: ValueType::String,
    range: KeyRange::Tokens(LOADING_MODE_TOKENS),
    default: DefaultSource::None,
    settable: Settable::Yes,
    reader: "LOAD-3",
    since: "0.12.37",
};

/// LOAD-3: how a step's waits treat the package's loading pages (`execution.loading.mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadingModeConfig {
    /// As before loading pages existed: none is evaluated.
    Off,
    /// Evaluated and recorded on every frame of a wait; no decision changes.
    Shadow,
    /// A frame on which one holds pauses the wait, within its allowance.
    On,
}

fn parse_loading_mode(token: &str) -> Option<LoadingModeConfig> {
    match token {
        "off" => Some(LoadingModeConfig::Off),
        "shadow" => Some(LoadingModeConfig::Shadow),
        "on" => Some(LoadingModeConfig::On),
        _ => None,
    }
}

/// LOAD-3: the loading mode `key` holds (the section's key or an instance's);
/// `config_value_invalid` for `key` otherwise.
fn loading_mode(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    key: &str,
) -> Result<LoadingModeConfig, ConfigFailure> {
    match value(key) {
        Some(FactScalar::String(token)) => parse_loading_mode(&token)
            .ok_or_else(|| ConfigFailure::invalid_value(key, ConfigValueProblem::OutOfRange)),
        _ => Err(ConfigFailure::invalid_value(
            key,
            ConfigValueProblem::WrongType,
        )),
    }
}

/// LOAD-3: the section's loading mode in effect.
pub(crate) fn section_loading_mode(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<LoadingModeConfig, ConfigFailure> {
    loading_mode(value, LOADING_MODE)
}

/// LOAD-3: the loading mode in effect for the instance whose registry id is `instance_id`: its own
/// `instance.<instance_id>.execution.loading.mode` when the configuration carries it, otherwise
/// the section's.
pub(crate) fn instance_loading_mode(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    instance_id: &str,
) -> Result<LoadingModeConfig, ConfigFailure> {
    let own = instance_key(instance_id, LOADING_MODE);
    if value(&own).is_some() {
        loading_mode(value, &own)
    } else {
        loading_mode(value, LOADING_MODE)
    }
}

/// STILL-1: the instance's own still limit; the section's value in effect is its default.
pub(crate) const INSTANCE_STILL_LIMIT_ROW: KeyRow = KeyRow {
    name: KeyName::PerInstance(CAPTURE_STILL_LIMIT_MS),
    file_path: FilePath::InstanceMember,
    value_type: ValueType::DurationMs,
    range: CAPTURE_STILL_LIMIT_RANGE,
    default: DefaultSource::Section(CAPTURE_STILL_LIMIT_MS),
    settable: Settable::Yes,
    reader: "STILL-1",
    since: "0.12.37",
};

/// #479 TPL-ALLOW: the instance's template score allowance. No default: an instance whose entry
/// names none and that no instruction sets reports no row and has none; settable (Workflow #429
/// R-1: an instruction sets it over no base), read when the host prepares a package for the
/// instance.
pub(crate) const INSTANCE_TEMPLATE_ALLOWANCE_ROW: KeyRow = KeyRow {
    name: KeyName::PerInstance(TEMPLATE_ALLOWANCE_MILLI),
    file_path: FilePath::InstanceMember,
    value_type: ValueType::Integer,
    range: TEMPLATE_ALLOWANCE_RANGE,
    default: DefaultSource::None,
    settable: Settable::Yes,
    reader: "#479 TPL-ALLOW",
    since: "0.12.116",
};

/// #479 TPL-ALLOW: the template allowance in effect for the instance whose registry id is
/// `instance_id`, in thousandths: its own `instance.<instance_id>.execution.template_allowance_milli`,
/// within [`TEMPLATE_ALLOWANCE_RANGE`]; 0 when the configuration carries none. Another type or a
/// value outside the range is `config_value_invalid` for the key.
pub(crate) fn instance_template_allowance_milli(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    instance_id: &str,
) -> Result<u32, ConfigFailure> {
    let key = instance_key(instance_id, TEMPLATE_ALLOWANCE_MILLI);
    let invalid = |problem| {
        ConfigFailure::invalid_value(key.clone(), problem).with_range(TEMPLATE_ALLOWANCE_RANGE)
    };
    let number = match value(&key) {
        None => return Ok(0),
        Some(FactScalar::Integer(number)) => number,
        Some(_) => return Err(invalid(ConfigValueProblem::WrongType)),
    };
    let within = match TEMPLATE_ALLOWANCE_RANGE {
        KeyRange::Integer { min, max } => (min..=max).contains(&number),
        KeyRange::Any | KeyRange::Tokens(_) => true,
    };
    if !within {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u32::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}

/// Workflow #392 DA-V: the instance's template variants. No default: an instance whose entry names
/// none and that no instruction sets reports no row and has none; settable (an instruction sets
/// them over no base), read when the host prepares a package for the instance.
pub(crate) const INSTANCE_TEMPLATE_VARIANTS_ROW: KeyRow = KeyRow {
    name: KeyName::PerInstance(TEMPLATE_VARIANTS),
    file_path: FilePath::InstanceMember,
    value_type: ValueType::List,
    range: KeyRange::Any,
    default: DefaultSource::None,
    settable: Settable::Yes,
    reader: "#392 DA-V",
    since: "0.12.138",
};

/// Workflow #392 DA-V (`contracts/runtime-config.md`, "Template variants"): the template variants
/// in effect for the instance whose registry id is `instance_id`, in order: its own
/// `instance.<instance_id>.execution.template_variants`, 1 to [`MAX_INSTANCE_TEMPLATE_VARIANTS`]
/// names, each a variant name (`template_variant_name`) and none twice; none (empty) when the
/// configuration carries none. A value that is no list, or an item that is no string, is
/// `config_value_invalid` (`wrong_type`) for the key; an empty list, more than
/// [`MAX_INSTANCE_TEMPLATE_VARIANTS`] names or a name that breaks the rule `out_of_range`; a name
/// written twice `duplicate_id`.
pub(crate) fn instance_template_variants(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    instance_id: &str,
) -> Result<Vec<String>, ConfigFailure> {
    let key = instance_key(instance_id, TEMPLATE_VARIANTS);
    let invalid = |problem| ConfigFailure::invalid_value(key.clone(), problem);
    let text = match value(&key) {
        None => return Ok(Vec::new()),
        Some(FactScalar::String(text)) => text,
        Some(_) => return Err(invalid(ConfigValueProblem::WrongType)),
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) else {
        return Err(invalid(ConfigValueProblem::WrongType));
    };
    if items.is_empty() || items.len() > MAX_INSTANCE_TEMPLATE_VARIANTS {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    let mut names: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(name) = item else {
            return Err(invalid(ConfigValueProblem::WrongType));
        };
        if !template_variant_name(&name) {
            return Err(invalid(ConfigValueProblem::OutOfRange));
        }
        if names.contains(&name) {
            return Err(invalid(ConfigValueProblem::DuplicateId));
        }
        names.push(name);
    }
    Ok(names)
}

/// The `execution.capture` keys in effect: the kernel's capture cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureCadenceConfig {
    /// The largest capture interval a package may declare, in milliseconds.
    pub max_interval_ms: u64,
    /// Whether a step's wait for a page lengthens its pause over unchanged frames.
    pub backoff_enabled: bool,
    /// The longest pause the back-off reaches, in milliseconds.
    pub idle_ceiling_ms: u64,
}

/// The milliseconds `key` holds, within `range`; `config_value_invalid` for `key` otherwise.
fn duration(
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
    let within = match range {
        KeyRange::Integer { min, max } => (i128::from(min)..=i128::from(max)).contains(&number),
        KeyRange::Any | KeyRange::Tokens(_) => true,
    };
    if !within {
        return Err(invalid(ConfigValueProblem::OutOfRange));
    }
    u64::try_from(number).map_err(|_| invalid(ConfigValueProblem::OutOfRange))
}

/// STILL-1: the still limit `key` holds (the section's key or an instance's): 0, or within
/// [`CAPTURE_STILL_LIMIT_ON_RANGE`]; `config_value_invalid` for `key` otherwise.
pub(crate) fn still_limit_ms(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    key: &str,
) -> Result<u64, ConfigFailure> {
    let limit = duration(value, key, CAPTURE_STILL_LIMIT_RANGE)?;
    if limit != 0 && limit < CAPTURE_STILL_LIMIT_MIN_ON_MS {
        return Err(
            ConfigFailure::invalid_value(key, ConfigValueProblem::OutOfRange)
                .with_range(CAPTURE_STILL_LIMIT_ON_RANGE),
        );
    }
    Ok(limit)
}

/// STILL-1: the still limit in effect for the instance whose registry id is `instance_id`: its own
/// `instance.<instance_id>.execution.capture.still_limit_ms` when the configuration carries it,
/// otherwise the section's.
pub(crate) fn instance_still_limit_ms(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    instance_id: &str,
) -> Result<u64, ConfigFailure> {
    let own = instance_key(instance_id, CAPTURE_STILL_LIMIT_MS);
    if value(&own).is_some() {
        still_limit_ms(value, &own)
    } else {
        still_limit_ms(value, CAPTURE_STILL_LIMIT_MS)
    }
}

impl CaptureCadenceConfig {
    /// The keys from `value` (the configuration in effect), each of its type and within its
    /// range; `config_value_invalid` for the first key that is not.
    pub fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let max_interval_ms = duration(value, CAPTURE_MAX_INTERVAL_MS, CAPTURE_MAX_INTERVAL_RANGE)?;
        let backoff_enabled = match value(CAPTURE_BACKOFF_ENABLED) {
            Some(FactScalar::Boolean(enabled)) => enabled,
            _ => {
                return Err(ConfigFailure::invalid_value(
                    CAPTURE_BACKOFF_ENABLED,
                    ConfigValueProblem::WrongType,
                ));
            }
        };
        Ok(Self {
            max_interval_ms,
            backoff_enabled,
            idle_ceiling_ms: duration(value, CAPTURE_IDLE_CEILING_MS, CAPTURE_IDLE_CEILING_RANGE)?,
        })
    }
}
