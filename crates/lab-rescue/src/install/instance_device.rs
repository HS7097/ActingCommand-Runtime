// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `instance device <alias>` (Workflow #479 INST-H; `contracts/install-cli.md`,
//! "Instances, the first slice", "What device drives an instance"): the device an instance of the
//! root's configuration is driven by, changed in one configuration candidate, which the module then
//! commits as `instance add` commits its own (`crate::rescue`), with the private binding file.
//!
//! - **What is asked** ([`Asked`]): the alias, and the handset's form (`--handset ios
//!   --device-key <key> [--device-group <name>] [--key-salt-env <NAME>]`) or the emulator's
//!   (`--mumu-index <n> --touch-backend <b> --capture-backend <b>`), never both (`conflicting`);
//!   the application id, optional, of the form the configuration's assembly takes. Fix round 1:
//!   or `--restore`, alone (beside any of those `conflicting`): the emulator's entry put back as it
//!   was ([`Change::Restore`]). Workflow #479 INST-HA: or an Android handset's form, `--handset
//!   android --device-key <key> --touch-backend <b> --capture-backend <b> [--device-group <name>]
//!   [--key-salt-env <NAME>]` (`instance add`'s; Workflow #437 AG-2: `--device-group` as for an
//!   iOS handset): to it the discovery keys, the endpoint, `start_emulator` and the backends go,
//!   the members of a device reached through adb stay, and its two backends and `device` (and,
//!   with a group, `device_group` and `idle: {action: "none"}`) are put at the place of the first.
//!   Workflow #437 AG-2 (the coordinator's rulings of 12-05): this command is the one way an Android
//!   handset that runs alone joins a group, which takes the restart path (`crate::rescue`).
//! - **What is refused before anything is written**, each `instance_invalid` of
//!   `install_instance_device`: an alias no entry of `instances` has (`alias`); an entry without its
//!   row of `policy.facts.instances`, which gives its game and server (`alias`, `config_key`); an
//!   emulator index another entry binds (`alias`, `instance_index`, `aliases`); the game and the
//!   server unbound, or no application id declared on the device's system, as for `instance add`.
//!   A `start_emulator` instruction the running Runtime holds for an instance made a handset is
//!   `instance_instruction_conflict` (`alias`, its `config_key`, [`conflicting_instruction`]); fix
//!   round 1: every other instruction is judged in the hold, after the pause and before the close,
//!   by the start's own restore over the candidate (`super::config_swap::instructions_refusal`):
//!   the person clears what is in the way first.
//! - **The candidate** ([`compose`]): the live file's document with the instance's entry changed
//!   and nothing else: to a handset, its discovery keys, backends, `start_emulator`, endpoint and
//!   members only a device reached through adb has taken out (fix round 1: and its own `idle` when
//!   its action is `stop_emulator`, an emulator's alone) and `device` (and, with a group,
//!   `device_group` and `idle: {action: "none"}`) put at the place of the first; back to an
//!   emulator by the explicit form, `device`, `device_group` and the `idle` a group's member is
//!   written with taken out and the index and the two backends put at the place of the first
//!   ([`changed_entry`]), and nothing else of the emulator's written back; the `application_id`
//!   written in its place. `alias`, `instance_id` and every other member stay as they are, in their
//!   order. Fix round 1: the answer's `changed` names the members taken out (`removed`) and those
//!   written (`written`), by name only ([`member_changes`]).
//! - **Put back as it was** (fix round 1, [`Change::Restore`]): the newest operation of the root's
//!   journals that made the instance a handset from an emulator (a `config_replace` with the input
//!   `instance_device` of `to` `handset`, its configuration swapped, not undone, whose kept copy of the
//!   configuration holds an emulator's entry of the alias) gives that entry; the members only an
//!   emulator has, its `device`, `device_group`, `idle` and `application_id` come back from it, at
//!   their places, every other member as it is now, and `device`, `device_group` and a group's `idle`
//!   the handset was written with go ([`restored_entry`]). With no such operation
//!   `device_change_unrecorded`; a copy that cannot be read or holds no entry of the alias
//!   `device_change_backup_unusable`. When the entry was not changed in between, a change there and
//!   back by this form gives the file's bytes again.
//! - **Without a restart** (Workflow #513, since 0.12.201; `contracts/install-cli.md`, "Between an
//!   emulator and a handset without a restart"): a running Runtime that takes the change is asked to
//!   apply it (`super::instance_change`), the instance held with [`DEVICE_CHANGED_PAUSE_REASON`]
//!   before a file is moved and held on after it; its journal records what drove the instance before
//!   too ([`Changed::moved_value`]). On either path the answer names the members that say how the
//!   screen of the device before is read, which this command leaves as they are ([`kept_answer`]).

use super::files;
use super::host::Host;
use super::instance_add::{
    self, ApplicationIdFrom, DeviceAsked, HandsetSystem, INSTANCES_KEY, POLICY_INSTANCES_KEY,
};
use super::journal::{self, Operation, StepKind, StepState};
use super::plan::Loaded;
use super::state::{CONFIG_FILE, OperationKind, Paths};
use super::update::SwapIntent;
use crate::cli_line;
use crate::codes::{ArgumentProblem, InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{SchedulingPauseReason, validate_instance_alias};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_runtime_config::{
    CAPTURE_BACKEND, DEVICE_GROUP, IdleAction, START_EMULATOR, TOUCH_BACKEND,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::path::Path;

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

/// Workflow #479 INST-HA: the members of an entry an Android handset never names
/// (`contracts/device-binding.md`, "Device kind"): the discovery keys, the endpoint and
/// `start_emulator` (allowed on a discovery-bound instance alone); and the two backends, which the
/// handset's own replace. The members only a device reached through adb has stay: it is one.
const NOT_AN_ANDROID_HANDSETS: [&str; 10] = [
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
];

/// An entry's device member.
const DEVICE_MEMBER: &str = "device";
/// An entry's idle member, which a group's member is written with.
const IDLE_MEMBER: &str = "idle";
/// The application member, written in its place.
const APPLICATION_MEMBER: &str = "application_id";
/// The id member, after which an application id an entry lacks is written.
const INSTANCE_ID_MEMBER: &str = "instance_id";
/// The `device.kind` of a handset.
pub(crate) const HANDSET_KIND: &str = "handset";
/// The record's word of an emulator.
pub(crate) const EMULATOR_KIND: &str = "emulator";
/// Since 0.12.201 (the coordinator's ruling of 12-28: the rules of a screen are not changed for a
/// person): the members of an entry that say how its device's screen is read, which a change of the
/// device leaves as they are.
const SCREEN_MEMBERS: [&str; 3] = [
    actingcommand_runtime_config::display_layout::MEMBER,
    actingcommand_runtime_config::display_safe_area::SECTION,
    actingcommand_runtime_config::execution::SECTION,
];
/// Since 0.12.201: the member of an answer, and of the journal's record of a change without a restart,
/// that names those of [`SCREEN_MEMBERS`] the entry has ([`kept_answer`]).
pub(crate) const KEPT_MEMBERS: &str = "kept_members";
const KEPT_NOTE: &str = "these members of the entry were left as they are, and may have been written for \
                         the device before: a fixed scale or a safe area of one screen has things \
                         looked for in the wrong place on another. Look at each before the \
                         application's pause ends; config replace of a file changes them";
/// Workflow #479 INST-H fix round 1: the switch of the form that puts the emulator's entry back.
const RESTORE: &str = "restore";
/// Workflow #479 INST-H fix round 1: the parameters `--restore` is never given beside, by name and
/// as the command line writes them.
const NOT_WITH_RESTORE: [(&str, &str); 8] = [
    ("handset", "--handset"),
    ("device_group", "--device-group"),
    ("device_key", "--device-key"),
    ("key_salt_env", "--key-salt-env"),
    ("mumu_index", "--mumu-index"),
    ("touch_backend", "--touch-backend"),
    ("capture_backend", "--capture-backend"),
    ("application_id", "--application-id"),
];

/// What the instance is to be driven by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    /// The device asked by the handset's form or the emulator's.
    To(DeviceAsked),
    /// Workflow #479 INST-H fix round 1: the emulator it was driven by before an earlier
    /// `instance device` made it a handset, its entry put back as that operation's copy holds it.
    Restore,
}

/// What the caller asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) alias: String,
    pub(crate) change: Change,
    pub(crate) application_id: Option<String>,
}

impl Asked {
    /// The row's parameters: the alias required (`unusable` when it is no alias); `--restore`
    /// alone (beside any device parameter or `--application-id`, `conflicting`), else the device's
    /// form ([`DeviceAsked::of`]) and the application id as `instance add` reads it.
    pub(crate) fn of(params: Params<'_>) -> Result<Self, Outcome> {
        let alias = instance_add::required_text(params, "alias", "<alias>")?;
        if validate_instance_alias(&alias).is_err() {
            return Err(super::unusable("<alias>"));
        }
        if params.get(RESTORE).and_then(Value::as_bool) == Some(true) {
            for (name, shown) in NOT_WITH_RESTORE {
                if params.get(name).is_some() {
                    return Err(cli_line::usage_invalid(
                        Some(shown),
                        ArgumentProblem::Conflicting,
                    ));
                }
            }
            return Ok(Self {
                alias,
                change: Change::Restore,
                application_id: None,
            });
        }
        let device = DeviceAsked::of(params, &[])?;
        Ok(Self {
            alias,
            change: Change::To(device),
            application_id: instance_add::application_id_of(params)?,
        })
    }
}

/// What the command changed: the instance, its game and server by its row, the entry the candidate
/// writes, the members it took out and those it wrote, where the application id came from (none
/// for the restore form), the operation whose copy the restore form read, and the reason the
/// instance is paused with after the start. Since 0.12.201: whether a handset drove it before, and
/// those of [`SCREEN_MEMBERS`] the entry had and has as they were.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Changed {
    pub(crate) asked: Asked,
    pub(crate) instance_id: String,
    pub(crate) game: String,
    pub(crate) server: String,
    pub(crate) entry: Map<String, Value>,
    pub(crate) removed: Vec<String>,
    pub(crate) written: Vec<String>,
    pub(crate) application_id_from: Option<ApplicationIdFrom>,
    pub(crate) restored_from: Option<String>,
    pub(crate) pause_reason: SchedulingPauseReason,
    pub(crate) from_handset: bool,
    pub(crate) screen_kept: Vec<&'static str>,
}

/// [`Changed`] as a record: the device it is driven by now (`to`, `handset` or `emulator`), with a
/// handset's `device` and `device_group`, or an emulator's index and backends, as the entry writes
/// them; fix round 1: the names of the members taken out and written, and the operation the restore
/// form read (`restored_from`). Workflow #479 INST-HA: an Android handset's two backends beside its
/// `device`.
#[derive(Serialize)]
struct ChangedRecord<'a> {
    alias: &'a str,
    instance_id: &'a str,
    game: &'a str,
    server: &'a str,
    to: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance_index: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    touch_backend: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_backend: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_group: Option<&'a Value>,
    removed: &'a [String],
    written: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    restored_from: Option<&'a str>,
    pause_reason: &'a SchedulingPauseReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    application_id: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    application_id_from: Option<ApplicationIdFrom>,
}

impl Changed {
    /// As the journal (`inputs.instance_device`) and the answer (`changed`) record it.
    pub(crate) fn value(&self) -> Value {
        let handset = is_handset(&self.entry);
        let member = |name: &str| self.entry.get(name);
        let emulator_member = |name: &str| if handset { None } else { member(name) };
        let handset_member = |name: &str| if handset { member(name) } else { None };
        super::hold::record_value(ChangedRecord {
            alias: &self.asked.alias,
            instance_id: &self.instance_id,
            game: &self.game,
            server: &self.server,
            to: kind_word(handset),
            instance_index: emulator_member("instance_index"),
            // Workflow #479 INST-HA: an Android handset's backends too, as its entry writes them
            // (an iOS handset's entry names none).
            touch_backend: member(TOUCH_BACKEND),
            capture_backend: member(CAPTURE_BACKEND),
            device: handset_member(DEVICE_MEMBER),
            device_group: handset_member(DEVICE_GROUP),
            removed: &self.removed,
            written: &self.written,
            restored_from: self.restored_from.as_deref(),
            pause_reason: &self.pause_reason,
            application_id: member(APPLICATION_MEMBER),
            application_id_from: self.application_id_from,
        })
    }

    /// Since 0.12.201: [`Self::value`] as the journal of the change without a restart records it, with
    /// what drove the instance before (`from`, `handset` or `emulator`) and, when there are any, the
    /// members of [`KEPT_MEMBERS`]. The restart path's journal, and the answer of both, have neither.
    pub(crate) fn moved_value(&self) -> Value {
        let mut record = self.value();
        record["from"] = json!(kind_word(self.from_handset));
        if !self.screen_kept.is_empty() {
            record[KEPT_MEMBERS] = json!(self.screen_kept);
        }
        record
    }

    /// Since 0.12.201: whether a handset drove the instance and one drives it now.
    pub(crate) fn between_handsets(&self) -> bool {
        self.from_handset && is_handset(&self.entry)
    }
}

/// The record's word of what drives an instance.
fn kind_word(handset: bool) -> &'static str {
    if handset { HANDSET_KIND } else { EMULATOR_KIND }
}

/// Since 0.12.201: the answer's member [`KEPT_MEMBERS`], `{members, note}`, of the names `members`.
pub(crate) fn kept_answer(members: &Value) -> Value {
    json!({"members": members, "note": KEPT_NOTE})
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

/// Whether `entry` is a handset's (`device.kind` `handset`).
fn is_handset(entry: &Map<String, Value>) -> bool {
    entry
        .get(DEVICE_MEMBER)
        .and_then(|device| device.get("kind"))
        .and_then(Value::as_str)
        == Some(HANDSET_KIND)
}

/// Workflow #479 INST-H fix round 1: whether the entry's own `idle` turns on the idle action only
/// an emulator has (`stop_emulator`, which stops the emulator the Runtime starts).
fn emulator_idle(entry: &Map<String, Value>) -> bool {
    entry
        .get(IDLE_MEMBER)
        .and_then(|idle| idle.get("action"))
        .and_then(Value::as_str)
        == Some(IdleAction::StopEmulator.as_str())
}

/// The run-time instruction of `instructions` (`(config_key, value_json)`, the running Runtime's)
/// that the entry of `instance_id` cannot carry once it is driven by `device`, by its key: for a
/// handset, its `start_emulator`, whatever its value. Workflow #479 INST-H fix round 1: every other
/// instruction is judged in the hold by the start's own restore over the candidate
/// (`super::config_swap::instructions_refusal`), which check-config cannot run for this one: which
/// instances a start binds by discovery is known only to a start.
pub(crate) fn conflicting_instruction(
    instance_id: &str,
    device: &DeviceAsked,
    instructions: &[(String, String)],
) -> Option<String> {
    let DeviceAsked::Handset(_) = device else {
        return None;
    };
    let key = actingcommand_runtime_config::instance_key(instance_id, START_EMULATOR);
    instructions
        .iter()
        .any(|(named, _)| *named == key)
        .then_some(key)
}

/// The entry `entry` driven by `device`, its application id `application_id` (see the module's
/// description): the members `device` cannot carry taken out, the new device's put at the place of
/// the first of them (at the end when the entry has none), the application id in its place, every
/// other member as it was, in its order. Fix round 1: to a handset without a group, the entry's own
/// `idle` whose action is `stop_emulator` is taken out with the emulator's members.
pub(crate) fn changed_entry(
    entry: &Map<String, Value>,
    device: &DeviceAsked,
    application_id: &str,
) -> Map<String, Value> {
    let (removed, added) = match device {
        DeviceAsked::Handset(handset) => {
            // Workflow #479 INST-HA: an Android handset keeps the members of a device reached
            // through adb, and writes its own two backends.
            let mut removed = match handset.system {
                HandsetSystem::Ios => NOT_A_HANDSETS.to_vec(),
                HandsetSystem::Android(_) => NOT_AN_ANDROID_HANDSETS.to_vec(),
            };
            removed.push(DEVICE_MEMBER);
            if handset.device_group.is_some() {
                removed.extend([DEVICE_GROUP, IDLE_MEMBER]);
            } else if emulator_idle(entry) {
                removed.push(IDLE_MEMBER);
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

/// Workflow #479 INST-H fix round 1: the entry `current` put back as the emulator's entry `before`
/// was (the copy an earlier `instance device` to a handset kept): in `before`'s order, its members
/// only an emulator has, `device`, `device_group`, `idle` and `application_id` from `before`, every
/// other member of `before` as `current` holds it now (one `current` no longer has stays out); then
/// every member `current` has that `before` had not, but `device`, `device_group` and the `idle` a
/// group's member is written with. With `current` unchanged since that operation, `before` itself.
pub(crate) fn restored_entry(
    current: &Map<String, Value>,
    before: &Map<String, Value>,
) -> Map<String, Value> {
    let from_before = |name: &str| {
        NOT_A_HANDSETS.contains(&name)
            || [DEVICE_MEMBER, DEVICE_GROUP, IDLE_MEMBER, APPLICATION_MEMBER].contains(&name)
    };
    let mut restored = Map::new();
    for (name, value) in before {
        if from_before(name) {
            restored.insert(name.clone(), value.clone());
        } else if let Some(now) = current.get(name) {
            restored.insert(name.clone(), now.clone());
        }
    }
    for (name, value) in current {
        let written_for_the_handset = name == DEVICE_MEMBER
            || name == DEVICE_GROUP
            || (name == IDLE_MEMBER && *value == instance_add::idle_none());
        if before.contains_key(name) || written_for_the_handset {
            continue;
        }
        restored.insert(name.clone(), value.clone());
    }
    restored
}

/// Workflow #479 INST-H fix round 1: the members of the entry `before` that `after` has not
/// (`removed`), and those `after` has with another value or that `before` had not (`written`), by
/// name, each in its entry's order.
pub(crate) fn member_changes(
    before: &Map<String, Value>,
    after: &Map<String, Value>,
) -> (Vec<String>, Vec<String>) {
    let removed = before
        .keys()
        .filter(|name| !after.contains_key(*name))
        .cloned()
        .collect();
    let written = after
        .iter()
        .filter(|(name, value)| before.get(*name) != Some(*value))
        .map(|(name, _)| name.clone())
        .collect();
    (removed, written)
}

/// Workflow #479 INST-H fix round 1: the operation that made `alias` a handset from an emulator,
/// the newest of the root's journals (a `config_replace` with the input `instance_device` of `to`
/// `handset` for the alias, its configuration's swap done, not undone), and the emulator's entry of
/// the alias in the copy of the configuration it kept. A journal that cannot be read counts for
/// nothing, as for every reader of the journals; an operation whose copy holds a handset's entry
/// of the alias (a change from one handset to another) gives way to an older one. With none,
/// `device_change_unrecorded` (`alias`); a copy that cannot be read or holds no entry of the alias,
/// `device_change_backup_unusable` (`alias`, `install_operation_id`, the copy's `path`, the read's
/// failure as the cause); an operations folder that cannot be listed `state_invalid`.
fn recorded_emulator(
    host: &dyn Host,
    paths: &Paths,
    alias: &str,
) -> Result<(String, Map<String, Value>), Outcome> {
    let ids = journal::operation_ids(paths).map_err(|cause| {
        super::refusal(DEVICE, InstallRefusal::StateInvalid)
            .path(paths.operations())
            .caused_by(cause)
    })?;
    for id in ids.iter().rev() {
        let Ok(operation) = Operation::load(host, paths, id, DEVICE) else {
            continue;
        };
        let journal = operation.journal();
        let made_handset = journal.kind == OperationKind::ConfigReplace
            && journal.undo.is_none()
            && journal
                .inputs
                .get(super::config_swap::DEVICE_INPUT)
                .is_some_and(|changed| {
                    changed.get("alias").and_then(Value::as_str) == Some(alias)
                        && changed.get("to").and_then(Value::as_str) == Some(HANDSET_KIND)
                });
        if !made_handset {
            continue;
        }
        let Some(step) = journal.steps.iter().find(|step| {
            step.kind == StepKind::SwapFile
                && step.target == CONFIG_FILE
                && step.state == StepState::Done
        }) else {
            continue;
        };
        let Ok(intent) = operation.intent::<SwapIntent>(step.n) else {
            continue;
        };
        let Some(old) = intent.old.as_deref() else {
            continue;
        };
        let kept = paths.step(old);
        let unusable = |path: &Path| {
            super::refusal(DEVICE, InstallRefusal::DeviceChangeBackupUnusable)
                .alias(alias.to_owned())
                .install_operation_id(id.clone())
                .path(path)
        };
        let copy =
            files::read_json::<Value>(&kept).map_err(|cause| unusable(&kept).caused_by(cause))?;
        let entry = copy
            .pointer("/instances")
            .and_then(Value::as_array)
            .and_then(|entries| {
                entries
                    .iter()
                    .find(|entry| entry.get("alias").and_then(Value::as_str) == Some(alias))
            })
            .and_then(Value::as_object)
            .ok_or_else(|| unusable(&kept))?;
        if is_handset(entry) {
            continue;
        }
        return Ok((id.clone(), entry.clone()));
    }
    Err(super::refusal(DEVICE, InstallRefusal::DeviceChangeUnrecorded).alias(alias.to_owned()))
}

/// Composes the candidate from the live configuration `loaded.config` for `asked`, refusing what
/// the module's description lists; `instructions` are the running Runtime's. Fix round 1: the
/// restore form reads the root's journals through `host`.
pub(crate) fn compose(
    host: &dyn Host,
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
    let refuse_index = |index: u16| -> Result<(), Outcome> {
        let holders = instance_add::index_holders(instances, index, Some(asked.alias.as_str()));
        if holders.is_empty() {
            Ok(())
        } else {
            Err(unknown().instance_index(index).aliases(holders))
        }
    };
    let (members, application_id_from, restored_from) = match &asked.change {
        Change::To(device) => {
            if let DeviceAsked::Emulator(emulator) = device {
                refuse_index(emulator.mumu_index)?;
            }
            // An instruction the new entry cannot carry: the person clears it first.
            if let Some(key) = conflicting_instruction(&instance_id, device, instructions) {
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
                        device.system(),
                        DEVICE,
                    )?,
                    ApplicationIdFrom::Declared,
                ),
            };
            (
                changed_entry(entry, device, &application_id),
                Some(application_id_from),
                None,
            )
        }
        Change::Restore => {
            let (operation_id, before) = recorded_emulator(host, paths, &asked.alias)?;
            let restored = restored_entry(entry, &before);
            if let Some(index) = restored
                .get("instance_index")
                .and_then(Value::as_u64)
                .and_then(|index| u16::try_from(index).ok())
            {
                refuse_index(index)?;
            }
            (restored, None, Some(operation_id))
        }
    };
    let (removed, written) = member_changes(entry, &members);
    let screen_kept = SCREEN_MEMBERS
        .into_iter()
        .filter(|member| {
            members.contains_key(*member) && members.get(*member) == entry.get(*member)
        })
        .collect();
    let mut document = config.clone();
    if let Some(Value::Array(items)) = document.pointer_mut("/instances")
        && let Some(item) = items.get_mut(at)
    {
        *item = Value::Object(members.clone());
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
            entry: members,
            removed,
            written,
            application_id_from,
            restored_from,
            pause_reason: pause_reason()?,
            from_handset: is_handset(entry),
            screen_kept,
        },
        bytes: instance_add::encoded(&document, live.windows(2).any(|pair| pair == b"\r\n"))?,
    })
}
