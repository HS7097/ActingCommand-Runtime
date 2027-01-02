// SPDX-License-Identifier: AGPL-3.0-only

//! The rescue module's `instance add` (Workflow #421 INST-5, its first slice;
//! `contracts/install-cli.md`, "Configuration, instances, packs and a fresh root" and "The Lab's
//! rescue module"; register §1.300): one emulator instance composed into a configuration candidate,
//! which the module then commits as `config replace` commits a file (`crate::rescue`).
//!
//! - **What is asked** ([`Asked`]): the alias, the game and the server as the configuration names
//!   them, the emulator's index and the two backends, each required, none with a default; and
//!   (Workflow #452) the application id, optional, of the form the configuration's assembly takes
//!   ([`application_id_form`]).
//! - **The application id** (Workflow #452): the one given, else the one the game's root declares
//!   for the server (`<standard_packs.root>/<game>/applications.json`,
//!   `servers.<server>.application_id`, [`declared_application_id`]), the member the host's idle
//!   action reads (Workflow #479 APP-SYS: the one on Android, an `android` row of the server's
//!   `system_application_ids` before it); the entry records it and the answer says which
//!   (`application_id_from`, `given` or `declared`). A given id is written whether or not the root
//!   declares another.
//! - **What is refused before anything is written**, each `instance_invalid`: an alias the
//!   configuration has (an entry of `instances` or a row of `policy.facts.instances`), with `alias`;
//!   an emulator index an entry binds (`instance_index`), with `alias`, `instance_index` and the
//!   entry's alias as `aliases`; a game whose root under `standard_packs.root` holds no
//!   `bundle.json` the contract crate reads, with `game` and the file's `path` (and the read's
//!   failure as the cause), or a configuration without `standard_packs.root`, with `game` and the
//!   key; a server no pack of that bundle names, with `game`, `server` and `path`; (Workflow #452)
//!   no application id given and none the game's root declares for the server (no file, an
//!   unreadable one, no such member, or none of the form), with `game`, `server`, the file's `path`
//!   and the read's failure as the cause when there is one; a configuration without the list
//!   `instances` or `policy.facts.instances`, with the key as `config_key`; (Workflow #453 S1) one
//!   without `policy`, with `config_key` `policy`; a first row (`policy.facts.instances` empty)
//!   when `policy.resources.hosts` declares no host or several, with that key, or when the policy
//!   names a catalog, with `config_key` `policy.facts.instances` ([`first_row_source`]).
//! - **The candidate** ([`compose`]): the live file's document with the entry `{alias,
//!   instance_id, application_id, instance_index, touch_backend, capture_backend}` appended to
//!   `instances` and the row `{instance_id: <alias>, server_id, game_id, host_id, available: true,
//!   capability_operation_ids, preferred_task_ids: []}` appended to `policy.facts.instances`, the
//!   host and the capabilities those of a row of the same game and server, else of the same game,
//!   else of the first row; (Workflow #453 S1) with no row there, the one declared host and the
//!   composer's one operation ([`STANDARD_PACK_OPERATION_ID`]), and `capabilities_from` none; every
//!   other member as it was, in its order, with the live file's line ends. Until INST-R the
//!   instance is written in both places, as the configuration's assembly requires
//!   (`policy_instance_set_mismatch`).
//! - **The instance id** is minted (`instance_<32 hex>`, the contract crate's issuer) and checked
//!   against every `instance_id` of the live file and every one a journal of this root recorded as
//!   added (`inputs.instance_add`): it is never one of them. A journal that cannot be read counts
//!   for nothing, as for every reader of the journals; an operations folder that cannot be listed
//!   refuses.
//! - **Where it is written** ([`stage`]): beside the live file, `actingd.config.json.new-<ms>.part`
//!   (`<ms>` the command's own milliseconds), so that check-config resolves its relative paths as
//!   the live file's; the swap takes it as its part and nothing else is staged. A candidate refused
//!   afterwards (check-config, a Runtime gone) stays there, kept like every part; nothing deletes
//!   it, and `leftovers` lists it.
//! - **Starting paused** (Workflow #453 S3; `contracts/scheduling-pause.md`, "Pauses held at a
//!   first start"): the candidate the module commits while no Runtime answers
//!   ([`compose_starting_paused`]) gives the new entry, and no other, the member `start_paused:
//!   true` ([`START_PAUSED`]), last; the Runtime's next start holds the instance with
//!   `instance.added`. The candidate for a running Runtime ([`compose`]) is as before: no entry
//!   gains the member, and the instance is paused after the start. Workflow #513 B1-2: an
//!   emulator's candidate for a running Runtime that applies an added instance is the starting
//!   paused one too, whichever path its dry run then picks (`crate::rescue`), and its record says
//!   `start_paused: true`.
//! - **A handset** (Workflow #479 INST-H; `contracts/install-cli.md`, "Instances, the first
//!   slice", "A handset"): `--handset ios` in place of the emulator's three parameters (beside one
//!   of them `actingctl_usage_invalid` `conflicting`), with `--device-key <key>` required and
//!   `--like`, `--device-group` and `--key-salt-env` optional ([`DeviceAsked`]). Its entry is
//!   `{alias, instance_id, application_id, device: {kind: "handset", system: "ios"}}`, then
//!   `device_group` and `idle: {action: "none"}` when a group is given, then the `startup_package`
//!   and `recognition_package` of the `--like` entry ([`like_members`]), then `start_paused` as for
//!   an emulator; no discovery key, backend, `start_emulator` or member only a device reached
//!   through adb has. Its application id, when none is given, is the one the server declares on
//!   iOS. Its private binding row is the module's (`crate::rescue`, the commit with the binding
//!   file). An emulator's candidate, record and answer are the bytes and members of before.
//! - **An Android handset** (Workflow #479 INST-HA; `contracts/install-cli.md`, "An Android
//!   handset"): `--handset android` with `--device-key <key>` (the key `devices` lists its adb row
//!   by) and the two backends `--touch-backend` and `--capture-backend`, each required, none with a
//!   default (beside `--mumu-index` `conflicting`); `--like` and `--key-salt-env` as for iOS. Its
//!   entry is the one the configuration contract writes (`contracts/device-binding.md`, "Device
//!   kind"): `{alias, instance_id, application_id, touch_backend, capture_backend, device: {kind:
//!   "handset", transport: "usb"}}`, then the `--like` members and `start_paused` as above; its
//!   application id, when none is given, the one the server declares on Android. Workflow #437
//!   AG-2 (the coordinator's rulings of 12-05): `--device-group` beside it as beside an iOS
//!   handset, its entry then `device_group` and `idle: {action: "none"}` after `device`
//!   ([`handset_members`]); nothing here asks whether the group has a member already, nor whether
//!   the entry names a startup package: the running Runtime's dry run says which path it takes
//!   (`crate::rescue`), and check-config judges the group.
//! - **An emulator like another** (Workflow #513 B0; `contracts/install-cli.md`, "An emulator like
//!   another"): `--like <alias>` beside the emulator's three parameters names an emulator's entry
//!   ([`emulator_entry`]) whose row is of the asked game and server; the new entry takes its
//!   `startup_package`, `recognition_package`, `resource_package` and `start_emulator`, those it
//!   names, in that order, after the emulator's three members and before `start_paused`, and
//!   nothing else of it ([`like_members`]); any other alias is `instance_invalid` with `aliases` and
//!   `game`, before anything is written. The record and the answer name `like` and `copied`, the
//!   members taken, by name. A handset's `--like` is as before.
//! - **The packages its server declares** (Workflow #453 P3, since 0.12.205; `contracts/install-cli.md`,
//!   "The packages its server declares"): of an emulator or a handset added without `--like`. Its entry
//!   names, where a `--like` entry's members go, the `startup_package` and the `recognition_package` the
//!   game's `bundle.json` declares for the asked server by its maintenance uses, and no other server's
//!   ([`DefaultPackages`]); the record and the answer name both by package id (`default_packages`). One
//!   the server does not declare is `null` there and not written: the instance is added all the same, and
//!   the answer notes it ([`Added::notes`]). With `--like` the candidate, the record and the answer are
//!   those of before. Fix round 1: when the declared recognition package is why the addition needs a
//!   restart, or why check-config refused it, the answer says so and what to do ([`DEFAULT_PACKAGE`]).
//! - **Beside another application of its phone** (Workflow #513 hot slice 5, since 0.12.198;
//!   `contracts/install-cli.md`, "The applications of one phone"): of a handset added with
//!   `--device-group`. Its id is larger than every other one of the group ([`mint`]), since the
//!   smallest keys the device and a running Runtime moves no key. And an application alone on that
//!   phone, whose entry names no group yet, is given the group in the same candidate
//!   ([`group_on_phone`]); the record and the answer say so (`grouped`). What that costs, a restart, is
//!   the Runtime's to say.

use super::files;
use super::host::Host;
use super::journal::{self, Operation};
use super::plan::Loaded;
use super::state::{CONFIG_FILE, Paths};
use crate::cli_line;
use crate::codes::{ArgumentProblem, InstallCaveat, InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    BundleIndex, DeviceSystem, INSTANCE_ADDED_PAUSE_REASON, IdentifierIssuer,
    MAX_INSTANCE_ALIAS_BYTES, MaintenanceUse, STANDARD_PACK_BUNDLE_FILE, SchedulingPauseReason,
    device_key_valid, validate_instance_alias,
};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_lab_ops::devices::{self, KeySalt};
use actingcommand_policy::STANDARD_PACK_OPERATION_ID;
use actingcommand_runtime_config::{DEVICE_GROUP, IdleAction, START_PAUSED};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The command of every outcome here.
pub(crate) const ADD: InstallLocation = InstallLocation::InstanceAdd;
/// The configuration's standard-pack root (`contracts/runtime-config.md`).
const ROOT_KEY: &str = "standard_packs.root";
/// The configuration's instance list.
pub(crate) const INSTANCES_KEY: &str = "instances";
/// The policy section's instance list, which INST-R will derive from the entries.
pub(crate) const POLICY_INSTANCES_KEY: &str = "policy.facts.instances";
/// Workflow #453 S1: the policy section, which a first row is written into.
const POLICY_KEY: &str = "policy";
/// Workflow #453 S1: the policy's declared hosts, whose one host a first row takes.
const HOSTS_KEY: &str = "policy.resources.hosts";
/// Workflow #452: the root file of a game's standard pack that declares its application per server
/// (`servers.<server>.application_id`), which the host's idle action reads.
const APPLICATIONS_FILE: &str = "applications.json";
/// How many ids are minted at most before the command gives up (each one is new: the issuer's
/// namespace is the clock, the process and a counter).
const MINT_ATTEMPTS: usize = 8;
/// Workflow #513 hot slice 5: what an instance id's 32 hexadecimal digits come after.
const INSTANCE_ID_PREFIX: &str = "instance_";

/// The added instance's pause reason: the reason of its pause after the start (the coordinator's
/// ruling of 11-11) and of the Runtime's hold at a first start (Workflow #453 S2), one constant,
/// the contract crate's `INSTANCE_ADDED_PAUSE_REASON` (Workflow #453 S3; before it this module kept
/// its own copy).
pub(crate) fn pause_reason() -> Result<SchedulingPauseReason, Outcome> {
    SchedulingPauseReason::new(INSTANCE_ADDED_PAUSE_REASON)
        .map_err(|error| Outcome::new(error.code()))
}

/// What the caller asked for: the row's parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) alias: String,
    pub(crate) game: String,
    pub(crate) server: String,
    /// Workflow #479 INST-H: the emulator's three parameters, or the handset's form.
    pub(crate) device: DeviceAsked,
    /// Workflow #452: the application id the caller gave, if any.
    pub(crate) application_id: Option<String>,
    /// Workflow #479 INST-H: the entry of the same game whose two package members a handset takes
    /// (`--like`), if any. Workflow #513 B0: or the emulator's entry of the same game and server
    /// whose four members an emulator takes.
    pub(crate) like: Option<String>,
    /// Workflow #515 T3: an Android handset's application, as given (`--android-user-id`,
    /// `--launch-component`); nothing for any other device.
    pub(crate) android: AndroidApplicationAsked,
}

/// Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
/// handset"): the Android user an Android handset's package is installed for and its launch
/// component, each optional: the entry's `android_user_id` and `launch_component`, written only
/// when given (absent, the user is `0` and the handset resolves the launcher activity), their
/// values judged by check-config.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AndroidApplicationAsked {
    pub(crate) android_user_id: Option<u32>,
    pub(crate) launch_component: Option<String>,
}

/// Workflow #515 T3: the parameters only an Android handset takes, by name and as the command line
/// writes them.
const ANDROID_APPLICATION_PARAMETERS: [(&str, &str); 2] = [
    (ANDROID_USER_ID, "--android-user-id"),
    (LAUNCH_COMPONENT, "--launch-component"),
];
/// Workflow #515 T3: the entry's members, by the configuration's names.
const ANDROID_USER_ID: &str = "android_user_id";
const LAUNCH_COMPONENT: &str = "launch_component";

impl AndroidApplicationAsked {
    /// The two parameters of `instance add`: beside `--handset android` each optional (the user an
    /// integer, `wrong_type` otherwise, above 4294967295 `out_of_range`; the component a text,
    /// `unusable` when empty); beside any other device `conflicting`.
    fn of(params: Params<'_>, device: &DeviceAsked) -> Result<Self, Outcome> {
        let android = matches!(
            device,
            DeviceAsked::Handset(HandsetAsked {
                system: HandsetSystem::Android(_),
                ..
            })
        );
        if !android {
            for (name, shown) in ANDROID_APPLICATION_PARAMETERS {
                if params.get(name).is_some() {
                    return Err(cli_line::usage_invalid(
                        Some(shown),
                        ArgumentProblem::Conflicting,
                    ));
                }
            }
            return Ok(Self::default());
        }
        let android_user_id = match params.get(ANDROID_USER_ID) {
            None => None,
            Some(value) => {
                let user = value.as_u64().ok_or_else(|| {
                    cli_line::usage_invalid(Some("--android-user-id"), ArgumentProblem::WrongType)
                })?;
                Some(u32::try_from(user).map_err(|_| {
                    cli_line::usage_invalid(Some("--android-user-id"), ArgumentProblem::OutOfRange)
                        .range_min(0_u64)
                        .range_max(u64::from(u32::MAX))
                })?)
            }
        };
        Ok(Self {
            android_user_id,
            launch_component: optional_text(params, LAUNCH_COMPONENT, "--launch-component")?,
        })
    }

    /// The entry's members, in this order, those given.
    fn members(&self) -> Vec<(String, Value)> {
        let mut members = Vec::new();
        if let Some(user) = self.android_user_id {
            members.push((ANDROID_USER_ID.to_owned(), json!(user)));
        }
        if let Some(component) = &self.launch_component {
            members.push((LAUNCH_COMPONENT.to_owned(), json!(component)));
        }
        members
    }
}

/// Workflow #479 INST-H: what device the instance is driven by, as asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeviceAsked {
    Emulator(EmulatorAsked),
    Handset(HandsetAsked),
}

/// An emulator: its index and its two backends, each required, none with a default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmulatorAsked {
    pub(crate) mumu_index: u16,
    pub(crate) touch_backend: String,
    pub(crate) capture_backend: String,
}

/// Workflow #479 INST-H: an iOS handset (`--handset ios`): its device group, if any, and the
/// phone's key from `devices` with the variable of the salt it was listed under, if any. Workflow
/// #479 INST-HA: or an Android handset (`--handset android`), its `system` saying which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HandsetAsked {
    pub(crate) system: HandsetSystem,
    pub(crate) device_group: Option<String>,
    pub(crate) device_key: String,
    pub(crate) key_salt_env: Option<String>,
}

/// Workflow #479 INST-HA: the device system of a handset, with what the configuration contract
/// asks of its entry (`contracts/device-binding.md`, "Device kind", "An iOS handset"): an iOS
/// handset names no backend; an Android handset names both of its backends, each required, none
/// with a default, as an emulator does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HandsetSystem {
    Ios,
    Android(HandsetBackends),
}

/// Workflow #479 INST-HA: an Android handset's two backends, by the device layer's own names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HandsetBackends {
    pub(crate) touch_backend: String,
    pub(crate) capture_backend: String,
}

impl HandsetAsked {
    /// The salt the key was listed under, read from its variable as `devices bind` reads
    /// `--key-salt-env`; none: the installation's own secret.
    pub(crate) fn salt(&self) -> Result<Option<KeySalt>, Outcome> {
        self.key_salt_env
            .as_deref()
            .map(KeySalt::of_variable)
            .transpose()
    }

    /// Workflow #479 INST-HA: the handset's device system.
    pub(crate) fn device_system(&self) -> DeviceSystem {
        match &self.system {
            HandsetSystem::Ios => DeviceSystem::Ios,
            HandsetSystem::Android(_) => DeviceSystem::Android,
        }
    }

    /// Workflow #479 INST-HA: an Android handset's two backends; none for an iOS handset.
    pub(crate) fn backends(&self) -> Option<&HandsetBackends> {
        match &self.system {
            HandsetSystem::Android(backends) => Some(backends),
            HandsetSystem::Ios => None,
        }
    }
}

impl DeviceAsked {
    /// The device system whose application id the server declares for the instance.
    pub(crate) fn system(&self) -> DeviceSystem {
        match self {
            Self::Emulator(_) => DeviceSystem::Android,
            Self::Handset(handset) => handset.device_system(),
        }
    }

    /// The device: the handset's form when `params` names `handset` (refusing an emulator
    /// parameter beside it, `conflicting`), else the emulator's three (refusing each of
    /// `handset_only` beside them, `conflicting`). Workflow #479 INST-HA: beside `--handset
    /// android` only the emulator's index is refused, its two backends being the handset's too.
    pub(crate) fn of(params: Params<'_>, handset_only: &[(&str, &str)]) -> Result<Self, Outcome> {
        let conflicting =
            |shown: &str| cli_line::usage_invalid(Some(shown), ArgumentProblem::Conflicting);
        if let Some(handset) = params.get("handset") {
            let android = handset.as_str() == Some(HANDSET_ANDROID);
            for (name, shown) in EMULATOR_PARAMETERS {
                let handsets_own = android && name != MUMU_INDEX;
                if !handsets_own && params.get(name).is_some() {
                    return Err(conflicting(shown));
                }
            }
            return Ok(Self::Handset(handset_of(params)?));
        }
        for &(name, shown) in HANDSET_PARAMETERS.iter().chain(handset_only) {
            if params.get(name).is_some() {
                return Err(conflicting(shown));
            }
        }
        Ok(Self::Emulator(emulator_of(params)?))
    }
}

/// Workflow #479 INST-H: the emulator's parameters, by name and as the command line writes them.
const EMULATOR_PARAMETERS: [(&str, &str); 3] = [
    (MUMU_INDEX, "--mumu-index"),
    ("touch_backend", "--touch-backend"),
    ("capture_backend", "--capture-backend"),
];
/// Workflow #479 INST-HA: the one emulator parameter an Android handset never takes.
const MUMU_INDEX: &str = "mumu_index";

/// Workflow #479 INST-H: the parameters only a handset takes, beside `handset` itself.
const HANDSET_PARAMETERS: [(&str, &str); 3] = [
    ("device_group", "--device-group"),
    ("device_key", "--device-key"),
    ("key_salt_env", "--key-salt-env"),
];

/// Workflow #479 INST-H: the one device system `--handset` takes. Workflow #479 INST-HA: and the
/// other.
const HANDSET_IOS: &str = "ios";
const HANDSET_ANDROID: &str = "android";
/// Workflow #479 INST-HA: the one transport of a handset, which an Android handset's `device`
/// names as the configuration contract's own entry does (`contracts/device-binding.md`, "Device
/// kind").
const USB_TRANSPORT: &str = "usb";
/// Workflow #479 INST-H: the longest device group name (`contracts/device-group.md`, "The
/// configuration form"), whose bytes follow the alias rules.
const MAX_DEVICE_GROUP_BYTES: usize = 64;
/// Workflow #479 INST-H: the `device.kind` of a handset.
const HANDSET_KIND: &str = "handset";
/// Workflow #479 INST-H: the members of an entry a handset takes from the `--like` entry.
const LIKE_MEMBERS: [&str; 2] = ["startup_package", "recognition_package"];
/// Workflow #453 P3 fix round 1 (`contracts/install-cli.md`, "The packages its server declares"): the
/// member of an answer (of its step `dry_run` where the command goes on with a restart) that says what the
/// recognition package the command took by itself has to do with it: `{member, package_id, declared_in,
/// note}`, the entry's member, the package, the `bundle.json` that declares it, and one of the three notes.
pub(crate) const DEFAULT_PACKAGE: &str = "default_package";
/// The Runtime takes the addition only with a restart, which the command goes on with.
const FIRST_PACKAGE_NOTE: &str = "this is the first recognition package this Runtime would use, and it takes \
                                  its first one only at a start: this addition needs one restart, and the \
                                  command goes on with it. The next instance with a recognition package \
                                  needs none for that";
/// The same under `--hot-only`, which ends the command there.
const FIRST_PACKAGE_HOT_ONLY_NOTE: &str = "this is the first recognition package this Runtime would use, and \
                                           it takes its first one only at a start: this addition needs one \
                                           restart, which --hot-only forbids, so nothing in use was changed. \
                                           Run the command again without --hot-only, which restarts the \
                                           Runtime once, or stop the Runtime first (down, the command \
                                           without --hot-only, up). The next instance with a recognition \
                                           package needs no restart for that";
/// check-config refused the package.
const REFUSED_PACKAGE_NOTE: &str = "nobody named this package: without --like the command takes the one the \
                                    game's bundle.json declares for the server. check-config refused it, so \
                                    nothing in use was changed. Mend it first (the cause says what is wrong \
                                    with it; place puts a good bundle of the game in place), then run the \
                                    command again, or take the packages of another instance's entry with \
                                    --like <alias>";
/// Workflow #513 B0: the members of an entry an emulator takes from the `--like` entry, in the
/// order it writes them.
const EMULATOR_LIKE_MEMBERS: [&str; 4] = [
    "startup_package",
    "recognition_package",
    "resource_package",
    "start_emulator",
];
/// Workflow #513 B0: the `device.kind` of an emulator (`contracts/device-binding.md`, "Device
/// kind"), which an entry without `device` is too.
const EMULATOR_KIND: &str = "emulator";
/// Workflow #479 INST-H: the member a group's member writes, and its value.
const IDLE_MEMBER: &str = "idle";
/// Workflow #513 hot slice 5: the action of an `idle`, the entry's or the section's.
const IDLE_ACTION_MEMBER: &str = "action";
/// Workflow #513 hot slice 5: a handset entry's device, and the package every member of a device group
/// of several names (`contracts/device-group.md`, "The configuration form").
const DEVICE_MEMBER: &str = "device";
const STARTUP_PACKAGE_MEMBER: &str = "startup_package";

/// Workflow #479 INST-H: `{kind: "handset", system: "ios"}`, an iOS handset's `device`.
pub(crate) fn ios_device() -> Value {
    json!({"kind": HANDSET_KIND, "system": DeviceSystem::Ios.as_str()})
}

/// Workflow #479 INST-HA: `{kind: "handset", transport: "usb"}`, an Android handset's `device` as
/// the configuration contract writes it (`contracts/device-binding.md`, "Device kind"): no
/// `system`, whose absence means Android.
pub(crate) fn android_device() -> Value {
    json!({"kind": HANDSET_KIND, "transport": USB_TRANSPORT})
}

/// Workflow #479 INST-HA: the `device` of the handset `handset` asks for.
pub(crate) fn handset_device(handset: &HandsetAsked) -> Value {
    match &handset.system {
        HandsetSystem::Ios => ios_device(),
        HandsetSystem::Android(_) => android_device(),
    }
}

/// Workflow #479 INST-H: `{action: "none"}`, the `idle` a member of a device group is written with.
pub(crate) fn idle_none() -> Value {
    json!({"action": actingcommand_runtime_config::IdleAction::None.as_str()})
}

/// The text parameter `name` (shown as `shown`): absent `required`, of another type `wrong_type`,
/// empty `unusable`.
pub(crate) fn required_text(
    params: Params<'_>,
    name: &str,
    shown: &str,
) -> Result<String, Outcome> {
    optional_text(params, name, shown)?
        .ok_or_else(|| cli_line::usage_invalid(Some(shown), ArgumentProblem::Required))
}

/// The optional text parameter `name` (shown as `shown`): absent none, of another type
/// `wrong_type`, empty `unusable`.
fn optional_text(params: Params<'_>, name: &str, shown: &str) -> Result<Option<String>, Outcome> {
    match params.get(name) {
        None => Ok(None),
        Some(Value::String(given)) if !given.is_empty() => Ok(Some(given.clone())),
        Some(Value::String(_)) => Err(super::unusable(shown)),
        Some(_) => Err(cli_line::usage_invalid(
            Some(shown),
            ArgumentProblem::WrongType,
        )),
    }
}

/// An emulator's index and backends: a missing one `required`, one of another type `wrong_type`,
/// an empty one `unusable`, an index above 65535 `out_of_range`.
pub(crate) fn emulator_of(params: Params<'_>) -> Result<EmulatorAsked, Outcome> {
    let mumu_index = match params.get("mumu_index") {
        None => {
            return Err(cli_line::usage_invalid(
                Some("--mumu-index"),
                ArgumentProblem::Required,
            ));
        }
        Some(value) => {
            let index = value.as_u64().ok_or_else(|| {
                cli_line::usage_invalid(Some("--mumu-index"), ArgumentProblem::WrongType)
            })?;
            u16::try_from(index).map_err(|_| {
                cli_line::usage_invalid(Some("--mumu-index"), ArgumentProblem::OutOfRange)
                    .range_min(0_u64)
                    .range_max(u64::from(u16::MAX))
            })?
        }
    };
    Ok(EmulatorAsked {
        mumu_index,
        touch_backend: required_text(params, "touch_backend", "--touch-backend")?,
        capture_backend: required_text(params, "capture_backend", "--capture-backend")?,
    })
}

/// Workflow #479 INST-H: an iOS handset's form: `--handset` other than `ios` `not_recognised`;
/// `--device-key` required, of the key's form (`sha256:` and 64 lowercase hexadecimal digits,
/// `unusable` otherwise); `--device-group` a name of at most 64 bytes under the alias rules
/// (`unusable` otherwise); `--key-salt-env` read now, refused as `devices bind` refuses it.
/// Workflow #479 INST-HA: `--handset android` too, an Android handset's form: the same, and after
/// the key its two backends, each required (`--touch-backend`, `--capture-backend`), of any text
/// the configuration's assembly then judges, as an emulator's.
pub(crate) fn handset_of(params: Params<'_>) -> Result<HandsetAsked, Outcome> {
    let android = match params.get("handset") {
        Some(Value::String(system)) if system == HANDSET_IOS => false,
        Some(Value::String(system)) if system == HANDSET_ANDROID => true,
        Some(Value::String(_)) => {
            return Err(cli_line::usage_invalid(
                Some("--handset"),
                ArgumentProblem::NotRecognised,
            ));
        }
        _ => {
            return Err(cli_line::usage_invalid(
                Some("--handset"),
                ArgumentProblem::WrongType,
            ));
        }
    };
    let device_key = required_text(params, "device_key", "--device-key")?;
    if !device_key_valid(&device_key) {
        return Err(super::unusable("--device-key"));
    }
    let system = if android {
        HandsetSystem::Android(HandsetBackends {
            touch_backend: required_text(params, "touch_backend", "--touch-backend")?,
            capture_backend: required_text(params, "capture_backend", "--capture-backend")?,
        })
    } else {
        HandsetSystem::Ios
    };
    let device_group = optional_text(params, "device_group", "--device-group")?;
    if let Some(group) = &device_group
        && (group.len() > MAX_DEVICE_GROUP_BYTES || validate_instance_alias(group).is_err())
    {
        return Err(super::unusable("--device-group"));
    }
    let key_salt_env = optional_text(params, "key_salt_env", "--key-salt-env")?;
    let asked = HandsetAsked {
        system,
        device_group,
        device_key,
        key_salt_env,
    };
    // Read once here, so that a variable that cannot give a salt refuses before anything is
    // written; the commit reads it again when it binds.
    asked.salt()?;
    Ok(asked)
}

/// Since 0.12.205 (`contracts/install-cli.md`, "A handset"): the handset `alias` that `command` adds, or
/// makes of an application, in the candidate `config` has its row in the private binding file that goes
/// in with it (`part`, the file the command staged, else the live one). check-config only notes a
/// handset without one, so the command asks for its own itself, after that check and before anything
/// live changes: `instance_invalid` with the `alias` and the `config_key` `device_binding` without a
/// row; a file that cannot be read is refused as `devices` refuses it.
pub(crate) fn require_binding(
    command: InstallLocation,
    alias: &str,
    config: &Path,
    part: Option<&Path>,
) -> Result<(), Outcome> {
    let unbound = devices::unbound_handsets(config, part)?;
    if unbound.iter().any(|handset| handset == alias) {
        return Err(super::refusal(command, InstallRefusal::InstanceInvalid)
            .alias(alias)
            .config_key(actingcommand_contract::DEVICE_BINDING_MEMBER));
    }
    Ok(())
}

/// Workflow #452: the optional application id: absent none; of another type `wrong_type`; of a
/// form the configuration's assembly refuses ([`application_id_form`]) `unusable`.
pub(crate) fn application_id_of(params: Params<'_>) -> Result<Option<String>, Outcome> {
    match params.get("application_id") {
        None => Ok(None),
        Some(Value::String(given)) if application_id_form(given) => Ok(Some(given.clone())),
        Some(Value::String(_)) => Err(super::unusable("--application-id")),
        Some(_) => Err(cli_line::usage_invalid(
            Some("--application-id"),
            ArgumentProblem::WrongType,
        )),
    }
}

/// Workflow #452: an application id the configuration's assembly takes for an entry, exactly its
/// rule and no stricter one: actingd's assembly refuses a blank one
/// (`application_identity_missing`), and the device registration it builds one longer than
/// [`MAX_INSTANCE_ALIAS_BYTES`] bytes or with a control character (`invalid_application_identity`,
/// the registration's own check in `crates/runtime-host`).
fn application_id_form(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= MAX_INSTANCE_ALIAS_BYTES
        && !text.chars().any(char::is_control)
}

/// Where the written application id came from (Workflow #452).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ApplicationIdFrom {
    /// The caller's `--application-id`.
    Given,
    /// The game's root: `applications.json`, `servers.<server>.application_id`.
    Declared,
}

/// A byte of a game or server word.
fn identifier_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
}

/// A game or server word: 1 to 128 bytes of `[a-z0-9._-]`, one path segment (the bundle's rule).
fn identifier(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text != "."
        && text != ".."
        && text.bytes().all(identifier_byte)
}

impl Asked {
    /// The row's parameters (Workflow #434 LAB-5B1b: read through its constant): a missing one is
    /// `actingctl_usage_invalid` (`required`), one of another type `wrong_type`, an empty or
    /// malformed one `unusable`, an index above 65535 `out_of_range`. Workflow #452: the optional
    /// `application_id` absent is none; given, of another type `wrong_type`, of a form the
    /// configuration's assembly refuses ([`application_id_form`]) `unusable`.
    pub(crate) fn of(params: Params<'_>) -> Result<Self, Outcome> {
        let alias = required_text(params, "alias", "<alias>")?;
        if validate_instance_alias(&alias).is_err() {
            return Err(super::unusable("<alias>"));
        }
        let game = required_text(params, "game", "--game")?;
        if !identifier(&game) {
            return Err(super::unusable("--game"));
        }
        let server = required_text(params, "server", "--server")?;
        if !identifier(&server) {
            return Err(super::unusable("--server"));
        }
        // Workflow #479 INST-H: `--like` was a handset's only; Workflow #513 B0: an emulator's too.
        let device = DeviceAsked::of(params, &[])?;
        // Workflow #515 T3: an Android handset's two optional members.
        let android = AndroidApplicationAsked::of(params, &device)?;
        let application_id = application_id_of(params)?;
        let like = optional_text(params, "like", "--like")?;
        if let Some(like) = &like
            && validate_instance_alias(like).is_err()
        {
            return Err(super::unusable("--like"));
        }
        Ok(Self {
            alias,
            game,
            server,
            device,
            application_id,
            like,
            android,
        })
    }
}

/// What the command added: what was asked, the minted id, the application id written and where it
/// came from (Workflow #452), the alias whose policy row gave the host and the capabilities (none
/// for a first row, Workflow #453 S1), the reason the instance is paused with ([`pause_reason`]),
/// and (Workflow #453 S3) whether its entry starts paused. Workflow #513 B0: and, for an emulator
/// added `--like` another, the members its entry took from that entry, by name. Hot slice 5: and the
/// entries of its phone the candidate gives its group ([`group_on_phone`]). Workflow #453 P3: and,
/// without `--like`, the packages its server declares ([`DefaultPackages`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Added {
    pub(crate) asked: Asked,
    pub(crate) instance_id: String,
    pub(crate) application_id: String,
    pub(crate) application_id_from: ApplicationIdFrom,
    pub(crate) capabilities_from: Option<String>,
    pub(crate) pause_reason: SchedulingPauseReason,
    pub(crate) start_paused: bool,
    pub(crate) copied: Option<Vec<String>>,
    pub(crate) default_packages: Option<DefaultPackages>,
    pub(crate) grouped: Vec<Grouped>,
}

/// Workflow #453 P3 (since 0.12.205; the coordinator's ruling: taken by default, an undeclared one never a
/// refusal): the packages an entry added without `--like` names, by package id: those the game's
/// `bundle.json` declares for the asked server by its maintenance uses `startup` and `recognition`, none
/// for a use that server's declarations do not have. The bundle index, validated before this is read,
/// has at most one package of each use per server, each one of its packs of that very server. In the
/// record both members are always there, `null` for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct DefaultPackages {
    startup_package: Option<String>,
    recognition_package: Option<String>,
    /// The `bundle.json` read.
    #[serde(skip)]
    bundle: PathBuf,
}

impl DefaultPackages {
    /// What the bundle of `bound` declares for `server`, and for no other server.
    fn declared(bound: &Bound, server: &str) -> Self {
        let of = |purpose: MaintenanceUse| {
            bound
                .index
                .maintenance()
                .iter()
                .find(|entry| entry.server == server && entry.uses.contains(&purpose))
                .map(|entry| entry.package_id.clone())
        };
        Self {
            startup_package: of(MaintenanceUse::Startup),
            recognition_package: of(MaintenanceUse::Recognition),
            bundle: bound.game_root.join(STANDARD_PACK_BUNDLE_FILE),
        }
    }

    /// Each package by the entry's member that names it, in the order a `--like` entry's are written.
    fn by_member(&self) -> [(&'static str, Option<&str>); 2] {
        let [startup, recognition] = LIKE_MEMBERS;
        [
            (startup, self.startup_package.as_deref()),
            (recognition, self.recognition_package.as_deref()),
        ]
    }

    /// The entry's members, those declared: `{package: <game root>/<package id>}`, where an installed
    /// standard package keeps each of its packages (`contracts/package-reference.md`, "Standard package
    /// root"); `written` is the game root as the configuration writes its standard-pack root, so the
    /// entry's path is relative where that root is, and the assembly resolves both the same way. Whether
    /// the package there is usable is not asked here: check-config prepares a recognition package, and a
    /// startup package is admitted when it runs, as for a `--like` entry's.
    fn members(&self, written: &Path) -> Vec<(String, Value)> {
        self.by_member()
            .into_iter()
            .filter_map(|(member, package_id)| {
                let package = written.join(package_id?);
                Some((
                    member.to_owned(),
                    json!({"package": package.to_string_lossy()}),
                ))
            })
            .collect()
    }

    /// The caveat `default_packages_undeclared` of `instance add`, with the game, its `bundle.json` and
    /// the entry's members left unwritten as `names`; none when both packages are declared.
    fn undeclared(&self, game: &str) -> Option<Outcome> {
        let left = self
            .by_member()
            .into_iter()
            .filter(|(_, package_id)| package_id.is_none())
            .map(|(member, _)| member)
            .collect::<Vec<_>>();
        (!left.is_empty()).then(|| {
            super::caveat(ADD, InstallCaveat::DefaultPackagesUndeclared)
                .game(game.to_owned())
                .path(&self.bundle)
                .names(left)
        })
    }

    /// Fix round 1: what an answer says of the declared recognition package, as its member
    /// [`DEFAULT_PACKAGE`], with `note`; nothing when the server declares none.
    fn recognition_said(&self, note: &str) -> Option<Value> {
        let [_, member] = LIKE_MEMBERS;
        let package_id = self.recognition_package.as_deref()?;
        Some(json!({
            "member": member,
            "package_id": package_id,
            "declared_in": files::plain(&self.bundle),
            "note": note,
        }))
    }

    /// Fix round 1: [`DEFAULT_PACKAGE`] of an addition whose dry run the Runtime refused with `refused`
    /// because the declared recognition package is the first it would use; `hot_only` when the command
    /// may not restart it. Nothing for a refusal of any other cause.
    pub(crate) fn first_in_use(&self, refused: &Outcome, hot_only: bool) -> Option<Value> {
        if !super::instance_change::brings_first_recognition_package(refused) {
            return None;
        }
        self.recognition_said(if hot_only {
            FIRST_PACKAGE_HOT_ONLY_NOTE
        } else {
            FIRST_PACKAGE_NOTE
        })
    }

    /// Fix round 1: [`DEFAULT_PACKAGE`] of the addition of `alias` whose candidate was refused with
    /// `refusal` because of the declared recognition package ([`reader_refused`]). Nothing for a refusal
    /// of any other cause, another instance's package among them.
    pub(crate) fn refused_by_check(&self, alias: &str, refusal: &Outcome) -> Option<Value> {
        if !reader_refused(alias, refusal) {
            return None;
        }
        self.recognition_said(REFUSED_PACKAGE_NOTE)
    }
}

/// Workflow #453 P3 fix round 1: whether `outcome`, or a cause below it, is check-config's refusal of the
/// recognition package the entry of `alias` names (`fact_reader_binding_invalid`), found by the problem it
/// carries beside the instance.
fn reader_refused(alias: &str, outcome: &Outcome) -> bool {
    (outcome.value("reader_problem").is_some()
        && outcome.value("instance_id").and_then(Value::as_str) == Some(alias))
        || outcome
            .causes()
            .iter()
            .any(|link| reader_refused(alias, link.outcome()))
}

/// Workflow #513 hot slice 5: an entry of the configuration the candidate gives the device group of the
/// handset it adds: its alias, and the members written into it, by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Grouped {
    pub(crate) alias: String,
    pub(crate) written: Vec<String>,
}

/// Workflow #421 INST-5 fix 1: [`Added`] as a record, its pause reason the name type as the hold's
/// records keep a reason (`super::hold`). Workflow #452: and the application id with where it came
/// from, two additive members. Workflow #453 S1: `capabilities_from` is `null` for a first row.
/// Workflow #453 S3: `start_paused: true` when the entry carries the member (the candidate committed
/// while no Runtime answers), absent otherwise, so the record of a candidate for a running Runtime
/// is as before. Workflow #479 INST-H: an emulator's record is the one of before, member for member;
/// a handset's has no `instance_index`, `touch_backend` or `capture_backend` and has `device` and,
/// when given, `device_group` and `like` in their place. Workflow #513 B0: an emulator's added
/// `--like` another has `like` and `copied` (the members taken from that entry, by name, in the
/// order written) after its three members; without it, and a handset's, the one of before. Hot slice 5:
/// `grouped`, last, when the candidate gives other entries the handset's group; absent otherwise.
/// Workflow #453 P3: without `--like`, `default_packages` in the place of `like` and `copied`; absent with
/// it, so that record is the one of before.
#[derive(Serialize)]
struct AddedRecord<'a> {
    alias: &'a str,
    instance_id: &'a str,
    game: &'a str,
    server: &'a str,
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
    /// Workflow #515 T3: an Android handset's, when given; absent otherwise, so every other record
    /// is the one of before.
    #[serde(skip_serializing_if = "Option::is_none")]
    android_user_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    launch_component: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    like: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copied: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_packages: Option<&'a DefaultPackages>,
    capabilities_from: Option<&'a str>,
    pause_reason: &'a SchedulingPauseReason,
    application_id: &'a str,
    application_id_from: ApplicationIdFrom,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    start_paused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    grouped: Option<&'a [Grouped]>,
}

impl Added {
    /// As the journal (`inputs.instance_add`) and the answer (`added`) record it.
    pub(crate) fn value(&self) -> Value {
        let (emulator, handset) = match &self.asked.device {
            DeviceAsked::Emulator(emulator) => (Some(emulator), None),
            DeviceAsked::Handset(handset) => (None, Some(handset)),
        };
        // Workflow #479 INST-HA: an Android handset's two backends, as an emulator's are recorded.
        let backends = handset.and_then(HandsetAsked::backends);
        super::hold::record_value(AddedRecord {
            alias: &self.asked.alias,
            instance_id: &self.instance_id,
            game: &self.asked.game,
            server: &self.asked.server,
            instance_index: emulator.map(|emulator| emulator.mumu_index),
            touch_backend: emulator
                .map(|emulator| emulator.touch_backend.as_str())
                .or_else(|| backends.map(|backends| backends.touch_backend.as_str())),
            capture_backend: emulator
                .map(|emulator| emulator.capture_backend.as_str())
                .or_else(|| backends.map(|backends| backends.capture_backend.as_str())),
            device: handset.map(handset_device),
            device_group: handset.and_then(|handset| handset.device_group.as_deref()),
            android_user_id: self.asked.android.android_user_id,
            launch_component: self.asked.android.launch_component.as_deref(),
            like: self.asked.like.as_deref(),
            copied: self.copied.as_deref(),
            default_packages: self.default_packages.as_ref(),
            capabilities_from: self.capabilities_from.as_deref(),
            pause_reason: &self.pause_reason,
            application_id: &self.application_id,
            application_id_from: self.application_id_from,
            start_paused: self.start_paused,
            grouped: (!self.grouped.is_empty()).then_some(self.grouped.as_slice()),
        })
    }

    /// Workflow #453 P3: what every answer that names the instance as added notes beside its outcome: the
    /// packages its server does not declare ([`DefaultPackages::undeclared`]); nothing with `--like`.
    pub(crate) fn notes(&self) -> Vec<Outcome> {
        self.default_packages
            .iter()
            .filter_map(|packages| packages.undeclared(&self.asked.game))
            .collect()
    }
}

/// The candidate: what it adds and its bytes.
pub(crate) struct Composed {
    pub(crate) added: Added,
    pub(crate) bytes: Vec<u8>,
}

/// `instance_invalid` of `instance add`.
fn invalid() -> Outcome {
    super::refusal(ADD, InstallRefusal::InstanceInvalid)
}

/// Workflow #479 INST-H: the members `--like <like>` gives a handset of the asked game: the
/// `startup_package` and `recognition_package` of the entry `like` of `instances`, those it names,
/// in that order, and nothing else of it. An alias no entry has, or one whose row of `rows` is of
/// another game (or that has none), is refused `instance_invalid` with `aliases` `[like]` and
/// `game`. Workflow #513 B0: for an emulator, the `startup_package`, `recognition_package`,
/// `resource_package` and `start_emulator` of the entry `like`, those it names, in that order,
/// and nothing else of it; refused alike when that entry is no emulator's ([`emulator_entry`]) or
/// its row is not of the asked game and server.
fn like_members(
    instances: &[Value],
    rows: &[Value],
    like: &str,
    asked: &Asked,
) -> Result<Vec<(String, Value)>, Outcome> {
    let refused = || {
        invalid()
            .aliases(vec![like.to_owned()])
            .game(asked.game.clone())
    };
    let entry = instances
        .iter()
        .find(|entry| text_of(entry, "alias") == Some(like))
        .ok_or_else(refused)?;
    // Workflow #513 B0: an emulator takes its four from an emulator's entry of its server alone.
    let (members, server): (&[&str], Option<&str>) = match &asked.device {
        DeviceAsked::Emulator(_) if !emulator_entry(entry) => return Err(refused()),
        DeviceAsked::Emulator(_) => (&EMULATOR_LIKE_MEMBERS[..], Some(asked.server.as_str())),
        DeviceAsked::Handset(_) => (&LIKE_MEMBERS[..], None),
    };
    if !rows.iter().any(|row| {
        text_of(row, "instance_id") == Some(like)
            && text_of(row, "game_id") == Some(asked.game.as_str())
            && server.is_none_or(|server| text_of(row, "server_id") == Some(server))
    }) {
        return Err(refused());
    }
    Ok(members
        .iter()
        .filter_map(|member| {
            entry
                .get(*member)
                .map(|value| ((*member).to_owned(), value.clone()))
        })
        .collect())
}

/// Workflow #513 hot slice 5: an entry of `instances` as the candidate writes it, at its place, and what
/// the record says of it.
struct GroupWritten {
    at: usize,
    entry: Map<String, Value>,
    grouped: Grouped,
}

/// Workflow #513 hot slice 5 (since 0.12.198; `contracts/install-cli.md`, "The applications of one
/// phone"): the entries the handset `handset` joins on its phone that name no device group yet, each
/// given the handset's own ([`with_group`]): two applications of one phone are one group's, and an entry
/// that ran there alone names none. Only an entry that can be one of several is written into: a handset
/// of the same device system whose entry names a startup package, which check-config asks of every
/// member. Every other alias of that phone, one of another group included, is left as it is, and so is
/// one whose binding cannot be read here: the binding's own rules refuse it right after
/// (`crate::rescue`). None for a handset added without a group.
fn group_on_phone(
    paths: &Paths,
    config: &Value,
    instances: &[Value],
    handset: &HandsetAsked,
) -> Result<Vec<GroupWritten>, Outcome> {
    let Some(group) = handset.device_group.as_deref() else {
        return Ok(Vec::new());
    };
    let salt = handset.salt()?;
    let on_phone = devices::aliases_of_phone(&paths.config(), &handset.device_key, salt.as_ref())
        .unwrap_or_default();
    Ok(instances
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            handset_system(entry) == Some(handset.device_system())
                && !names(entry, DEVICE_GROUP)
                && names(entry, STARTUP_PACKAGE_MEMBER)
        })
        .filter_map(|(at, entry)| {
            let alias = text_of(entry, "alias")?;
            if !on_phone.iter().any(|bound| bound == alias) {
                return None;
            }
            let (entry, written) = with_group(entry.as_object()?, group, config);
            Some(GroupWritten {
                at,
                entry,
                grouped: Grouped {
                    alias: alias.to_owned(),
                    written,
                },
            })
        })
        .collect())
}

/// Workflow #513 hot slice 5: the entry `entry` in the device group `group`, and the members written,
/// by name: `device_group` after its `device`, where [`handset_members`] writes it, and `idle.action`
/// `none` when neither the entry names an action nor the section's in `config` is one a member may have
/// (`none`, `return_home`; `contracts/device-group.md`, "The configuration form"). An action the entry
/// names itself is a person's and stays: check-config names one a member may not have.
fn with_group(
    entry: &Map<String, Value>,
    group: &str,
    config: &Value,
) -> (Map<String, Value>, Vec<String>) {
    let action = |idle: Option<&Value>| {
        idle.and_then(|idle| idle.get(IDLE_ACTION_MEMBER))
            .filter(|action| !action.is_null())
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let members_may = [
        IdleAction::None.as_str(),
        IdleAction::ReturnHome(0).as_str(),
    ];
    let rests = action(entry.get(IDLE_MEMBER)).is_none()
        && !action(config.get(IDLE_MEMBER))
            .is_some_and(|section| members_may.contains(&section.as_str()));
    let own_idle = entry.get(IDLE_MEMBER).is_some_and(Value::is_object);
    let mut members = Map::new();
    let mut written = vec![DEVICE_GROUP.to_owned()];
    for (name, value) in entry {
        if name == DEVICE_GROUP || (name == IDLE_MEMBER && rests && !own_idle) {
            continue;
        }
        let mut value = value.clone();
        if name == IDLE_MEMBER && rests {
            value[IDLE_ACTION_MEMBER] = json!(IdleAction::None.as_str());
        }
        members.insert(name.clone(), value);
        if name == DEVICE_MEMBER {
            members.insert(DEVICE_GROUP.to_owned(), json!(group));
            if rests && !own_idle {
                members.insert(IDLE_MEMBER.to_owned(), idle_none());
            }
        }
    }
    if rests {
        written.push(IDLE_MEMBER.to_owned());
    }
    (members, written)
}

/// Whether `entry` names `member`: a member left out or `null` names nothing.
fn names(entry: &Value, member: &str) -> bool {
    entry.get(member).is_some_and(|value| !value.is_null())
}

/// Workflow #513 hot slice 5: the device system of a handset's entry (`contracts/device-binding.md`,
/// "Device kind": Android when it names none); none for any other entry.
pub(crate) fn handset_system(entry: &Value) -> Option<DeviceSystem> {
    let device = entry
        .get(DEVICE_MEMBER)
        .filter(|device| text_of(device, "kind") == Some(HANDSET_KIND))?;
    Some(
        if text_of(device, "system") == Some(DeviceSystem::Ios.as_str()) {
            DeviceSystem::Ios
        } else {
            DeviceSystem::Android
        },
    )
}

/// Workflow #513 B0: whether `entry` is an emulator's (`contracts/device-binding.md`, "Device
/// kind"): one without `device` (or with `device` `null`), or whose `device.kind` is `emulator`.
pub(crate) fn emulator_entry(entry: &Value) -> bool {
    entry
        .get("device")
        .filter(|device| !device.is_null())
        .is_none_or(|device| text_of(device, "kind") == Some(EMULATOR_KIND))
}

/// The members of `config` at `pointer` as a list; a missing or other member refuses with `key`.
fn list<'a>(config: &'a Value, pointer: &str, key: &str) -> Result<&'a Vec<Value>, Outcome> {
    config
        .pointer(pointer)
        .and_then(Value::as_array)
        .ok_or_else(|| invalid().config_key(key))
}

fn text_of<'a>(entry: &'a Value, member: &str) -> Option<&'a str> {
    entry.get(member).and_then(Value::as_str)
}

/// The new row's host and capabilities, and the alias of the row they were taken from (none for a
/// first row, Workflow #453 S1).
struct RowSource {
    host_id: String,
    capabilities: Vec<Value>,
    capabilities_from: Option<String>,
}

/// The host and the capabilities of a row of `rows` (not empty) of the asked game and server,
/// else of the asked game, else of the first row; a row without them refuses with
/// `policy.facts.instances`.
fn sibling_source(rows: &[Value], asked: &Asked) -> Result<RowSource, Outcome> {
    let same = |row: &&Value, server: bool| {
        text_of(row, "game_id") == Some(asked.game.as_str())
            && (!server || text_of(row, "server_id") == Some(asked.server.as_str()))
    };
    let sibling = rows
        .iter()
        .find(|row| same(row, true))
        .or_else(|| rows.iter().find(|row| same(row, false)))
        .or_else(|| rows.first())
        .ok_or_else(|| invalid().config_key(POLICY_INSTANCES_KEY))?;
    let (Some(capabilities_from), Some(host_id), Some(capabilities)) = (
        text_of(sibling, "instance_id"),
        text_of(sibling, "host_id"),
        sibling
            .get("capability_operation_ids")
            .and_then(Value::as_array),
    ) else {
        return Err(invalid().config_key(POLICY_INSTANCES_KEY));
    };
    Ok(RowSource {
        host_id: host_id.to_owned(),
        capabilities: capabilities.clone(),
        capabilities_from: Some(capabilities_from.to_owned()),
    })
}

/// Workflow #453 S1: the host and the capabilities of a first row (`policy.facts.instances`
/// empty), taken from the configuration alone. In catalog mode (`policy.catalog` present and not
/// `null`) the catalog, not the installer, says what an instance can run: refused with
/// `policy.facts.instances`, as before. In composer mode the host is the one
/// `policy.resources.hosts[].host_id` (no list, no host, several, or one without a `host_id`
/// refuses with `policy.resources.hosts`), the capabilities the composer's one operation, and no
/// row gave them.
fn first_row_source(config: &Value) -> Result<RowSource, Outcome> {
    if config
        .pointer("/policy/catalog")
        .is_some_and(|catalog| !catalog.is_null())
    {
        return Err(invalid().config_key(POLICY_INSTANCES_KEY));
    }
    let hosts = list(config, "/policy/resources/hosts", HOSTS_KEY)?;
    let [host] = hosts.as_slice() else {
        return Err(invalid().config_key(HOSTS_KEY));
    };
    let host_id = text_of(host, "host_id").ok_or_else(|| invalid().config_key(HOSTS_KEY))?;
    Ok(RowSource {
        host_id: host_id.to_owned(),
        capabilities: vec![Value::from(STANDARD_PACK_OPERATION_ID)],
        capabilities_from: None,
    })
}

/// Composes the candidate from the live configuration `loaded.config` (the selected one) for
/// `asked`, refusing (`instance_invalid`) what the module description lists: the candidate for a
/// running Runtime, whose entries gain no `start_paused`.
pub(crate) fn compose(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    asked: &Asked,
) -> Result<Composed, Outcome> {
    composed(host, paths, loaded, asked, false)
}

/// Workflow #453 S3: the candidate [`compose`] composes, its new entry, and no other, carrying
/// `start_paused: true` as its last member: the candidate committed while no Runtime answers,
/// whose instance the Runtime's next start holds with `instance.added`.
pub(crate) fn compose_starting_paused(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    asked: &Asked,
) -> Result<Composed, Outcome> {
    composed(host, paths, loaded, asked, true)
}

/// The candidate for `asked`; its new entry declares `start_paused: true` when `start_paused`.
fn composed(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    asked: &Asked,
    start_paused: bool,
) -> Result<Composed, Outcome> {
    let config = &loaded.config;
    let instances = list(config, "/instances", INSTANCES_KEY)?;
    // Workflow #453 S1: without `policy` (absent or `null`, as the configuration's assembly reads
    // it) there is nothing to put a row in.
    if config.get(POLICY_KEY).is_none_or(Value::is_null) {
        return Err(invalid().config_key(POLICY_KEY));
    }
    let rows = list(config, "/policy/facts/instances", POLICY_INSTANCES_KEY)?;
    // The alias: neither place may have it.
    if instances
        .iter()
        .any(|entry| text_of(entry, "alias") == Some(asked.alias.as_str()))
        || rows
            .iter()
            .any(|row| text_of(row, "instance_id") == Some(asked.alias.as_str()))
    {
        return Err(invalid().alias(asked.alias.clone()));
    }
    // The emulator's index: no entry may bind it.
    if let DeviceAsked::Emulator(emulator) = &asked.device {
        let holders = index_holders(instances, emulator.mumu_index, None);
        if !holders.is_empty() {
            return Err(invalid()
                .alias(asked.alias.clone())
                .instance_index(emulator.mumu_index)
                .aliases(holders));
        }
    }
    // Workflow #479 INST-H: the members a handset takes from the `--like` entry. Workflow #513 B0:
    // or an emulator.
    let copied = match &asked.like {
        Some(like) => like_members(instances, rows, like, asked)?,
        None => Vec::new(),
    };
    // The game and the server: the installation's packages must bind them.
    let bound = bound_bundle(paths, config, &asked.game, &asked.server, ADD)?;
    // Workflow #453 P3: without `--like`, the packages that bundle declares for the server.
    let default_packages = asked
        .like
        .is_none()
        .then(|| DefaultPackages::declared(&bound, &asked.server));
    let declared = default_packages
        .as_ref()
        .map(|packages| packages.members(&bound.written))
        .unwrap_or_default();
    // Workflow #452: the application id, the one given, else the one the game's root declares for
    // the server (Workflow #479 INST-H: on the device's system); with neither the command refuses
    // here, before anything is written.
    let (application_id, application_id_from) = match &asked.application_id {
        Some(given) => (given.clone(), ApplicationIdFrom::Given),
        None => (
            declared_application_id(
                &bound.game_root,
                &asked.game,
                &asked.server,
                asked.device.system(),
                ADD,
            )?,
            ApplicationIdFrom::Declared,
        ),
    };
    // The host and the capabilities: those of a row of the same game and server, else of the same
    // game, else of the first row; (Workflow #453 S1) with no row, a first row's.
    let RowSource {
        host_id,
        capabilities,
        capabilities_from,
    } = if rows.is_empty() {
        first_row_source(config)?
    } else {
        sibling_source(rows, asked)?
    };
    // Hot slice 5: the applications the handset joins on its phone, and their largest id.
    let (group, written) = match &asked.device {
        DeviceAsked::Handset(handset) => (
            handset.device_group.as_deref(),
            group_on_phone(paths, config, instances, handset)?,
        ),
        DeviceAsked::Emulator(_) => (None, Vec::new()),
    };
    let above = instances
        .iter()
        .enumerate()
        .filter(|(at, entry)| {
            group.is_some()
                && (text_of(entry, DEVICE_GROUP) == group
                    || written.iter().any(|written| written.at == *at))
        })
        .filter_map(|(_, entry)| text_of(entry, "instance_id").and_then(id_number))
        .max();
    let instance_id = mint(&used_ids(host, paths, instances)?, above)?;
    let added = Added {
        asked: asked.clone(),
        instance_id,
        application_id,
        application_id_from,
        capabilities_from,
        pause_reason: pause_reason()?,
        start_paused,
        // Workflow #513 B0: an emulator added `--like` another names what it took, by name; a
        // handset's record is the one of before.
        copied: (asked.like.is_some() && matches!(asked.device, DeviceAsked::Emulator(_)))
            .then(|| copied.iter().map(|(name, _)| name.clone()).collect()),
        default_packages,
        grouped: written
            .iter()
            .map(|written| written.grouped.clone())
            .collect(),
    };
    let mut members = Map::new();
    members.insert("alias".to_owned(), json!(asked.alias));
    members.insert("instance_id".to_owned(), json!(added.instance_id));
    members.insert("application_id".to_owned(), json!(added.application_id));
    // Workflow #479 INST-H: the emulator's three members, or the handset's device and its group's
    // two members when it joins one; then the members of the `--like` entry (Workflow #513 B0: an
    // emulator's too; none without `--like`).
    members.extend(match &asked.device {
        DeviceAsked::Emulator(emulator) => emulator_members(emulator),
        DeviceAsked::Handset(handset) => handset_members(handset),
    });
    // Workflow #515 T3: an Android handset's user and launch component, those given.
    members.extend(asked.android.members());
    members.extend(copied);
    // Workflow #453 P3: or, without `--like`, the packages its server declares.
    members.extend(declared);
    // Workflow #453 S3: the entry of a candidate committed while no Runtime answers starts paused;
    // the member comes last, after the six members of before.
    if start_paused {
        members.insert(START_PAUSED.to_owned(), Value::Bool(true));
    }
    let entry = Value::Object(members);
    let row = json!({
        "instance_id": asked.alias,
        "server_id": asked.server,
        "game_id": asked.game,
        "host_id": host_id,
        "available": true,
        "capability_operation_ids": capabilities,
        "preferred_task_ids": [],
    });
    let mut document = config.clone();
    if let Some(Value::Array(items)) = document.pointer_mut("/instances") {
        for written in written {
            if let Some(item) = items.get_mut(written.at) {
                *item = Value::Object(written.entry);
            }
        }
    }
    for (pointer, member) in [("/instances", entry), ("/policy/facts/instances", row)] {
        if let Some(Value::Array(items)) = document.pointer_mut(pointer) {
            items.push(member);
        }
    }
    let live = files::read_all(&paths.config()).map_err(|cause| {
        super::refusal(ADD, InstallRefusal::ConfigUnreadable)
            .path(paths.config())
            .caused_by(cause)
    })?;
    Ok(Composed {
        added,
        bytes: encoded(&document, live.windows(2).any(|pair| pair == b"\r\n"))?,
    })
}

/// The document as pretty JSON with a final line end, `\r\n` when the live file used it (a JSON
/// text holds no line end inside a string, so every `\n` is one).
pub(crate) fn encoded(document: &Value, crlf: bool) -> Result<Vec<u8>, Outcome> {
    let mut bytes =
        serde_json::to_vec_pretty(document).map_err(|error| files::json_failure(&error))?;
    bytes.push(b'\n');
    if !crlf {
        return Ok(bytes);
    }
    let mut converted = Vec::with_capacity(bytes.len() + bytes.len() / 16);
    for byte in bytes {
        if byte == b'\n' {
            converted.push(b'\r');
        }
        converted.push(byte);
    }
    Ok(converted)
}

/// The standard-pack root as the configuration writes it: absolute, or relative to the root.
fn packs_root(config: &Value) -> Option<&Path> {
    actingcommand_runtime_config::member(config, ROOT_KEY)
        .and_then(Value::as_str)
        .filter(|root| !root.is_empty())
        .map(Path::new)
}

/// Workflow #479 INST-H: an emulator's three members, in the entry's order.
pub(crate) fn emulator_members(emulator: &EmulatorAsked) -> Vec<(String, Value)> {
    vec![
        ("instance_index".to_owned(), json!(emulator.mumu_index)),
        ("touch_backend".to_owned(), json!(emulator.touch_backend)),
        (
            "capture_backend".to_owned(),
            json!(emulator.capture_backend),
        ),
    ]
}

/// Workflow #479 INST-H: an iOS handset's members, in the entry's order: `device`, then
/// `device_group` and `idle: {action: "none"}` when it joins a group (`contracts/device-group.md`,
/// "The configuration form": a member of a group of several turns no idle action on). Workflow
/// #479 INST-HA: an Android handset's are its two backends, in an emulator's order, then its
/// `device` (`contracts/device-binding.md`, "Device kind": the entry the contract writes); Workflow
/// #437 AG-2: then, when it joins a group, the same two members as an iOS handset's.
pub(crate) fn handset_members(handset: &HandsetAsked) -> Vec<(String, Value)> {
    let mut members = match handset.backends() {
        Some(backends) => vec![
            ("touch_backend".to_owned(), json!(backends.touch_backend)),
            (
                "capture_backend".to_owned(),
                json!(backends.capture_backend),
            ),
        ],
        None => Vec::new(),
    };
    members.push(("device".to_owned(), handset_device(handset)));
    if let Some(group) = &handset.device_group {
        members.push((
            actingcommand_runtime_config::DEVICE_GROUP.to_owned(),
            json!(group),
        ));
        members.push((IDLE_MEMBER.to_owned(), idle_none()));
    }
    members
}

/// The aliases of the entries of `instances` that bind the emulator index `index`, but `except`.
pub(crate) fn index_holders(instances: &[Value], index: u16, except: Option<&str>) -> Vec<String> {
    instances
        .iter()
        .filter(|entry| {
            entry.get("instance_index").and_then(Value::as_u64) == Some(u64::from(index))
                && (except.is_none() || text_of(entry, "alias") != except)
        })
        .map(|entry| text_of(entry, "alias").unwrap_or_default().to_owned())
        .collect()
}

/// The game is a game root of the configuration's standard-pack root whose `bundle.json` the
/// contract crate reads (its `game` the directory's), and the server one a pack of it names; the
/// game root. Workflow #479 INST-H: refused `instance_invalid` of `location`.
pub(crate) fn bound(
    paths: &Paths,
    config: &Value,
    game: &str,
    server: &str,
    location: InstallLocation,
) -> Result<PathBuf, Outcome> {
    bound_bundle(paths, config, game, server, location).map(|bound| bound.game_root)
}

/// Workflow #453 P3: what [`bound`] found: the game root, the same directory as the configuration writes
/// its standard-pack root (absolute, or relative to the root), and its bundle index, valid.
struct Bound {
    game_root: PathBuf,
    written: PathBuf,
    index: BundleIndex,
}

/// [`bound`], with the bundle index it read. Workflow #453 P3: `instance add` reads the maintenance
/// declarations of the asked server from it.
fn bound_bundle(
    paths: &Paths,
    config: &Value,
    game: &str,
    server: &str,
    location: InstallLocation,
) -> Result<Bound, Outcome> {
    let refused =
        || super::refusal(location, InstallRefusal::InstanceInvalid).game(game.to_owned());
    let written = packs_root(config)
        .ok_or_else(|| refused().config_key(ROOT_KEY))?
        .join(game);
    // An absolute root stands as it is; a relative one is against the root.
    let game_root = paths.root.join(&written);
    let bundle = game_root.join(STANDARD_PACK_BUNDLE_FILE);
    let unbound = || refused().path(&bundle);
    let bytes = files::read_all(&bundle).map_err(|cause| unbound().caused_by(cause))?;
    let index: BundleIndex = serde_json::from_slice(files::without_bom(&bytes))
        .map_err(|error| unbound().caused_by(files::json_failure(&error)))?;
    index
        .validate()
        .map_err(|error| unbound().caused_by(Outcome::new(error.code())))?;
    if index.game != game {
        return Err(unbound());
    }
    if !index.packs.iter().any(|pack| pack.server == server) {
        return Err(unbound().server(server.to_owned()));
    }
    Ok(Bound {
        game_root,
        written,
        index,
    })
}

/// Workflow #452: the application id the game root `game_root` declares for the asked server, read
/// as the host's idle action reads it (`applications.json`, a leading byte-order mark skipped,
/// `servers.<server>.application_id`). Workflow #479 APP-SYS: by the contract crate's one rule of
/// that member, `server_application_id`, which the host's idle action reads it by too, on Android,
/// the system of the emulator this command adds: the `android` row of the server's
/// `system_application_ids` when it writes one, else `application_id`. No file, an unreadable or
/// non-JSON one, no such member, a `system_application_ids` that breaks its rules, or an id not of
/// the form the configuration's assembly takes ([`application_id_form`]) refuses
/// `instance_invalid` with `game`, `server`, the file's `path` and the read's failure as the cause
/// when there is one. Workflow #479 INST-H: on the device system `system` (`ios`: the `ios` row,
/// else `application_id`), refused as `location`.
pub(crate) fn declared_application_id(
    game_root: &Path,
    game: &str,
    server: &str,
    system: DeviceSystem,
    location: InstallLocation,
) -> Result<String, Outcome> {
    let path = game_root.join(APPLICATIONS_FILE);
    let undeclared = || {
        super::refusal(location, InstallRefusal::InstanceInvalid)
            .game(game.to_owned())
            .server(server.to_owned())
            .path(&path)
    };
    let bytes = files::read_all(&path).map_err(|cause| undeclared().caused_by(cause))?;
    let table: Value = serde_json::from_slice(files::without_bom(&bytes))
        .map_err(|error| undeclared().caused_by(files::json_failure(&error)))?;
    actingcommand_contract::server_application_id(&table, server, system)
        .ok()
        .filter(|declared| application_id_form(declared))
        .map(str::to_owned)
        .ok_or_else(undeclared)
}

/// Every instance id the live file names and every one a journal of the root recorded as added.
fn used_ids(
    host: &dyn Host,
    paths: &Paths,
    instances: &[Value],
) -> Result<BTreeSet<String>, Outcome> {
    let mut used = instances
        .iter()
        .filter_map(|entry| text_of(entry, "instance_id").map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let ids = journal::operation_ids(paths).map_err(|cause| {
        super::refusal(ADD, InstallRefusal::StateInvalid)
            .path(paths.operations())
            .caused_by(cause)
    })?;
    for id in ids {
        let Ok(operation) = Operation::load(host, paths, &id, ADD) else {
            continue;
        };
        if let Some(added) = operation
            .journal()
            .inputs
            .get(super::config_swap::ADDED_INPUT)
            .and_then(|added| text_of(added, "instance_id"))
        {
            used.insert(added.to_owned());
        }
    }
    Ok(used)
}

/// The number an instance id's 32 hexadecimal digits write, whose order is the ids' own (the smallest
/// id of a device group keys its device); none for a text of another form.
fn id_number(id: &str) -> Option<u128> {
    let digits = id.strip_prefix(INSTANCE_ID_PREFIX)?;
    (digits.len() == 32)
        .then(|| u128::from_str_radix(digits, 16).ok())
        .flatten()
}

/// Workflow #513 hot slice 5: the id minted as `minted` raised above `above`: its first half one more
/// than that id's, its second the minted id's own first, which tells this minting from every other (the
/// clock, the process and a counter). None above the last first half there is.
fn raised(minted: u128, above: u128) -> Option<String> {
    let first = (above >> 64) + 1;
    (first <= u128::from(u64::MAX)).then(|| {
        format!(
            "{INSTANCE_ID_PREFIX}{:032x}",
            (first << 64) | (minted >> 64)
        )
    })
}

/// A minted instance id that `used` does not hold. Workflow #513 hot slice 5: and that is larger than
/// `above`, the largest id of the applications it joins on their phone, when there is one
/// ([`raised`]). An id begins with the clock, but the process and the counter are folded into it, so
/// one minted within a day or so of another may be the smaller; a running Runtime refuses such an
/// addition, which would key the device of the others anew (`other_instances_affected`).
fn mint(used: &BTreeSet<String>, above: Option<u128>) -> Result<String, Outcome> {
    let issuer =
        IdentifierIssuer::new().map_err(|error| invalid().caused_by(Outcome::new(error.code())))?;
    for _ in 0..MINT_ATTEMPTS {
        let issued = issuer
            .mint_instance_id()
            .map_err(|error| invalid().caused_by(Outcome::new(error.code())))?;
        let Ok(Value::String(id)) = serde_json::to_value(issued.transport()) else {
            return Err(invalid().config_key(INSTANCES_KEY));
        };
        let id = match above.zip(id_number(&id)) {
            Some((above, minted)) if minted <= above => {
                raised(minted, above).ok_or_else(|| invalid().config_key(INSTANCES_KEY))?
            }
            _ => id,
        };
        if !used.contains(&id) {
            return Ok(id);
        }
    }
    Err(invalid().config_key(INSTANCES_KEY))
}

/// Writes the candidate's `bytes` beside the live file as `actingd.config.json.new-<ms>.part`, a
/// name no file has (`<ms>` the host's clock, the next free one); the file's name.
pub(crate) fn stage(host: &dyn Host, paths: &Paths, bytes: &[u8]) -> Result<String, Outcome> {
    let mut ms = host.now_unix_ms();
    loop {
        let name = format!("{CONFIG_FILE}.new-{ms}.part");
        if files::create_new(&paths.root.join(&name), bytes)? {
            return Ok(name);
        }
        ms += 1;
    }
}
