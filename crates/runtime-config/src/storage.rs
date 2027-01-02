// SPDX-License-Identifier: AGPL-3.0-only

//! The `storage` section (#285 S12; `contracts/capacity-admission.md`, "How much is stored and how
//! long the disk lasts"): how often the Runtime reads how large its ledger and its materials are and
//! how much room is left, and when it warns.
//!
//! - `sample_interval_ms`: how far apart two readings are.
//! - `free_warn_bytes`: the free space of the state root's volume below which the Runtime warns.
//! - `days_left_warn`: the days that space lasts at the growth of the last day, below which it warns.
//! - `warn_repeat_ms`: how long a warning that still holds goes unsaid before it is said again.
//! - `ledger_holds` (Workflow #285, since 0.12.206; `contracts/ledger-store.md`, "Ledger holds"): what a
//!   person's marks go by: `widen_records`, how many records more than its times say a marked time takes
//!   at each end, and `max_holds`, how many marks there may be.
//!
//! A line of 0 is off. The lines only warn: what refuses new work is `capacity_thresholds`, and
//! nothing here stops, deletes or clears anything. Host-wide, settable, read at each reading, the two of
//! `ledger_holds` at each mark; the defaults live in the defaults file. A value outside its range is
//! `config_value_invalid` (`out_of_range`) at start, in `check-config` and in an instruction; a value of
//! another type is `wrong_type`.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType};
use actingcommand_contract::{FactScalar, MAX_LEDGER_HOLDS};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The section's name: the first segment of its keys.
pub const SECTION: &str = "storage";
/// How far apart two readings are, in milliseconds.
pub const SAMPLE_INTERVAL_MS: &str = "storage.sample_interval_ms";
/// The free space of the state root's volume below which the Runtime warns; 0 is off.
pub const FREE_WARN_BYTES: &str = "storage.free_warn_bytes";
/// The days that space lasts at the last day's growth, below which the Runtime warns; 0 is off.
pub const DAYS_LEFT_WARN: &str = "storage.days_left_warn";
/// How long a warning that still holds goes unsaid, in milliseconds.
pub const WARN_REPEAT_MS: &str = "storage.warn_repeat_ms";
/// How many records more than its times say a ledger hold of a time takes at each end.
pub const LEDGER_HOLDS_WIDEN_RECORDS: &str = "storage.ledger_holds.widen_records";
/// How many ledger holds there may be.
pub const LEDGER_HOLDS_MAX_HOLDS: &str = "storage.ledger_holds.max_holds";

/// The bounds of `sample_interval_ms`. Schema: each reading records one fact, so at most one a
/// minute, and one at least once a day, over which the growth is measured.
pub const SAMPLE_INTERVAL_RANGE: KeyRange = KeyRange::Integer {
    min: 60_000,
    max: 86_400_000,
};
/// The bounds of `free_warn_bytes`. Schema: at most 1 PiB.
pub const FREE_WARN_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 1 << 50,
};
/// The bounds of `days_left_warn`. Schema: at most ten years.
pub const DAYS_LEFT_WARN_RANGE: KeyRange = KeyRange::Integer { min: 0, max: 3_650 };
/// The bounds of `warn_repeat_ms`. Schema: from an hour to thirty days.
pub const WARN_REPEAT_RANGE: KeyRange = KeyRange::Integer {
    min: 3_600_000,
    max: 2_592_000_000,
};
/// The bounds of `ledger_holds.widen_records`. Schema: 0 takes a time's own records alone.
pub const LEDGER_HOLDS_WIDEN_RANGE: KeyRange = KeyRange::Integer {
    min: 0,
    max: 1_000_000,
};
/// The bounds of `ledger_holds.max_holds`. Schema: the holds are the rows of one runtime fact, which
/// carries no more.
pub const LEDGER_HOLDS_MAX_RANGE: KeyRange = KeyRange::Integer {
    min: 1,
    max: MAX_LEDGER_HOLDS as i64,
};

/// The `ledger_holds` member of the section, as the files write it: each member may be left out and
/// none is unknown.
// Interface anchor `actingd-config` revision 85 (contracts/component-interfaces.md): a Runtime before
// it refuses a file that names the member, because the section denies unknown members; a file that does
// not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StorageLedgerHoldsFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    widen_records: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_holds: Option<Value>,
}

/// The section as the configuration file and the defaults file write it: every member may be
/// left out and none is unknown (M387 §5.3).
// Interface anchor `actingd-config` revision 82 (contracts/component-interfaces.md): a Runtime
// before it refuses a file that names the section, because the file denies unknown members; a file
// that does not name it keeps its revision.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StorageFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sample_interval_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    free_warn_bytes: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    days_left_warn: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    warn_repeat_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ledger_holds: Option<StorageLedgerHoldsFile>,
}

const fn row(name: &'static str, value_type: ValueType, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type,
        range,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "S12",
        since: "0.12.205",
    }
}

/// One row of `ledger_holds`: as [`row`], a number the host reads at each `LedgerHold`.
const fn holds_row(name: &'static str, range: KeyRange) -> KeyRow {
    KeyRow {
        name: KeyName::Exact(name),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "ledger holds",
        since: "0.12.206",
    }
}

/// One row per key of the section.
pub(crate) static ROWS: &[KeyRow] = &[
    row(
        SAMPLE_INTERVAL_MS,
        ValueType::DurationMs,
        SAMPLE_INTERVAL_RANGE,
    ),
    row(FREE_WARN_BYTES, ValueType::Integer, FREE_WARN_RANGE),
    row(DAYS_LEFT_WARN, ValueType::Integer, DAYS_LEFT_WARN_RANGE),
    row(WARN_REPEAT_MS, ValueType::DurationMs, WARN_REPEAT_RANGE),
    holds_row(LEDGER_HOLDS_WIDEN_RECORDS, LEDGER_HOLDS_WIDEN_RANGE),
    holds_row(LEDGER_HOLDS_MAX_HOLDS, LEDGER_HOLDS_MAX_RANGE),
];

/// The section in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageConfig {
    pub sample_interval_ms: u64,
    /// 0: no warning about the free space.
    pub free_warn_bytes: u64,
    /// 0: no warning about the days it lasts.
    pub days_left_warn: u64,
    pub warn_repeat_ms: u64,
}

impl StorageConfig {
    /// The section from `value` (the configuration in effect); each key's range is the key table's,
    /// checked where a value enters the configuration.
    pub(crate) fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let duration = |key: &str| match value(key) {
            Some(FactScalar::DurationMs(ms)) => Ok(ms),
            _ => Err(wrong_type(key)),
        };
        Ok(Self {
            sample_interval_ms: duration(SAMPLE_INTERVAL_MS)?,
            free_warn_bytes: integer(value, FREE_WARN_BYTES, FREE_WARN_RANGE)?,
            days_left_warn: integer(value, DAYS_LEFT_WARN, DAYS_LEFT_WARN_RANGE)?,
            warn_repeat_ms: duration(WARN_REPEAT_MS)?,
        })
    }
}

/// `storage.ledger_holds.*` in effect: what a `LedgerHold` goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageLedgerHolds {
    /// `widen_records` (`0..=1000000`).
    pub widen_records: u64,
    /// `max_holds` (`1..=256`).
    pub max_holds: usize,
}

impl StorageLedgerHolds {
    /// The member from `value`, as [`StorageConfig::parse`] reads the rest of the section.
    pub(crate) fn parse(value: &dyn Fn(&str) -> Option<FactScalar>) -> Result<Self, ConfigFailure> {
        let max_holds = integer(value, LEDGER_HOLDS_MAX_HOLDS, LEDGER_HOLDS_MAX_RANGE)?;
        Ok(Self {
            widen_records: integer(value, LEDGER_HOLDS_WIDEN_RECORDS, LEDGER_HOLDS_WIDEN_RANGE)?,
            max_holds: usize::try_from(max_holds).unwrap_or(MAX_LEDGER_HOLDS),
        })
    }
}

fn wrong_type(key: &str) -> ConfigFailure {
    ConfigFailure::invalid_value(key, ConfigValueProblem::WrongType)
}

/// The whole number of the key `key` from `value`; one that is negative is `out_of_range` of `range`.
fn integer(
    value: &dyn Fn(&str) -> Option<FactScalar>,
    key: &str,
    range: KeyRange,
) -> Result<u64, ConfigFailure> {
    match value(key) {
        Some(FactScalar::Integer(number)) => u64::try_from(number).map_err(|_| {
            ConfigFailure::invalid_value(key, ConfigValueProblem::OutOfRange).with_range(range)
        }),
        _ => Err(wrong_type(key)),
    }
}
