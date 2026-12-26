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
//! each member of a changed entry ([`instance_member_change`]), the one list the Runtime, the
//! daemon's reader of the file and the Lab read.

use crate::InstanceId;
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

/// The members of an entry a running Runtime takes only while the instance is quiet.
const QUIET_MEMBERS: [&str; 3] = [
    APPLICATION_ID_MEMBER,
    "recognition_package",
    "startup_package",
];

/// Workflow #513 B1-4: how a running Runtime takes a change of the member `member` of an instance's
/// part of the configuration file; `None` for one only a restart takes: every other member of its
/// entry (its id, its device and its emulator, its device group, its two backends, its adb and tool
/// settings among them) and its row of `policy.facts.instances`.
pub fn instance_member_change(member: &str) -> Option<InstanceMemberChange> {
    if IN_PLACE_MEMBERS.contains(&member) {
        Some(InstanceMemberChange::InPlace)
    } else if QUIET_MEMBERS.contains(&member) {
        Some(InstanceMemberChange::Quiet)
    } else {
        None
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
/// one file only).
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
}

impl InstanceChange {
    /// Whether the answer holds together: `unchanged` names no instance and no member; `add` and
    /// `remove` name the instance (its alias and id) and no member; `change` names the instance
    /// and at least one member, each once; Workflow #501 E1: `external_runners` names no instance
    /// and at least one member, each once and each of that section.
    pub fn is_well_formed(&self) -> bool {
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
