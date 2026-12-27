// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 (since 0.12.197): the two capacity thresholds in effect
//! (`contracts/capacity-admission.md`). The start-up assembly parses the file's pair and its
//! defaults and hangs both rows in the key table (`existing.rs`); an instruction may change either
//! while the Runtime runs, and the host's capacity monitor takes the pair in effect before the
//! instruction is answered. A start's first capacity check runs before any instruction value is
//! restored, so it is held to the file's pair.

use crate::codes::ConfigValueProblem;
use crate::effective::ConfigFailure;
use crate::table::KeyRange;
use actingcommand_contract::{CapacityThresholds, FactScalar};

/// The section's name: the first segment of its two keys.
pub const SECTION: &str = "capacity_thresholds";
/// Free bytes under which new work and new bytes are refused.
pub const HARD_BYTES: &str = "capacity_thresholds.hard_bytes";
/// Free bytes under which a volume is under pressure; above the hard ones.
pub const SOFT_BYTES: &str = "capacity_thresholds.soft_bytes";

/// A byte at the least.
pub(crate) const BYTES: KeyRange = KeyRange::Integer {
    min: 1,
    max: i64::MAX,
};

/// The pair in effect, checked as the contract checks it (`0 < hard_bytes < soft_bytes`); a broken
/// rule is `config_value_invalid` (`section_check`) for the hard one. `None` when the configuration
/// does not carry the two keys (a host started without actingd's manifest).
pub(crate) fn in_effect(
    value: &dyn Fn(&str) -> Option<FactScalar>,
) -> Result<Option<CapacityThresholds>, ConfigFailure> {
    let (Some(hard), Some(soft)) = (value(HARD_BYTES), value(SOFT_BYTES)) else {
        return Ok(None);
    };
    let thresholds = CapacityThresholds {
        hard_bytes: bytes(HARD_BYTES, &hard)?,
        soft_bytes: bytes(SOFT_BYTES, &soft)?,
    };
    thresholds
        .validate()
        .map_err(|_| ConfigFailure::invalid_value(HARD_BYTES, ConfigValueProblem::SectionCheck))?;
    Ok(Some(thresholds))
}

fn bytes(key: &str, value: &FactScalar) -> Result<u64, ConfigFailure> {
    match value {
        FactScalar::Integer(bytes) => u64::try_from(*bytes)
            .map_err(|_| ConfigFailure::invalid_value(key, ConfigValueProblem::OutOfRange)),
        _ => Err(ConfigFailure::invalid_value(
            key,
            ConfigValueProblem::WrongType,
        )),
    }
}
