// SPDX-License-Identifier: AGPL-3.0-only

//! `actingd ledger-maintenance verify --structure` (`contracts/ledger-maintenance.md`, "The structure
//! of the whole file"): the whole-file structure check alone, on a stopped Runtime, to its end. The
//! pass's deadline bounds only how it takes the state root; the check itself has no time limit, and
//! it reads no record, no State table and nothing of the root's kind.

use super::{
    LedgerMaintenanceFailure, LedgerMaintenanceOperation, LedgerMaintenanceRequest, Result, failure,
};
use crate::RuntimeClock;
use crate::codes::{HostCode, HostLocation};
use actingcommand_runtime_database::{
    DatabaseCode, DatabaseLocation, RuntimeDatabase, StructureCheck, StructureDamage,
    StructureProgress,
};
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;

/// The answer of a structure check that ran to its end and found nothing.
#[derive(Debug, Clone, Serialize)]
pub struct LedgerStructureReceipt {
    /// `verified-structure`.
    pub status: &'static str,
    pub activated: bool,
}

/// `look` is asked before the check begins and every thousand steps of it; the first `true` stops
/// the check (`RuntimeDatabase::check_structure`). A file with damage is `state_database_corrupt`
/// with [`LedgerMaintenanceFailure::structure_damage`], and a check stopped before it found any
/// `maintenance_check_interrupted`.
pub(crate) fn run(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    request: &LedgerMaintenanceRequest,
    look: impl FnMut(StructureProgress) -> bool + Send + 'static,
) -> Result<LedgerStructureReceipt> {
    super::validate_request(request)?;
    if request.operation != LedgerMaintenanceOperation::Verify
        || request.full
        || request.frame_query
    {
        return Err(failure(
            HostCode::MaintenanceArgumentsInvalid,
            HostLocation::ValidateLedgerMaintenance,
        ));
    }
    super::hold(
        root,
        installation_root,
        salt,
        clock,
        request.limits,
        |_, _, _| {
            let database = RuntimeDatabase::open_existing_unchecked(root)?;
            match database.check_structure(look)? {
                StructureCheck::Sound => Ok(LedgerStructureReceipt {
                    status: "verified-structure",
                    activated: false,
                }),
                StructureCheck::Damaged(damage) => Err(damaged(damage)),
                StructureCheck::Stopped => Err(interrupted()),
            }
        },
    )
}

fn damaged(damage: StructureDamage) -> LedgerMaintenanceFailure {
    let mut refused = failure(
        DatabaseCode::StateDatabaseCorrupt,
        DatabaseLocation::VerifyExistingDatabase,
    );
    refused.outcome = refused.outcome.count(damage.findings.len());
    refused.cause.push_str(&format!(
        ": findings={} findings_complete={}: {}",
        damage.findings.len(),
        damage.complete,
        damage.findings.join("; ")
    ));
    refused.structure = Some(Box::new(damage));
    refused
}

fn interrupted() -> LedgerMaintenanceFailure {
    let mut refused = failure(
        HostCode::MaintenanceCheckInterrupted,
        DatabaseLocation::VerifyExistingDatabase,
    );
    refused
        .cause
        .push_str("; the check did not reach its end and says nothing about the file");
    refused
}
