// SPDX-License-Identifier: AGPL-3.0-only

//! Revision 51: conditions for the existing ApplyInstanceChange instruction to change only
//! one ungrouped handset's binding. The files, device and registration are checked by the host.

use super::{
    DEVICE_BINDING_MEMBER, InstanceChangeKind, RuntimeHandsetBinding, RuntimeOperation,
    RuntimeReceipt, RuntimeReceiptState, RuntimeResult, validate_instance_alias,
    validate_sha256_hex,
};
use crate::codes::ReceiptCode;
use crate::{MAX_HANDSET_ALIAS_BYTES, OwnerEpoch, device_key_valid};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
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
pub struct HandsetBindingExpectation {
    pub owner_epoch: OwnerEpoch,
    pub selection_observed_at_unix_ms: u64,
    pub config_version: u64,
    /// Required, null exactly when the overrides record is absent.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub overrides_observed_at_unix_ms: Option<u64>,
    pub registry_sha256: String,
    pub source: RuntimeHandsetBinding,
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

impl fmt::Debug for HandsetBindingExpectation {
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

impl HandsetBindingExpectation {
    /// Shape only. Both preflight and apply check the real versions and the target again.
    pub fn is_well_formed(&self, dry_run: bool) -> bool {
        let old = self.source.device_key.as_deref();
        let new = self.target.device_key();
        self.selection_observed_at_unix_ms != 0
            && self.overrides_observed_at_unix_ms != Some(0)
            && self.config_version <= i64::MAX as u64
            && self.source.device_group.is_none()
            && self.source.instance_alias.len() <= MAX_HANDSET_ALIAS_BYTES
            && validate_instance_alias(&self.source.instance_alias).is_ok()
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
        let RuntimeOperation::ApplyInstanceChange {
            config_sha256,
            dry_run,
            expected_binding: Some(expected),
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
