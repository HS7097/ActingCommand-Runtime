// SPDX-License-Identifier: AGPL-3.0-only

//! Offline `actingd unlock-owner` (`contracts/actingd-unlock-owner.md`).

use crate::codes::HostLocation;
use crate::events::RuntimeEvents;
use crate::owner::{OwnerUnlock, unlock_retained_owner};
use crate::{RuntimeClock, RuntimeHostError, RuntimeHostResult};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Location;
use actingcommand_contract::{
    AuditInput, ClientPayloadDraft, EventActor, EventSeverity, EventSource, OriginModule,
    OwnerEpoch, OwnerResourceDisposition, OwnerUnlockActor, RuntimeErrorCode,
};
use actingcommand_ledger::{GlobalLedgerError, LedgerMaintenance};
use actingcommand_runtime_database::{MaintenanceLimits, RuntimeDatabase, RuntimeDatabaseError};
use std::path::Path;
use std::sync::Arc;

/// The retained epoch the operator unlocked and the owner journal revision that did it.
#[derive(Debug, Clone)]
pub struct OwnerUnlockReceipt {
    pub owner_epoch: OwnerEpoch,
    pub previous_resource_disposition: OwnerResourceDisposition,
    pub revision: u64,
}

#[derive(Debug, Clone)]
pub struct OwnerUnlockFailure {
    pub error: RuntimeHostError,
    /// `unlock_owner_file` up to and including the owner journal append, `unlock_owner_ledger`
    /// for the fact (Workflow #378 A2-P; unlock-owner v1 prints them as `journal` / `ledger`).
    pub stage: Location,
    /// The unlock record is durable; the next start takes the epoch over regardless.
    pub journal_appended: bool,
}

/// `installation_root`: Workflow #453 S11, the installation root the command runs from, if any:
/// before the owner lock is taken the state root's installation record is checked as a start
/// checks it, and nothing is minted or claimed.
///
/// `limits`: #285 S2, what a start's ledger open is held to (`ledger_open_limits`). Only the record
/// of the unlock is held to them, so a failure to have them is that record's, looked at once the
/// unlock stands: nothing but the owner journal and its lock decides whether the owner is unlocked.
pub(crate) fn run(
    root: &Path,
    installation_root: Option<&Path>,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    actor: OwnerUnlockActor,
    confirmed: bool,
    limits: RuntimeHostResult<MaintenanceLimits>,
) -> Result<OwnerUnlockReceipt, OwnerUnlockFailure> {
    let refused = |error| OwnerUnlockFailure {
        error,
        stage: HostLocation::UnlockOwnerFile.location(),
        journal_appended: false,
    };
    crate::state_root_installation::check_state_root_installation(installation_root, root)
        .map_err(refused)?;
    let unlocked = unlock_retained_owner(root, confirmed).map_err(refused)?;
    // The fact is recorded under the still-held owner lock. No new epoch is acquired, so
    // the confirmed epoch remains the last record and the next start takes it over.
    limits
        .and_then(|limits| record(root, salt, clock, limits, actor, &unlocked))
        .map_err(|error| OwnerUnlockFailure {
            error,
            stage: HostLocation::UnlockOwnerLedger.location(),
            journal_appended: true,
        })?;
    Ok(OwnerUnlockReceipt {
        owner_epoch: unlocked.owner_epoch,
        previous_resource_disposition: unlocked.previous_resource_disposition,
        revision: unlocked.revision,
    })
}

/// Opens the existing ledger as a start does and appends the fact. #285 S2: that open runs no check
/// of the whole database file, whose time grows with the file and which no deadline stops: while it
/// ran the unlock already stood, the owner lock was still held here and nothing could start. The
/// open authenticates what a start's authenticates (the keyed meta row, the end of the stored rows
/// and the newest records), and its deadline counts from the opened database, as a start's does.
fn record(
    root: &Path,
    salt: &[u8],
    clock: Arc<dyn RuntimeClock>,
    limits: MaintenanceLimits,
    actor: OwnerUnlockActor,
    unlocked: &OwnerUnlock,
) -> RuntimeHostResult<()> {
    let events = RuntimeEvents::new(salt, Arc::clone(&clock))?;
    // Existing storage only: the retained owner already ran on this root.
    let database =
        Arc::new(RuntimeDatabase::open_existing_for_start(root).map_err(database_error)?);
    let deadline = limits.deadline().map_err(database_error)?;
    let maintenance =
        LedgerMaintenance::acquire(root, false, limits, deadline).map_err(ledger_error)?;
    if !maintenance.formal_ready(&database).map_err(ledger_error)? {
        return Err(RuntimeHostError::fatal(
            SharedCode::LedgerMigrationRequired,
            HostLocation::SelectRuntimeStorage,
            RuntimeErrorCode::LedgerFailure,
        ));
    }
    let owner_id = format!(
        "actingd-unlock-owner-{}-{}",
        std::process::id(),
        clock.sample()?.unix_ms
    );
    // Workflow #375 R5a: the writer open reads no artifact material.
    let ledger = maintenance
        .open_writer(database, owner_id)
        .map_err(ledger_error)?;
    let appended = events
        .system_links()
        .and_then(|links| {
            events.draft(
                EventSeverity::Info,
                EventSource::Cli,
                OriginModule::Runtime,
                EventActor::User,
                links,
                ClientPayloadDraft::owner_unlock(
                    unlocked.owner_epoch,
                    unlocked.previous_resource_disposition,
                    actor,
                    AuditInput::new(),
                ),
            )
        })
        .and_then(|draft| events.sanitize(draft))
        .and_then(|draft| ledger.append(draft).map(drop).map_err(ledger_error));
    match (appended, ledger.close().map_err(ledger_error)) {
        (Err(error), Err(closed)) => {
            Err(error.with_related_failure("close_unlock_ledger", &closed))
        }
        (appended, closed) => appended.and(closed),
    }
}

fn ledger_error(error: GlobalLedgerError) -> RuntimeHostError {
    RuntimeHostError::relayed_fatal(
        error.code(),
        error.operation(),
        RuntimeErrorCode::LedgerFailure,
    )
    .with_native_detail(format!("{error:?}"))
}

fn database_error(error: RuntimeDatabaseError) -> RuntimeHostError {
    RuntimeHostError::fatal(
        error.code(),
        error.operation(),
        RuntimeErrorCode::LedgerFailure,
    )
    .with_native_detail(format!("{error:?}"))
}
