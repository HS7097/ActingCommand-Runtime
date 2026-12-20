// SPDX-License-Identifier: AGPL-3.0-only

//! A pause lifted by hand (0.12.183; `runtime-client` 36; the owner's direction of 12-20 that a
//! paused task a person checked may be lifted; the coordinator's rulings of 12-20 on lifting a
//! pause by hand, items 2 to 5 and 10; `contracts/lab-two-entries.md` §9.3, "Lifting a pause by
//! hand"): the core row `task lift <instance> <task> [--decision <id>] [--reason <word>]`
//! (`ac_task_lift`), which `core_ops` serves.
//!
//! - The word is one of a closed list (`checked` when none is given); any other word, or a value
//!   that is no text, is refused before the Runtime is reached.
//! - The request is sent only to a Runtime whose program root's manifest declares `runtime-client`
//!   [`LIFT_REVISION`] or later ([`lift_served`]); any other root, or none, is refused before
//!   anything is sent (`runtime_operation_unsupported`, operation `task_pause_lift`).
//! - One status read resolves the instance. The answer is the Runtime's: the pause lifted (its
//!   dispatch, why it paused, its failure, the word, whether this call recorded it) beside the
//!   request's success code; a refusal is the refused receipt beside its outcome.

use crate::codes::ActingctlCode;
use crate::runtime_facts;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_client::ClientCode;
use std::path::Path;

/// The row.
pub const ROW: &str = "task lift";
/// The `runtime-client` revision from which a Runtime serves `LiftTaskPause`.
pub const LIFT_REVISION: u64 = 36;
/// The developer text of a Runtime that does not serve the row.
pub const UNSERVED_TEXT: &str = "the install root's Runtime does not declare runtime-client 36 or \
                                 later, which lifts a paused task by hand: update the Runtime";

/// Whether the Runtime of the install root `root` serves `LiftTaskPause`: its
/// `runtime\BUILD-MANIFEST.json` declares `runtime-client` [`LIFT_REVISION`] or later
/// (`runtime_facts::runtime_client_max`; the Runtime itself carries no revision a client could
/// read). Any other root is refused before anything is sent: `runtime_operation_unsupported` with
/// the operation `task_pause_lift`, caused by `install_root_unresolved` without a root and by
/// `install_build_manifest_unreadable` (the manifest, caused by the read's failure) when the
/// manifest cannot be read; a manifest that declares less, or no manifest that declares any, is the
/// refusal alone. The precedent of a realtime takeover's (`takeover::realtime_served`).
pub fn lift_served(root: Option<&Path>) -> Result<(), Outcome> {
    let unsupported = || {
        Outcome::new(ClientCode::RuntimeOperationUnsupported)
            .operation(ContractLocation::TaskPauseLift.location())
    };
    let Some(root) = root else {
        return Err(unsupported().caused_by(Outcome::new(ActingctlCode::InstallRootUnresolved)));
    };
    match runtime_facts::runtime_client_max(root) {
        Ok(Some(max)) if max >= LIFT_REVISION => Ok(()),
        Ok(_) => Err(unsupported()),
        Err(cause) => Err(unsupported().caused_by(
            Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                .path(runtime_facts::manifest_of(root))
                .caused_by(cause),
        )),
    }
}
