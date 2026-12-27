// SPDX-License-Identifier: AGPL-3.0-only

//! #422 LN-7c Q (`rd-1026/ln7c/final-query.md` §5; Alice's rule for evidence frames, the 14-day
//! question answered A): the evidence-frame rule's key, a top-level member beside the three frame
//! retention switches of `actingd-config` revision 4 (`existing.rs`). An evidence frame in `kept\`
//! that no agent or person confirmed reading is removed once it is this many days old by its
//! ingestion time; a confirmed one may go at any age. There is no 14-day key. The frame cleaner
//! reads the value in effect at each pass start, so an instruction (`ac_config_set`) takes effect
//! at the next pass; actingd reports it in `config.parameters.top_level`, which `actingledger
//! frames` reads. Interface anchor `actingd-config` revision 16 (contracts/component-interfaces.md):
//! a Runtime before LN-7c Q refuses a file that names it; a file that does not keeps its revision.
//!
//! The diagnostic JSON objects of ended runs (`contracts/ledger-store.md`, "Frame cleaner"): the
//! top-level key `frame_retention_diagnostic_max_age_days` is the age, by its ingestion time, at
//! which the frame cleaner removes a diagnostic JSON object of an ended run with its use lock. It
//! has no default anywhere: a configuration that names it not, and no instruction that sets it,
//! leaves every JSON object as it is (the cleaner lists, asks and removes none). Settable; the
//! cleaner takes the value in effect at each pass start. Interface anchor `actingd-config` revision
//! 50: a Runtime before it refuses a file that names the key; a file that does not keeps its
//! revision.
//!
//! Workflow #513 (since 0.12.197): the frame classes' two dedup switches (`actingd-config` revision
//! 4) are settable too, and the cleaner takes them at each pass start as it takes the two ages. The
//! start-up assembly still parses them and holds their defaults, so their rows stay in
//! `existing.rs`.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::{DefaultSource, FilePath, KeyName, KeyRange, KeyRow, Settable, ValueType};
use actingcommand_contract::FactScalar;

/// `frame_retention_evidence_max_age_days`: 15 by default, `1..=3650`, settable.
pub const EVIDENCE_MAX_AGE_DAYS: &str = "frame_retention_evidence_max_age_days";

/// `frame_retention_diagnostic_max_age_days`: no default, `1..=3650`, settable.
pub const DIAGNOSTIC_MAX_AGE_DAYS: &str = "frame_retention_diagnostic_max_age_days";

/// `frame_retention_dedup_error`: whether each error window drops its interior near-duplicates.
pub const DEDUP_ERROR: &str = "frame_retention_dedup_error";

/// `frame_retention_dedup_lab`: whether Lab output drops its interior near-duplicates.
pub const DEDUP_LAB: &str = "frame_retention_dedup_lab";

/// A day at the least, ten years at the most.
const EVIDENCE_MAX_AGE_DAYS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 3_650 };

/// A day at the least, ten years at the most.
const DIAGNOSTIC_MAX_AGE_DAYS_RANGE: KeyRange = KeyRange::Integer { min: 1, max: 3_650 };

pub(crate) static ROWS: &[KeyRow] = &[
    KeyRow {
        name: KeyName::Exact(EVIDENCE_MAX_AGE_DAYS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: EVIDENCE_MAX_AGE_DAYS_RANGE,
        default: DefaultSource::File,
        settable: Settable::Yes,
        reader: "LN-7c Q",
        since: "0.12.17",
    },
    // No default: a file that does not name it renders no row, and an instruction sets it over
    // no base.
    KeyRow {
        name: KeyName::Exact(DIAGNOSTIC_MAX_AGE_DAYS),
        file_path: FilePath::Key,
        value_type: ValueType::Integer,
        range: DIAGNOSTIC_MAX_AGE_DAYS_RANGE,
        default: DefaultSource::None,
        settable: Settable::Yes,
        reader: "DIAG-EVICT",
        since: "0.12.168",
    },
];

/// `frame_retention_evidence_max_age_days` in effect, in days (its range is the key table's,
/// checked where a value enters the configuration).
pub(crate) fn evidence_max_age_days(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<u64, ConfigFailure> {
    match value(EVIDENCE_MAX_AGE_DAYS) {
        Some(FactScalar::Integer(days)) => u64::try_from(days).map_err(|_| {
            ConfigFailure::invalid_value(EVIDENCE_MAX_AGE_DAYS, ConfigValueProblem::OutOfRange)
        }),
        _ => Err(ConfigFailure::invalid_value(
            EVIDENCE_MAX_AGE_DAYS,
            ConfigValueProblem::WrongType,
        )),
    }
}

/// Workflow #513: the dedup switch `key` ([`DEDUP_ERROR`] or [`DEDUP_LAB`]) in effect; `None` when
/// the configuration does not carry it (a host started without actingd's manifest).
pub(crate) fn dedup(
    key: &str,
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<Option<bool>, ConfigFailure> {
    match value(key) {
        None => Ok(None),
        Some(FactScalar::Boolean(on)) => Ok(Some(on)),
        Some(_) => Err(ConfigFailure::invalid_value(
            key,
            ConfigValueProblem::WrongType,
        )),
    }
}

/// `frame_retention_diagnostic_max_age_days` in effect, in days; `None` when the configuration
/// does not carry the key (its range is the key table's, checked where a value enters the
/// configuration).
pub(crate) fn diagnostic_max_age_days(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<Option<u64>, ConfigFailure> {
    match value(DIAGNOSTIC_MAX_AGE_DAYS) {
        None => Ok(None),
        Some(FactScalar::Integer(days)) => u64::try_from(days).map(Some).map_err(|_| {
            ConfigFailure::invalid_value(DIAGNOSTIC_MAX_AGE_DAYS, ConfigValueProblem::OutOfRange)
        }),
        Some(_) => Err(ConfigFailure::invalid_value(
            DIAGNOSTIC_MAX_AGE_DAYS,
            ConfigValueProblem::WrongType,
        )),
    }
}
