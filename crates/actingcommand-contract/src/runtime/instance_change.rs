// SPDX-License-Identifier: AGPL-3.0-only

//! A change of one instance's configuration entry while the Runtime runs (Workflow #513 B1-1a, the
//! coordinator's shape; `runtime-client` revision 21; `contracts/runtime-interface.md`, "Changing
//! one instance while the Runtime runs"): what `ApplyInstanceChange` answers. The Runtime reads
//! the file the request names as its start reads its configuration and compares it with the
//! configuration in use; the answer is the one instance whose part of the file differs, and how.
//! The shape holds every kind of change (an instance added, removed or changed); which kinds a
//! Runtime applies, and whether it applies any, is the Runtime's. Workflow #501 E1
//! (`runtime-client` revision 38): the answer may also be that no instance's part differs and only
//! the section `external_runners` does. Workflow #513 B1-4 (no revision changes): how a Runtime takes
//! each member of a changed entry ([`instance_member_change`]; since 0.12.196 of a handset's entry
//! [`handset_member_change`]), the one list the Runtime, the
//! daemon's reader of the file and the Lab read. External runners E4 (`runtime-client` revision 40):
//! an apply asked for them also answers the tasks a pause still holds over a runner it registered
//! ([`RunnerPausedTask`]). Workflow #513, an emulator renumbered (`runtime-client` revision 46): the
//! members that say which emulator an entry is ([`EMULATOR_MEMBERS`]) are taken on a quiet instance,
//! and an apply asked for it also answers the device the instance had and the one it has
//! ([`InstanceDeviceChange`]). Since 0.12.201 (no revision changes) an instance moved between an emulator
//! and a phone is a change too ([`swap_member_change`]), one side of whose device is a handset.

use crate::{DeviceSystem, InstanceDeviceKind, InstanceId};
use serde::{Deserialize, Serialize};

/// What differs between the configuration in use and the file `ApplyInstanceChange` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceChangeKind {
    /// Nothing: the file is the configuration in use.
    Unchanged,
    /// One instance the configuration in use has not.
    Add,
    /// One instance of the configuration in use the file has not.
    Remove,
    /// One instance's entry, or its row of `policy.facts.instances`, differs.
    Change,
    /// Workflow #501 E1 (`runtime-client` 38): no instance's part differs, and the two files are
    /// equal but for the top-level section `external_runners`.
    ExternalRunners,
}

/// Workflow #513 B1-4 (`contracts/runtime-interface.md`, "A change of an entry"): how a running
/// Runtime takes one changed member of an instance's `instances[]` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceMemberChange {
    /// In place, whatever the instance does: read at the next decision that needs it.
    InPlace,
    /// Only while the instance is quiet: paused at `released`, with nothing of it running, holding
    /// its device or waiting for it.
    Quiet,
}

/// The members of an entry a running Runtime takes in place.
const IN_PLACE_MEMBERS: [&str; 11] = [
    "display_layout",
    "display_safe_area",
    "execution",
    "idle",
    "recovery_ladder_profile",
    "resource_package",
    "scheduling",
    "start_emulator",
    "start_paused",
    "stuck_recovery",
    "stuck_recovery_cooldown_secs",
];

/// The member of an entry that names its application, which a change takes with the instance's
/// session closed first.
pub const APPLICATION_ID_MEMBER: &str = "application_id";

/// Workflow #513 hot slice 4 (since 0.12.197): the members of an entry that name its touch and its
/// capture backend, which a change takes with the instance's session closed first, as its application:
/// nothing opens the new ones before the instance's next preparation.
pub const BACKEND_MEMBERS: [&str; 2] = ["touch_backend", "capture_backend"];

/// Workflow #513, an emulator renumbered (since 0.12.200): the members of an entry that say which
/// emulator it is and which of its application's clones: a change of any of them has the Runtime
/// register the instance anew, as a start of the file registers it, with its session closed first.
pub const EMULATOR_MEMBERS: [&str; 3] = ["instance_index", "instance_name", "nemu_app_index"];

/// Workflow #513 hot slice 6 (since 0.12.200; `contracts/runtime-interface.md`, "A handset bound
/// anew"): what an answer names as the changed member of a handset whose configuration entry is as it
/// was and whose row of the private binding file alone is not: another phone, one where it had none, or
/// none any more. It is no member of the configuration file, whose sha256 the answer carries as it is.
pub const DEVICE_BINDING_MEMBER: &str = "device_binding";

/// Since 0.12.201: the member of an entry that says it is a phone, and which kind of one.
pub const DEVICE_MEMBER: &str = "device";

/// Since 0.12.201: what of an instance's part of the file only a restart takes though the instance moves
/// between an emulator and a phone.
const RESTART_ONLY_IN_A_SWAP: [&str; 3] = ["instance_id", "device_group", "policy.facts.instances"];

/// The members of an entry a running Runtime takes only while the instance is quiet.
const QUIET_MEMBERS: [&str; 8] = [
    APPLICATION_ID_MEMBER,
    BACKEND_MEMBERS[0],
    BACKEND_MEMBERS[1],
    EMULATOR_MEMBERS[0],
    EMULATOR_MEMBERS[1],
    EMULATOR_MEMBERS[2],
    "recognition_package",
    "startup_package",
];

/// Workflow #513 B1-4: how a running Runtime takes a change of the member `member` of an instance's
/// part of the configuration file; `None` for one only a restart takes: every other member of its
/// entry (its id, its device, its device group, its adb and tool settings among them)
/// and its row of `policy.facts.instances`. Its two backends are taken since 0.12.197
/// ([`BACKEND_MEMBERS`]), and which emulator it is since 0.12.200 ([`EMULATOR_MEMBERS`]).
pub fn instance_member_change(member: &str) -> Option<InstanceMemberChange> {
    if IN_PLACE_MEMBERS.contains(&member) {
        Some(InstanceMemberChange::InPlace)
    } else if QUIET_MEMBERS.contains(&member) {
        Some(InstanceMemberChange::Quiet)
    } else {
        None
    }
}

/// Since 0.12.196 (`contracts/runtime-interface.md`, "A change of an entry"): how a running Runtime
/// takes a change of the member `member` of the entry of a handset the private binding file binds: as
/// [`instance_member_change`] says of any entry, but for its application, which a start checks together
/// with the handset's own members (its launch component, its Android user) and only a restart takes, and
/// for [`EMULATOR_MEMBERS`], which no handset names.
pub fn handset_member_change(member: &str) -> Option<InstanceMemberChange> {
    if member == APPLICATION_ID_MEMBER || EMULATOR_MEMBERS.contains(&member) {
        None
    } else {
        instance_member_change(member)
    }
}

/// Since 0.12.201 (`contracts/runtime-interface.md`, "An emulator and a phone"): how a running Runtime
/// takes a change of the member `member` of the entry of an instance the same file moves from an emulator
/// to a phone or back: it registers the instance anew, so every member of the entry is taken, those
/// [`instance_member_change`] takes in place as ever and every other on the quiet instance. `None` for
/// what stays a restart's: its id, its device group and its row of `policy.facts.instances`.
pub fn swap_member_change(member: &str) -> Option<InstanceMemberChange> {
    if RESTART_ONLY_IN_A_SWAP.contains(&member) {
        None
    } else {
        Some(instance_member_change(member).unwrap_or(InstanceMemberChange::Quiet))
    }
}

/// Workflow #501 E1: the section a change of [`InstanceChangeKind::ExternalRunners`] is of, as the
/// configuration file spells it, and the first part of each member such an answer names.
const EXTERNAL_RUNNERS_MEMBER: &str = "external_runners";

/// `ApplyInstanceChange`'s answer (`RuntimeResult::InstanceChangeApplied`): whether nothing was
/// applied (`dry_run`, as the request asked), the sha256 of the file the Runtime read (the
/// request's `config_sha256`), the kind of the change, and for a change of an instance its alias
/// and instance id; for `change`, the members of the instance's part of the file that differ: each
/// member of its `instances[]` entry by its name, and `policy.facts.instances` when its row there
/// differs, in that order, each name once. Workflow #501 E1: for `external_runners`, no instance,
/// and each runner added, removed or changed as `external_runners.<runner id>`, in identifier
/// order, or `external_runners` alone when no runner differs (the section named, even empty, by
/// one file only). Since 0.12.200 a `change` may name [`DEVICE_BINDING_MEMBER`] alone, the handset
/// bound anew with its file as it was. External runners E4 (`runtime-client` 40): `paused_tasks`, only
/// in the answer of an apply of that kind that asked for them (`with_paused_tasks`) and only when there
/// are any. Since 0.12.200 (`runtime-client` 46): `device`, only in the answer of an apply that asked
/// for it (`with_device`) and whose change registered the instance anew on its device; a handset bound
/// anew names none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceChange {
    pub dry_run: bool,
    pub config_sha256: String,
    pub kind: InstanceChangeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<InstanceId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_members: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paused_tasks: Vec<RunnerPausedTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<Box<InstanceDeviceChange>>,
}

/// Since 0.12.200 (`runtime-client` 46; `contracts/runtime-interface.md`, "A change of an entry", "The
/// emulator"): the device a changed instance was registered on and the one it is registered on now.
/// `same_name` compares names only within one kind of device. Two unnamed emulators match, but an
/// emulator the discovery did not find never matches a phone. The vendor's tool lets a person rename
/// an emulator and give two one name, so `true` is no proof that they are one emulator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDeviceChange {
    pub from: InstanceDeviceView,
    pub to: InstanceDeviceView,
    pub same_name: bool,
}

impl InstanceDeviceChange {
    /// The change from the device `from` to the device `to`.
    pub fn between(from: InstanceDeviceView, to: InstanceDeviceView) -> Self {
        let same_name = from.same_name_as(&to);
        Self {
            from,
            to,
            same_name,
        }
    }

    /// Whether both devices hold together and `same_name` agrees with their kinds and names.
    fn is_well_formed(&self) -> bool {
        self.from.is_well_formed()
            && self.to.is_well_formed()
            && self.same_name == self.from.same_name_as(&self.to)
    }
}

/// One device of an [`InstanceDeviceChange`], as the Runtime registered the instance on it: its kind; a
/// handset's `system`; the `instance_index` and the `instance_name` the vendor's discovery gave an
/// emulator an entry binds by one of them (absent for one the entry gives the address of); and whether it
/// ran when the Runtime last read it (`running`, absent when nothing read it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceDeviceView {
    pub kind: InstanceDeviceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<DeviceSystem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_index: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<bool>,
}

impl InstanceDeviceView {
    fn same_name_as(&self, other: &Self) -> bool {
        self.kind == other.kind && self.instance_name == other.instance_name
    }

    /// Whether the members are those of the kind: a handset has a system, and neither an index nor a
    /// name; an emulator has no system, and both an index and a name or neither.
    fn is_well_formed(&self) -> bool {
        match self.kind {
            InstanceDeviceKind::Handset => {
                self.system.is_some()
                    && self.instance_index.is_none()
                    && self.instance_name.is_none()
            }
            InstanceDeviceKind::Emulator => {
                self.system.is_none()
                    && self.instance_index.is_some() == self.instance_name.is_some()
            }
        }
    }
}

/// External runners E4 (`contracts/policy-suspension.md`, "A pair whose runs keep failing", *Released
/// by its external runner*): a task its own rule holds paused on an application since a run that ended
/// because `external_runner` was not registered, or a file of it was not the registered one, named
/// once an apply registered that runner, new or with another entry. The apply lifts no pause: a changed
/// package does, or a person (`LiftTaskPause`, which takes the same task and application). External
/// runners R2: `external_runner` is the kind the task's package names, and the runner registered is the
/// one of that kind attached to this application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerPausedTask {
    pub instance_alias: String,
    pub task_id: String,
    pub external_runner: String,
}

impl InstanceChange {
    /// Whether the answer holds together: `unchanged` names no instance and no member; `add` and
    /// `remove` name the instance (its alias and id) and no member; `change` names the instance
    /// and at least one member, each once; Workflow #501 E1: `external_runners` names no instance
    /// and at least one member, each once and each of that section; External runners E4: only an
    /// apply of that kind names paused tasks; since 0.12.200 only an apply of a `change` names a device,
    /// whose two sides hold together.
    pub fn is_well_formed(&self) -> bool {
        if !self.paused_tasks.is_empty()
            && (self.dry_run || self.kind != InstanceChangeKind::ExternalRunners)
        {
            return false;
        }
        if let Some(device) = &self.device
            && (self.dry_run || self.kind != InstanceChangeKind::Change || !device.is_well_formed())
        {
            return false;
        }
        let names_instance = self.instance_alias.is_some() && self.instance_id.is_some();
        let members_unique = self
            .changed_members
            .iter()
            .enumerate()
            .all(|(at, member)| !self.changed_members[..at].contains(member));
        match self.kind {
            InstanceChangeKind::Unchanged => {
                self.instance_alias.is_none()
                    && self.instance_id.is_none()
                    && self.changed_members.is_empty()
            }
            InstanceChangeKind::Add | InstanceChangeKind::Remove => {
                names_instance && self.changed_members.is_empty()
            }
            InstanceChangeKind::Change => {
                names_instance && !self.changed_members.is_empty() && members_unique
            }
            InstanceChangeKind::ExternalRunners => {
                self.instance_alias.is_none()
                    && self.instance_id.is_none()
                    && !self.changed_members.is_empty()
                    && members_unique
                    && self
                        .changed_members
                        .iter()
                        .all(|member| of_external_runners(member))
            }
        }
    }

    /// Workflow #513 B1-4: whether a Runtime applies the change only while its instance is quiet: a
    /// `change` that names a member taken so ([`InstanceMemberChange::Quiet`]). A caller holds the
    /// instance before it asks the apply; an apply on one that is not quiet is refused
    /// `instance_not_quiet`.
    pub fn needs_quiet(&self) -> bool {
        self.kind == InstanceChangeKind::Change
            && self
                .changed_members
                .iter()
                .any(|member| instance_member_change(member) == Some(InstanceMemberChange::Quiet))
    }
}

/// Workflow #501 E1: whether `member` names the section `external_runners` or one runner of it.
fn of_external_runners(member: &str) -> bool {
    member
        .strip_prefix(EXTERNAL_RUNNERS_MEMBER)
        .is_some_and(|rest| {
            rest.is_empty() || rest.strip_prefix('.').is_some_and(|id| !id.is_empty())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RuntimeOperation;

    // External runners E4 (`runtime-client` 40). Without `with_paused_tasks` the request and the
    // answer are the bytes of revision 39, and one that writes `false` reads back as one without it.
    // Asked, the request carries `true` and the answer each task still paused, and both read back as
    // they were. A dry run, and a change of another kind, that names a paused task does not hold
    // together.
    #[test]
    fn external_e4_c1_a_change_applied_without_asking_for_paused_tasks_is_the_one_before() {
        let request = |with_paused_tasks: bool| RuntimeOperation::ApplyInstanceChange {
            config_sha256: "sha256:00".to_owned(),
            part: None,
            dry_run: false,
            with_paused_tasks,
            with_device: false,
            expected_binding: None,
            expected_group_binding: None,
        };
        let text = |request: &RuntimeOperation| serde_json::to_string(request).expect("a request");
        let before =
            r#"{"operation":"apply_instance_change","config_sha256":"sha256:00","dry_run":false}"#;
        assert_eq!(text(&request(false)), before);
        let spelled = before.replace('}', r#","with_paused_tasks":false}"#);
        let asked = before.replace('}', r#","with_paused_tasks":true}"#);
        assert_eq!(text(&request(true)), asked);
        for (written, asks) in [
            (before, false),
            (spelled.as_str(), false),
            (asked.as_str(), true),
        ] {
            let read: RuntimeOperation = serde_json::from_str(written).expect("it reads back");
            assert!(read == request(asks), "{written}");
        }

        let mut change = InstanceChange {
            dry_run: false,
            config_sha256: "sha256:00".to_owned(),
            kind: InstanceChangeKind::ExternalRunners,
            instance_alias: None,
            instance_id: None,
            changed_members: vec!["external_runners.neutral_one".to_owned()],
            paused_tasks: Vec::new(),
            device: None,
        };
        let unasked = concat!(
            r#"{"dry_run":false,"config_sha256":"sha256:00","kind":"external_runners","#,
            r#""changed_members":["external_runners.neutral_one"]}"#
        );
        assert_eq!(serde_json::to_string(&change).expect("an answer"), unasked);
        assert!(change.is_well_formed());

        change.paused_tasks.push(RunnerPausedTask {
            instance_alias: "node.a".to_owned(),
            task_id: "neutral.task".to_owned(),
            external_runner: "neutral_one".to_owned(),
        });
        assert!(change.is_well_formed());
        let named = concat!(
            r#","paused_tasks":[{"instance_alias":"node.a","task_id":"neutral.task","#,
            r#""external_runner":"neutral_one"}]}"#
        );
        let answered = serde_json::to_string(&change).expect("an answer");
        assert_eq!(answered, unasked.replace('}', named));
        assert_eq!(
            serde_json::from_str::<InstanceChange>(&answered).expect("it reads back"),
            change
        );
        let judged = InstanceChange {
            dry_run: true,
            ..change.clone()
        };
        assert!(!judged.is_well_formed());
        let added = InstanceChange {
            kind: InstanceChangeKind::Unchanged,
            changed_members: Vec::new(),
            ..change
        };
        assert!(!added.is_well_formed());
    }
}
