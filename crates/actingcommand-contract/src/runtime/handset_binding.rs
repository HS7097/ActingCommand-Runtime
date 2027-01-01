// SPDX-License-Identifier: AGPL-3.0-only

//! ApplyInstanceChange may change the binding of one ungrouped handset (revision 51) or
//! one complete, named handset group (52). The host checks the files, device and registry.

use super::{
    DEVICE_BINDING_MEMBER, InstanceChangeKind, RuntimeHandsetBinding, RuntimeOperation,
    RuntimeReceipt, RuntimeReceiptState, RuntimeResult, validate_instance_alias,
    validate_sha256_hex,
};
use crate::codes::ReceiptCode;
use crate::{InstanceId, MAX_HANDSET_ALIAS_BYTES, OwnerEpoch, device_key_valid};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;

/// The binding file at confirmation. A missing file differs from a present but empty one.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HandsetBindingFile {
    Absent,
    Present { sha256: String },
}

/// The explicit destination on the same device system.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HandsetBindingTarget {
    Bind { device_key: String },
    Unbind,
}

// Decode the empty alternatives as closed objects too. Internally tagged unit variants can
// otherwise discard a key sent with an unbind or a digest sent with an absence.
impl<'de> Deserialize<'de> for HandsetBindingFile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum File {
            Absent {},
            Present { sha256: String },
        }
        Ok(match File::deserialize(deserializer)? {
            File::Absent {} => Self::Absent,
            File::Present { sha256 } => Self::Present { sha256 },
        })
    }
}

impl<'de> Deserialize<'de> for HandsetBindingTarget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Target {
            Bind { device_key: String },
            Unbind {},
        }
        Ok(match Target::deserialize(deserializer)? {
            Target::Bind { device_key } => Self::Bind { device_key },
            Target::Unbind {} => Self::Unbind,
        })
    }
}

impl fmt::Debug for HandsetBindingFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Absent => "Absent",
            Self::Present { .. } => "Present(<digest>)",
        })
    }
}

impl fmt::Debug for HandsetBindingTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Bind { .. } => "Bind(<key>)",
            Self::Unbind => "Unbind",
        })
    }
}

impl HandsetBindingTarget {
    pub fn device_key(&self) -> Option<&str> {
        match self {
            Self::Bind { device_key } => Some(device_key),
            Self::Unbind => None,
        }
    }
}

/// The outer request identifies the unchanged configuration. The private file and registry
/// digests are 64 lowercase hex digits; device keys retain their sha256: prefix.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandsetBindingExpectation<S = RuntimeHandsetBinding> {
    pub owner_epoch: OwnerEpoch,
    pub selection_observed_at_unix_ms: u64,
    pub config_version: u64,
    /// Required, null exactly when the overrides record is absent.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub overrides_observed_at_unix_ms: Option<u64>,
    pub registry_sha256: String,
    pub source: S,
    pub target: HandsetBindingTarget,
    pub previous_file: HandsetBindingFile,
    pub candidate_sha256: String,
    /// Only a dry run names a staged binding file, by its numeric suffix.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_member"
    )]
    pub stage_ms: Option<u64>,
}

impl<S> fmt::Debug for HandsetBindingExpectation<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HandsetBindingExpectation(<redacted>)")
    }
}

/// Omission is the earlier protocol. Explicit null must never select the unguarded operation.
pub(super) fn present_member<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

impl<S> HandsetBindingExpectation<S> {
    fn valid_change(&self, dry_run: bool, old: Option<&str>) -> bool {
        let new = self.target.device_key();
        self.selection_observed_at_unix_ms != 0
            && self.overrides_observed_at_unix_ms != Some(0)
            && self.config_version <= i64::MAX as u64
            && old.is_none_or(device_key_valid)
            && new.is_none_or(device_key_valid)
            && old != new
            && self.stage_ms.is_some() == dry_run
            && self.stage_ms != Some(0)
            && validate_sha256_hex(&self.registry_sha256).is_ok()
            && validate_sha256_hex(&self.candidate_sha256).is_ok()
            && match &self.previous_file {
                HandsetBindingFile::Absent => old.is_none(),
                HandsetBindingFile::Present { sha256 } => {
                    validate_sha256_hex(sha256).is_ok() && *sha256 != self.candidate_sha256
                }
            }
    }
}

impl HandsetBindingExpectation {
    /// Shape only. Both preflight and apply check the real versions and the target again.
    pub fn is_well_formed(&self, dry_run: bool) -> bool {
        self.source.device_group.is_none()
            && self.source.instance_alias.len() <= MAX_HANDSET_ALIAS_BYTES
            && validate_instance_alias(&self.source.instance_alias).is_ok()
            && self.valid_change(dry_run, self.source.device_key.as_deref())
    }
}

/// The group request shares the file, owner and selection conditions, never the single
/// handset's authority. Its source is the entire group, including a named group of one.
pub type HandsetGroupBindingExpectation = HandsetBindingExpectation<HandsetGroupSource>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandsetGroupSource {
    pub device_group: String,
    pub members: Vec<RuntimeHandsetBinding>,
}

/// Public identity only. Neither the reply nor the journal needs either phone's key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandsetGroupMember {
    pub instance_alias: String,
    pub instance_id: InstanceId,
}

pub(super) fn valid_group_identities<'a>(
    group: &str,
    members: impl Iterator<Item = (&'a str, InstanceId)>,
) -> bool {
    if group.len() > 64 || validate_instance_alias(group).is_err() {
        return false;
    }
    let mut ids = BTreeSet::new();
    let mut previous = None;
    for (alias, id) in members {
        if alias.len() > MAX_HANDSET_ALIAS_BYTES
            || validate_instance_alias(alias).is_err()
            || previous.is_some_and(|last| last >= alias)
            || !ids.insert(id)
        {
            return false;
        }
        previous = Some(alias);
    }
    previous.is_some()
}

impl HandsetGroupSource {
    /// The scheduling key links the command records. It does not select the other members.
    pub fn anchor(&self) -> Option<InstanceId> {
        self.members.iter().map(|row| row.instance_id).min()
    }

    pub fn identities(&self) -> Vec<HandsetGroupMember> {
        self.members
            .iter()
            .map(|row| HandsetGroupMember {
                instance_alias: row.instance_alias.clone(),
                instance_id: row.instance_id,
            })
            .collect()
    }

    pub fn is_well_formed(&self) -> bool {
        let Some(first) = self.members.first() else {
            return false;
        };
        first.device_key.as_deref().is_some_and(device_key_valid)
            && valid_group_identities(
                &self.device_group,
                self.members
                    .iter()
                    .map(|row| (row.instance_alias.as_str(), row.instance_id)),
            )
            && self.members.iter().all(|row| {
                row.device_group.as_ref() == Some(&self.device_group)
                    && row.system == first.system
                    && row.device_key == first.device_key
            })
    }
}

impl HandsetBindingExpectation<HandsetGroupSource> {
    pub fn is_well_formed(&self, dry_run: bool) -> bool {
        let old = self
            .source
            .members
            .first()
            .and_then(|row| row.device_key.as_deref());
        self.source.is_well_formed()
            && self.target.device_key().is_some()
            && self.valid_change(dry_run, old)
    }

    /// Compare with the complete validated registry from the same sample. A matching global
    /// digest does not make a caller's subset of a group a complete confirmation.
    pub fn matches_registry(&self, rows: &[RuntimeHandsetBinding]) -> bool {
        self.is_well_formed(self.stage_ms.is_some())
            && handset_registry_sha256(rows) == self.registry_sha256
            && rows
                .iter()
                .filter(|row| row.device_group.as_ref() == Some(&self.source.device_group))
                .eq(self.source.members.iter())
            && !rows
                .iter()
                .any(|row| row.device_key.as_deref() == self.target.device_key())
    }

    /// Only after the host has verified every actual replacement, in preview or after apply.
    pub fn applied(&self, config_sha256: &str) -> RuntimeResult {
        RuntimeResult::HandsetGroupBindingApplied {
            dry_run: self.stage_ms.is_some(),
            config_sha256: config_sha256.to_owned(),
            device_group: self.source.device_group.clone(),
            members: self.source.identities(),
            candidate_sha256: self.candidate_sha256.clone(),
        }
    }
}

/// All five fields of every handset, including unbound ones, in instance alias order. Only
/// typed registry rows enter the digest, never raw device identifiers.
pub fn handset_registry_sha256(rows: &[RuntimeHandsetBinding]) -> String {
    let mut ordered: Vec<_> = rows.iter().collect();
    ordered.sort_unstable_by(|a, b| a.instance_alias.cmp(&b.instance_alias));
    let mut hash = Sha256::new();
    hash.update(b"actingcommand.handset-registry.v1\n");
    serde_json::to_writer(&mut hash, &ordered).expect("typed rows into an in-memory digest");
    format!("{:x}", hash.finalize())
}

impl RuntimeReceipt {
    /// For a guarded apply even a well-formed change of another instance or member is the
    /// wrong answer. A dry run cannot have a terminal event; a live success must have one.
    pub fn matches_handset_binding_change(&self, operation: &RuntimeOperation) -> bool {
        if let RuntimeOperation::ApplyInstanceChange {
            config_sha256,
            dry_run,
            expected_binding,
            expected_group_binding: Some(expected),
            ..
        } = operation
        {
            let Some(RuntimeResult::HandsetGroupBindingApplied {
                dry_run: preview,
                config_sha256: config,
                device_group,
                members,
                candidate_sha256,
            }) = self.result()
            else {
                return false;
            };
            return expected_binding.is_none()
                && self.state() == RuntimeReceiptState::Completed
                && self.terminal().is_some() != *dry_run
                && self.outcome().is(ReceiptCode::ApplyInstanceChangeCompleted)
                && preview == dry_run
                && config == config_sha256
                && *device_group == expected.source.device_group
                && *candidate_sha256 == expected.candidate_sha256
                && members
                    .iter()
                    .map(|row| (&row.instance_alias, row.instance_id))
                    .eq(expected
                        .source
                        .members
                        .iter()
                        .map(|row| (&row.instance_alias, row.instance_id)));
        }
        if matches!(
            self.result(),
            Some(RuntimeResult::HandsetGroupBindingApplied { .. })
        ) {
            return false;
        }
        let RuntimeOperation::ApplyInstanceChange {
            config_sha256,
            dry_run,
            expected_binding: Some(expected),
            expected_group_binding: None,
            ..
        } = operation
        else {
            return true;
        };
        let Some(RuntimeResult::InstanceChangeApplied { change }) = self.result() else {
            return false;
        };
        self.state() == RuntimeReceiptState::Completed
            && self.terminal().is_some() != *dry_run
            && self.outcome().is(ReceiptCode::ApplyInstanceChangeCompleted)
            && change.dry_run == *dry_run
            && change.config_sha256 == *config_sha256
            && change.kind == InstanceChangeKind::Change
            && change.instance_alias.as_deref() == Some(expected.source.instance_alias.as_str())
            && change.instance_id == Some(expected.source.instance_id)
            && change.changed_members == [DEVICE_BINDING_MEMBER]
            && change.device.is_none()
            && change.paused_tasks.is_empty()
    }
}
