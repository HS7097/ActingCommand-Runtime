// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `instance remove <alias>` (Workflow #513 B1-3b; the coordinator's rulings
//! of 12-04 to 12-06 on board #513, 88 to 98; `contracts/install-cli.md`, "Removing an instance"):
//! one instance taken out of the root's configuration in one candidate, which the module then
//! commits to a running Runtime without a restart (`crate::rescue`, `super::instance_change`). No
//! restart path is this command's: what the Runtime does not take without a restart is refused,
//! naming `config replace` of the candidate ([`way_out`]) while the live file is still the one it
//! was composed from (fix round 1, ruling 101).
//!
//! - **What is asked** ([`Asked`]): the alias, required, of the alias's form (`unusable`
//!   otherwise).
//! - **What is refused before anything is written**, each `instance_invalid` of
//!   `install_instance_remove`: an alias no entry of `instances` has (`alias`); an entry without its
//!   id or without its row of `policy.facts.instances`, which gives its game and server (`alias`,
//!   `config_key`); a configuration without either list (`config_key`). External runners L1: and one
//!   an external runner is attached to (`alias`, `config_key` `external_runners`, `external_runner`),
//!   by `crate::rescue`, whose answer names the removal of each such runner.
//! - **The candidate** ([`compose`]): the live file's document without the instance's entry and its
//!   row, every other member as it was, in its order, with the live file's line ends (ruling 89, as
//!   ruling 106 reads it: every other value and the members' order unchanged; the file is written
//!   whole, as `instance add` writes its own; a rule that still names the alias is the dry run's to
//!   refuse).
//! - **Its record** ([`Removed::value`]): the alias, the instance id, the game and the server by its
//!   row, those members of its entry `instance add` takes again (its index, its two backends, its
//!   application id), and the reason its hold pauses it with ([`REMOVING_PAUSE_REASON`]); the
//!   journal's input `instance_remove`. Workflow #513 hot slice 5: a handset's `device` and
//!   `device_group` too.
//! - **A handset** (Workflow #513 hot slice 5, since 0.12.198; `contracts/install-cli.md`, "The
//!   applications of one phone"): its row of the private binding file goes with its entry, in the same
//!   operation (`crate::rescue`), after the configuration: a stop between the two leaves a row of an
//!   alias no handset has, as `instance add` leaves one, never a handset the file does not bind.

use super::files;
use super::instance_add::{self, INSTANCES_KEY, POLICY_INSTANCES_KEY};
use super::plan::Loaded;
use super::state::Paths;
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{SchedulingPauseReason, validate_instance_alias};
use actingcommand_lab_ops::core_reads::Params;
use serde_json::{Map, Value, json};
use std::path::Path;

/// The command of every outcome here.
pub(crate) const REMOVE: InstallLocation = InstallLocation::InstanceRemove;

/// Ruling 90: the reason the removal's hold pauses its target with, until the apply takes the
/// instance (and its pause row) away.
pub(crate) const REMOVING_PAUSE_REASON: &str = "instance.removing";

/// The members of the removed entry its record keeps, those `instance add` takes again, in that
/// order.
const TAKEN_AGAIN: [&str; 4] = [
    "instance_index",
    "touch_backend",
    "capture_backend",
    "application_id",
];

/// Hot slice 5: the members only a handset's record keeps beside them: its device, which tells
/// `super::instance_change` that `instance add` again asks for the phone, and its group.
const HANDSETS_OWN: [&str; 2] = ["device", actingcommand_runtime_config::DEVICE_GROUP];

/// The removal's pause reason ([`REMOVING_PAUSE_REASON`]).
pub(crate) fn pause_reason() -> Result<SchedulingPauseReason, Outcome> {
    SchedulingPauseReason::new(REMOVING_PAUSE_REASON).map_err(|error| Outcome::new(error.code()))
}

/// What the caller asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) alias: String,
}

impl Asked {
    /// The row's one parameter: the alias required (`unusable` when it is no alias).
    pub(crate) fn of(params: Params<'_>) -> Result<Self, Outcome> {
        let alias = instance_add::required_text(params, "alias", "<alias>")?;
        if validate_instance_alias(&alias).is_err() {
            return Err(super::unusable("<alias>"));
        }
        Ok(Self { alias })
    }
}

/// What the command removes: the instance, its game and server by its row, and the members of its
/// entry `instance add` takes again, by name, in [`TAKEN_AGAIN`]'s order. Hot slice 5: whether it is a
/// handset, whose row of the private binding file goes too; then [`HANDSETS_OWN`]'s after them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Removed {
    pub(crate) alias: String,
    pub(crate) instance_id: String,
    pub(crate) game: String,
    pub(crate) server: String,
    pub(crate) taken_again: Vec<(String, Value)>,
    pub(crate) handset: bool,
}

impl Removed {
    /// As the journal (`inputs.instance_remove`) records it; `super::instance_change` names
    /// `instance add` again from it.
    pub(crate) fn value(&self) -> Value {
        let mut record = json!({
            "alias": self.alias,
            "instance_id": self.instance_id,
            "game": self.game,
            "server": self.server,
        });
        for (name, value) in &self.taken_again {
            record[name.as_str()] = value.clone();
        }
        record["pause_reason"] = json!(REMOVING_PAUSE_REASON);
        record
    }
}

/// The candidate: what it removes and its bytes.
pub(crate) struct Composed {
    pub(crate) removed: Removed,
    pub(crate) bytes: Vec<u8>,
}

/// Composes the candidate from the live configuration `loaded.config` for `asked`, refusing
/// (`instance_invalid`) what the module's description lists.
pub(crate) fn compose(paths: &Paths, loaded: &Loaded, asked: &Asked) -> Result<Composed, Outcome> {
    let config = &loaded.config;
    let invalid = || super::refusal(REMOVE, InstallRefusal::InstanceInvalid);
    let unknown = || invalid().alias(asked.alias.clone());
    let instances = config
        .pointer("/instances")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid().config_key(INSTANCES_KEY))?;
    let at = instances
        .iter()
        .position(|entry| entry.get("alias").and_then(Value::as_str) == Some(asked.alias.as_str()))
        .ok_or_else(unknown)?;
    let entry = instances[at].as_object().ok_or_else(unknown)?;
    let instance_id = entry
        .get("instance_id")
        .and_then(Value::as_str)
        .ok_or_else(unknown)?
        .to_owned();
    let rowless = || unknown().config_key(POLICY_INSTANCES_KEY);
    let rows = config
        .pointer("/policy/facts/instances")
        .and_then(Value::as_array)
        .ok_or_else(rowless)?;
    let row_at = rows
        .iter()
        .position(|row| {
            row.get("instance_id").and_then(Value::as_str) == Some(asked.alias.as_str())
        })
        .ok_or_else(rowless)?;
    let text = |member: &str| {
        rows[row_at]
            .get(member)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(rowless)
    };
    let (game, server) = (text("game_id")?, text("server_id")?);
    let handset = instance_add::handset_system(&instances[at]).is_some();
    let taken_again = TAKEN_AGAIN
        .iter()
        .chain(HANDSETS_OWN.iter().filter(|_| handset))
        .filter_map(|name| {
            entry
                .get(*name)
                .map(|value| ((*name).to_owned(), value.clone()))
        })
        .collect();
    let mut document = config.clone();
    for (pointer, index) in [("/instances", at), ("/policy/facts/instances", row_at)] {
        if let Some(Value::Array(items)) = document.pointer_mut(pointer)
            && index < items.len()
        {
            items.remove(index);
        }
    }
    let live = files::read_all(&paths.config()).map_err(|cause| {
        super::refusal(REMOVE, InstallRefusal::ConfigUnreadable)
            .path(paths.config())
            .caused_by(cause)
    })?;
    Ok(Composed {
        removed: Removed {
            alias: asked.alias.clone(),
            instance_id,
            game,
            server,
            taken_again,
            handset,
        },
        bytes: instance_add::encoded(&document, live.windows(2).any(|pair| pair == b"\r\n"))?,
    })
}

/// Ruling 88: the way out a refusal of the removal names, beside the answer's other members: `config
/// replace` of `candidate`, the configuration without the instance, which takes the restart path
/// (`next.config_replace`, the rescue row's words). Fix round 1 (the coordinator's ruling 101): the
/// candidate holds only for the live file it was composed from (as `loaded` read it), so the way out
/// is named only while the live file is still that one; else `config_base_changed` naming it, and
/// no way out. External runners E3: the refusal is the command `command`'s (a change of an external
/// runner that needs a restart names the same way out).
pub(crate) fn way_out(
    paths: &Paths,
    loaded: &Loaded,
    candidate: &Path,
    command: InstallLocation,
) -> Result<Map<String, Value>, Outcome> {
    let live = paths.config();
    let base = loaded
        .config_sha256
        .strip_prefix("sha256:")
        .unwrap_or(&loaded.config_sha256);
    if !files::sha256_file(&live).is_ok_and(|(sha256, _)| sha256 == base) {
        return Err(super::refusal(command, InstallRefusal::ConfigBaseChanged).path(&live));
    }
    let mut members = Map::new();
    members.insert(
        "next".to_owned(),
        json!({"config_replace": ["config", "replace", files::plain(candidate)]}),
    );
    Ok(members)
}
