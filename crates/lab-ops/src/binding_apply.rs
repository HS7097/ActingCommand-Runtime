// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 hot slice 6 (since 0.12.200; `contracts/device-binding.md`, "Choosing a device"):
//! what the Runtime that runs on a state root does of a handset's binding `devices bind` or `devices
//! unbind` just wrote into its private binding file. It is asked to take the file in use
//! (`ApplyInstanceChange`, `runtime-client` [`APPLY_REVISION`]), which the core rows of the two
//! commands do on their caller's connection (`core_ops`).
//!
//! The request names the configuration file by its hash, and it is sent only when that file is the one
//! the Runtime uses (its `config.selection`): the private file's row is then the only difference
//! there can be, and no edit of the configuration somebody still waits with is taken in use with it.

use crate::codes::ActingctlCode;
use crate::front::Connection;
use crate::overview::running_selection;
use crate::{devices, runtime_facts};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{CONFIG_SELECTION_FACT_KEY, InstanceChange, RuntimeReceiptState};
use actingcommand_runtime_client::{
    ClientCode, ClientLocation, RuntimeClient, RuntimeClientResult,
};
use serde_json::Value;
use std::path::Path;

/// The `runtime-client` revision from which a Runtime serves `ApplyInstanceChange`. One before 0.12.200
/// refuses a handset bound anew (`unsupported_change`): its next start takes it.
pub const APPLY_REVISION: u64 = 21;
/// The value of the Runtime's refusal of a change that says why, and its word while somebody has the
/// phone.
const CHANGE_PROBLEM: &str = "instance_change_problem";
const NOT_QUIET_PROBLEM: &str = "instance_not_quiet";

/// What came of asking.
#[derive(Debug, Clone)]
pub enum Asked {
    /// No Runtime runs on the state root: the next start reads the file.
    NoRuntime,
    /// The Runtime took the binding in use.
    InEffect,
    /// The Runtime changed nothing, and its next start takes the file: it refused what only a start
    /// takes, or it was not asked. Why.
    AtNextStart(Outcome),
    /// The Runtime changed nothing: somebody has the phone. Its refusal.
    InUse(Outcome),
    /// The change was asked for and no answer settles it. The client's failure.
    Unknown(Outcome),
}

/// Asks the Runtime of `state_root`, whose install root is `root`, on `connection`, to take the private
/// binding file as it is now.
pub fn ask(root: Option<&Path>, state_root: &Path, connection: Connection<'_>) -> Asked {
    // In full whatever detail the caller prints: the refusal's word is read here.
    let client = match connection.reach(state_root, |config| config) {
        Ok(client) => client,
        Err(error) => {
            let outcome = error.outcome();
            let stopped = outcome.is(ClientCode::RuntimeInfoUnavailable)
                || outcome.is(ClientCode::RuntimeConnectFailed);
            return if stopped {
                Asked::NoRuntime
            } else {
                Asked::AtNextStart(outcome)
            };
        }
    };
    match served(root).and_then(|()| file_in_use(&client, root)) {
        Ok(config_sha256) => settled(client.apply_instance_change(&config_sha256, None, false)),
        Err(outcome) => Asked::AtNextStart(outcome),
    }
}

/// Whether the Runtime of the install root `root` serves the request, as `task_lift::lift_served` reads
/// it: `runtime_operation_unsupported` when its manifest declares less or none, or cannot be read.
fn served(root: Option<&Path>) -> Result<(), Outcome> {
    let unsupported = || {
        Outcome::new(ClientCode::RuntimeOperationUnsupported)
            .operation(ClientLocation::RuntimeApplyInstanceChange.location())
    };
    let Some(root) = root else {
        return Err(unsupported().caused_by(Outcome::new(ActingctlCode::InstallRootUnresolved)));
    };
    match runtime_facts::runtime_client_max(root) {
        Ok(Some(max)) if max >= APPLY_REVISION => Ok(()),
        Ok(_) => Err(unsupported()),
        Err(cause) => Err(unsupported().caused_by(
            Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                .path(runtime_facts::manifest_of(root))
                .caused_by(cause),
        )),
    }
}

/// The hash of the selected configuration file, which is the one the Runtime uses; another one is
/// `config_generation_mismatch` with the file (module documentation), as the overview warns of it.
fn file_in_use(client: &RuntimeClient, root: Option<&Path>) -> Result<String, Outcome> {
    let (config, bytes) = devices::selected_configuration(root)?;
    let config_sha256 = actingcommand_runtime_config::sha256_text(&bytes);
    let facts = runtime_facts::read(client, &[CONFIG_SELECTION_FACT_KEY], root)
        .map_err(|error| error.outcome())?;
    if running_selection(&facts.snapshot, "config_sha256") != Some(config_sha256.as_str()) {
        return Err(Outcome::new(ActingctlCode::ConfigGenerationMismatch).path(&config));
    }
    Ok(config_sha256)
}

/// What an answered or failed apply leaves: a refusal (a Denied receipt) changed nothing.
fn settled(applied: RuntimeClientResult<InstanceChange>) -> Asked {
    let error = match applied {
        // Whatever it names, the two files it was read from are in use.
        Ok(_) => return Asked::InEffect,
        Err(error) => error,
    };
    let outcome = error.outcome();
    let denied = error
        .received_receipt()
        .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied);
    if !denied {
        Asked::Unknown(outcome)
    } else if problem(&outcome) == Some(NOT_QUIET_PROBLEM) {
        Asked::InUse(outcome)
    } else {
        Asked::AtNextStart(outcome)
    }
}

/// The `instance_change_problem` of the Runtime's refusal in `outcome`: its own, or that of a cause
/// below it.
fn problem(outcome: &Outcome) -> Option<&str> {
    outcome
        .value(CHANGE_PROBLEM)
        .and_then(Value::as_str)
        .or_else(|| {
            outcome
                .causes()
                .iter()
                .find_map(|link| problem(link.outcome()))
        })
}
