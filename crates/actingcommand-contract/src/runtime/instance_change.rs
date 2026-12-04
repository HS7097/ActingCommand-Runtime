// SPDX-License-Identifier: AGPL-3.0-only

//! A change of one instance's configuration entry while the Runtime runs (Workflow #513 B1-1a, the
//! coordinator's shape; `runtime-client` revision 20; `contracts/runtime-interface.md`, "Changing
//! one instance while the Runtime runs"): what `ApplyInstanceChange` answers. The Runtime reads
//! the file the request names as its start reads its configuration and compares it with the
//! configuration in use; the answer is the one instance whose part of the file differs, and how.
//! The shape holds every kind of change (an instance added, removed or changed); which kinds a
//! Runtime applies, and whether it applies any, is the Runtime's.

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
}

/// `ApplyInstanceChange`'s answer (`RuntimeResult::InstanceChangeApplied`): whether nothing was
/// applied (`dry_run`, as the request asked), the sha256 of the file the Runtime read (the
/// request's `config_sha256`), the kind of the change, and for a change of an instance its alias
/// and instance id; for `change`, the members of the instance's part of the file that differ: each
/// member of its `instances[]` entry by its name, and `policy.facts.instances` when its row there
/// differs, in that order, each name once.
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
    /// and at least one member, each once.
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
        }
    }
}
