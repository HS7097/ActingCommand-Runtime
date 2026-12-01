// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `instance device <alias>` (Workflow #479 INST-H; `contracts/install-cli.md`,
//! "Instances, the first slice", "What device drives an instance"): the device an instance of the
//! root's configuration is driven by, changed in one configuration candidate, which the module then
//! commits as `instance add` commits its own (`crate::rescue`), with the private binding file.
//!
//! - **What is asked** ([`Asked`]): the alias, and the handset's form (`--handset ios
//!   --device-key <key> [--device-group <name>] [--key-salt-env <NAME>]`) or the emulator's
//!   (`--mumu-index <n> --touch-backend <b> --capture-backend <b>`), never both (`conflicting`);
//!   the application id, optional, of the form the configuration's assembly takes.
//! - **What is refused before anything is written**, each `instance_invalid` of
//!   `install_instance_device`: an alias no entry of `instances` has (`alias`); an entry without its
//!   row of `policy.facts.instances`, which gives its game and server (`alias`, `config_key`); an
//!   emulator index another entry binds (`alias`, `instance_index`, `aliases`); the game and the
//!   server unbound, or no application id declared on the device's system, as for `instance add`.
//!   A run-time instruction the running Runtime holds for the instance that the new entry cannot
//!   carry is `instance_instruction_conflict` (`alias`, the instruction's `config_key`), one
//!   instruction per refusal ([`conflicting_instruction`]): the person clears it first.
//! - **The candidate** ([`compose`]): the live file's document with the instance's entry changed
//!   and nothing else: to a handset, its discovery keys, backends, `start_emulator`, endpoint and
//!   members only a device reached through adb has taken out and `device` (and, with a group,
//!   `device_group` and `idle: {action: "none"}`) put at the place of the first; back to an
//!   emulator, `device`, `device_group` and the `idle` a group's member is written with taken out
//!   and the index and the two backends put at the place of the first ([`changed_entry`]); the
//!   `application_id` written in its place. `alias`, `instance_id` and every other member stay as
//!   they are, in their order, so a change there and back gives the file's bytes again.

use super::files;
use super::instance_add::{
    self, ApplicationIdFrom, DeviceAsked, INSTANCES_KEY, POLICY_INSTANCES_KEY,
};
use super::plan::Loaded;
use super::state::Paths;
use crate::codes::{InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{SchedulingPauseReason, validate_instance_alias};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_runtime_config::{CAPTURE_BACKEND, DEVICE_GROUP, START_EMULATOR, TOUCH_BACKEND};
use serde::Serialize;
use serde_json::{Map, Value, json};

/// The command of every outcome here.
pub(crate) const DEVICE: InstallLocation = InstallLocation::InstanceDevice;

/// The pause reason of the changed instance after the start: it stays paused until a person
/// resumes it, as an added instance does with `instance.added`.
pub(crate) const DEVICE_CHANGED_PAUSE_REASON: &str = "instance.device_changed";

/// The members of an entry a handset never names (`contracts/device-binding.md`, "Device kind",
/// "An iOS handset"): the discovery keys, the endpoint, the backends, `start_emulator` and the
/// members only a device reached through adb has.
const NOT_A_HANDSETS: [&str; 18] = [
    "instance_index",
    "instance_name",
    "nemu_app_index",
    "host",
    "port",
    "connect",
    "serial",
    TOUCH_BACKEND,
    CAPTURE_BACKEND,
    START_EMULATOR,
    "adb_path",
    "command_timeout_ms",
    "maatouch_local_path",
    "minitouch_local_path",
    "push_touch_tool",
    "handshake_timeout_ms",
    "shutdown_timeout_ms",
    "tap_hold_ms",
];

/// An entry's device member.
const DEVICE_MEMBER: &str = "device";
/// An entry's idle member, which a group's member is written with.
const IDLE_MEMBER: &str = "idle";
/// The application member, written in its place.
const APPLICATION_MEMBER: &str = "application_id";
/// The id member, after which an application id an entry lacks is written.
const INSTANCE_ID_MEMBER: &str = "instance_id";

/// What the caller asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) alias: String,
    pub(crate) device: DeviceAsked,
    pub(crate) application_id: Option<String>,
}

impl Asked {
    /// The row's parameters: the alias required (`unusable` when it is no alias); the device's
    /// form ([`DeviceAsked::of`]); the application id as `instance add` reads it.
    pub(crate) fn of(params: Params<'_>) -> Result<Self, Outcome> {
        let alias = instance_add::required_text(params, "alias", "<alias>")?;
        if validate_instance_alias(&alias).is_err() {
            return Err(super::unusable("<alias>"));
        }
        Ok(Self {
            alias,
            device: DeviceAsked::of(params, &[])?,
            application_id: instance_add::application_id_of(params)?,
        })
    }
}

/// What the command changed: the instance, its game and server by its row, the device asked, the
/// application id written and where it came from, and the reason it is paused with after the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Changed {
    pub(crate) asked: Asked,
    pub(crate) instance_id: String,
    pub(crate) game: String,
    pub(crate) server: String,
    pub(crate) application_id: String,
    pub(crate) application_id_from: ApplicationIdFrom,
    pub(crate) pause_reason: SchedulingPauseReason,
}

/// [`Changed`] as a record: the device it is driven by now (`to`, `handset` or `emulator`), with a
/// handset's `device` and `device_group`, or an emulator's index and backends.
#[derive(Serialize)]
struct ChangedRecord<'a> {
    alias: &'a str,
    instance_id: &'a str,
    game: &'a str,
    server: &'a str,
    to: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance_index: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    touch_backend: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_backend: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_group: Option<&'a str>,
    pause_reason: &'a SchedulingPauseReason,
    application_id: &'a str,
    application_id_from: ApplicationIdFrom,
}

impl Changed {
    /// As the journal (`inputs.instance_device`) and the answer (`changed`) record it.
    pub(crate) fn value(&self) -> Value {
        let (to, emulator, handset) = match &self.asked.device {
            DeviceAsked::Emulator(emulator) => ("emulator", Some(emulator), None),
            DeviceAsked::Handset(handset) => ("handset", None, Some(handset)),
        };
        super::hold::record_value(ChangedRecord {
            alias: &self.asked.alias,
            instance_id: &self.instance_id,
            game: &self.game,
            server: &self.server,
            to,
            instance_index: emulator.map(|emulator| emulator.mumu_index),
            touch_backend: emulator.map(|emulator| emulator.touch_backend.as_str()),
            capture_backend: emulator.map(|emulator| emulator.capture_backend.as_str()),
            device: handset.map(|_| instance_add::ios_device()),
            device_group: handset.and_then(|handset| handset.device_group.as_deref()),
            pause_reason: &self.pause_reason,
            application_id: &self.application_id,
            application_id_from: self.application_id_from,
        })
    }
}

/// The candidate: what it changes and its bytes.
pub(crate) struct Composed {
    pub(crate) changed: Changed,
    pub(crate) bytes: Vec<u8>,
}

/// `instance_invalid` of `instance device`.
fn invalid() -> Outcome {
    super::refusal(DEVICE, InstallRefusal::InstanceInvalid)
}

/// The changed instance's pause reason.
pub(crate) fn pause_reason() -> Result<SchedulingPauseReason, Outcome> {
    SchedulingPauseReason::new(DEVICE_CHANGED_PAUSE_REASON)
        .map_err(|error| Outcome::new(error.code()))
}

/// The run-time instruction of `instructions` (`(config_key, value_json)`, the running Runtime's)
/// that the entry of `instance_id` cannot carry once it is driven by `device`, by its key: for a
/// handset, one of its touch backend, its capture backend or `start_emulator`, whatever its value;
/// for a handset that joins a group, also an `idle.action` other than `none`. Checked in that
/// order; an emulator's entry takes them all.
pub(crate) fn conflicting_instruction(
    instance_id: &str,
    device: &DeviceAsked,
    instructions: &[(String, String)],
) -> Option<String> {
    let DeviceAsked::Handset(handset) = device else {
        return None;
    };
    let key_of = |member: &str| actingcommand_runtime_config::instance_key(instance_id, member);
    let held = |key: &str| instructions.iter().find(|(named, _)| named == key);
    for member in [TOUCH_BACKEND, CAPTURE_BACKEND, START_EMULATOR] {
        let key = key_of(member);
        if held(&key).is_some() {
            return Some(key);
        }
    }
    if handset.device_group.is_some() {
        let key = key_of(actingcommand_runtime_config::idle::ACTION);
        if let Some((_, value)) = held(&key)
            && serde_json::from_str::<Value>(value).ok()
                != Some(json!(
                    actingcommand_runtime_config::IdleAction::None.as_str()
                ))
        {
            return Some(key);
        }
    }
    None
}

/// The entry `entry` driven by `device`, its application id `application_id` (see the module's
/// description): the members `device` cannot carry taken out, the new device's put at the place of
/// the first of them (at the end when the entry has none), the application id in its place, every
/// other member as it was, in its order.
pub(crate) fn changed_entry(
    entry: &Map<String, Value>,
    device: &DeviceAsked,
    application_id: &str,
) -> Map<String, Value> {
    let (removed, added) = match device {
        DeviceAsked::Handset(handset) => {
            let mut removed = NOT_A_HANDSETS.to_vec();
            removed.push(DEVICE_MEMBER);
            if handset.device_group.is_some() {
                removed.extend([DEVICE_GROUP, IDLE_MEMBER]);
            }
            (removed, instance_add::handset_members(handset))
        }
        DeviceAsked::Emulator(emulator) => {
            let mut removed = vec![
                DEVICE_MEMBER,
                "instance_index",
                TOUCH_BACKEND,
                CAPTURE_BACKEND,
            ];
            if entry.contains_key(DEVICE_GROUP) {
                removed.push(DEVICE_GROUP);
                if entry.get(IDLE_MEMBER) == Some(&instance_add::idle_none()) {
                    removed.push(IDLE_MEMBER);
                }
            }
            (removed, instance_add::emulator_members(emulator))
        }
    };
    let mut changed = Map::new();
    let mut placed = false;
    for (name, value) in entry {
        if removed.contains(&name.as_str()) {
            if !placed {
                changed.extend(added.iter().cloned());
                placed = true;
            }
            continue;
        }
        let value = if name == APPLICATION_MEMBER {
            json!(application_id)
        } else {
            value.clone()
        };
        changed.insert(name.clone(), value);
        // An entry that names no application id gets one after its id, where `instance add`
        // writes it.
        if name == INSTANCE_ID_MEMBER && !entry.contains_key(APPLICATION_MEMBER) {
            changed.insert(APPLICATION_MEMBER.to_owned(), json!(application_id));
        }
    }
    if !placed {
        changed.extend(added);
    }
    changed
}

/// Composes the candidate from the live configuration `loaded.config` for `asked`, refusing what
/// the module's description lists; `instructions` are the running Runtime's.
pub(crate) fn compose(
    paths: &Paths,
    loaded: &Loaded,
    asked: &Asked,
    instructions: &[(String, String)],
) -> Result<Composed, Outcome> {
    let config = &loaded.config;
    let instances = config
        .pointer("/instances")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid().config_key(INSTANCES_KEY))?;
    let unknown = || invalid().alias(asked.alias.clone());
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
    // Its game and its server, by its row.
    let rowless = || unknown().config_key(POLICY_INSTANCES_KEY);
    let row = config
        .pointer("/policy/facts/instances")
        .and_then(Value::as_array)
        .and_then(|rows| {
            rows.iter().find(|row| {
                row.get("instance_id").and_then(Value::as_str) == Some(asked.alias.as_str())
            })
        })
        .ok_or_else(rowless)?;
    let text = |member: &str| {
        row.get(member)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(rowless)
    };
    let (game, server) = (text("game_id")?, text("server_id")?);
    // An emulator's index: no other entry may bind it.
    if let DeviceAsked::Emulator(emulator) = &asked.device {
        let holders =
            instance_add::index_holders(instances, emulator.mumu_index, Some(asked.alias.as_str()));
        if !holders.is_empty() {
            return Err(unknown()
                .instance_index(emulator.mumu_index)
                .aliases(holders));
        }
    }
    // An instruction the new entry cannot carry: the person clears it first.
    if let Some(key) = conflicting_instruction(&instance_id, &asked.device, instructions) {
        return Err(
            super::refusal(DEVICE, InstallRefusal::InstanceInstructionConflict)
                .alias(asked.alias.clone())
                .config_key(key),
        );
    }
    let game_root = instance_add::bound(paths, config, &game, &server, DEVICE)?;
    let (application_id, application_id_from) = match &asked.application_id {
        Some(given) => (given.clone(), ApplicationIdFrom::Given),
        None => (
            instance_add::declared_application_id(
                &game_root,
                &game,
                &server,
                asked.device.system(),
                DEVICE,
            )?,
            ApplicationIdFrom::Declared,
        ),
    };
    let mut document = config.clone();
    let changed_members = changed_entry(entry, &asked.device, &application_id);
    if let Some(Value::Array(items)) = document.pointer_mut("/instances")
        && let Some(item) = items.get_mut(at)
    {
        *item = Value::Object(changed_members);
    }
    let live = files::read_all(&paths.config()).map_err(|cause| {
        super::refusal(DEVICE, InstallRefusal::ConfigUnreadable)
            .path(paths.config())
            .caused_by(cause)
    })?;
    Ok(Composed {
        changed: Changed {
            asked: asked.clone(),
            instance_id,
            game,
            server,
            application_id,
            application_id_from,
            pause_reason: pause_reason()?,
        },
        bytes: instance_add::encoded(&document, live.windows(2).any(|pair| pair == b"\r\n"))?,
    })
}
