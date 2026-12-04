// SPDX-License-Identifier: AGPL-3.0-only

//! #503 INST-DISK (0.12.132; `contracts/install-cli.md`, "The state disk before a restart"): an
//! operation that stops the Runtime and starts it again holds the free space of the volume that
//! holds the state root to the soft line of the configuration's `capacity_thresholds` before it
//! pauses an instance, closes the Runtime or swaps a file, and so does the plan of such an update
//! or rollback. The Runtime's own capacity admission refuses a start below its hard line
//! (`contracts/capacity-admission.md`): a stop on a full state disk would leave no Runtime, the old
//! build's start refused as the new one's. Below the line the operation is refused
//! `state_disk_low`, a free space that cannot be read `state_disk_unreadable`; nothing is touched
//! either way. The volume and its free space are read by the Runtime's own capacity sampler,
//! through the host ([`Host::state_disk_free`]). Not a guard: no `--ack-guard` passes it, and the
//! rescue module refuses as `actingctl install` does. Nothing here writes anything.

use super::host::Host;
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::CapacityThresholds;
use actingcommand_contract::outcome::Outcome;
use serde_json::Value;
use std::path::Path;

/// The configuration member of the Runtime's capacity lines (`{hard_bytes, soft_bytes}`).
pub(crate) const THRESHOLDS_MEMBER: &str = "capacity_thresholds";

/// The soft line of the configuration `config` (the file `path`), read as actingd reads it: absent
/// or `null`, the default (2 GiB); otherwise both members and no other, integers with `0 <
/// hard_bytes < soft_bytes`. One actingd would refuse is `config_unreadable` of `operation`
/// (`path`, `config_key` `capacity_thresholds`; a member that does not parse, its parse as the
/// cause): such a file refuses the Runtime's start too.
pub(crate) fn soft_line(
    config: &Value,
    path: &Path,
    operation: InstallLocation,
) -> Result<u64, Outcome> {
    let unreadable = || {
        super::refusal(operation, InstallRefusal::ConfigUnreadable)
            .path(path)
            .config_key(THRESHOLDS_MEMBER)
    };
    let thresholds = match config.get(THRESHOLDS_MEMBER) {
        None | Some(Value::Null) => CapacityThresholds::default(),
        Some(given) => serde_json::from_value::<CapacityThresholds>(given.clone())
            .map_err(|error| unreadable().caused_by(super::files::json_failure(&error)))?,
    };
    thresholds.validate().map_err(|_| unreadable())?;
    Ok(thresholds.soft_bytes)
}

/// Refuses `operation` when the volume that holds `state_root` has less free space than the soft
/// line of `config` (the file `config_path`): `state_disk_low` (`path` the state root,
/// `free_bytes`, `limit_bytes` the line), or `state_disk_unreadable` (`path`, `limit_bytes`, the
/// read's failure as the cause) when the free space cannot be read. The free space is read once,
/// after the line: a configuration whose line cannot be read reads no disk.
pub(crate) fn refuse_low(
    host: &dyn Host,
    config: &Value,
    config_path: &Path,
    state_root: &Path,
    operation: InstallLocation,
) -> Result<(), Outcome> {
    let soft = soft_line(config, config_path, operation)?;
    let free = host.state_disk_free(state_root).map_err(|cause| {
        super::refusal(operation, InstallRefusal::StateDiskUnreadable)
            .path(state_root)
            .limit_bytes(soft)
            .caused_by(cause)
    })?;
    if free < soft {
        return Err(super::refusal(operation, InstallRefusal::StateDiskLow)
            .path(state_root)
            .free_bytes(free)
            .limit_bytes(soft));
    }
    Ok(())
}
