// SPDX-License-Identifier: AGPL-3.0-only

//! The comparison and the installer's conditioned single-handset change use the same
//! observation. A ticket carries no authority, only evidence to compare under the writer.

use super::*;
use actingcommand_contract::FactScalar;

/// The facts the installer may compare, including the interval after its swap but before
/// the Runtime has applied the file. No device discovery is needed for this read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindingSnapshot {
    pub owner_epoch: OwnerEpoch,
    pub config_sha256: String,
    pub selection_sha256: String,
    pub selection_observed_at_unix_ms: u64,
    pub config_version: u64,
    pub overrides_observed_at_unix_ms: Option<u64>,
    pub registry: Vec<RuntimeHandsetBinding>,
    pub file: HandsetBindingFile,
    pub matched: bool,
}

/// Only the staged sibling, never a live change. Both the part and expectation are absent
/// if the user chose the exact phone already bound.
#[derive(Debug)]
pub struct PreparedBinding {
    pub staged: StagedBindings,
    pub expected: Option<HandsetBindingExpectation>,
    pub config_sha256: String,
}

fn refused(reason: InstallRefusal) -> Outcome {
    Outcome::new(ActingctlCode::InstallCommandRefused)
        .operation(InstallLocation::InstanceBinding)
        .install_refusal(reason)
}

fn changed() -> Outcome {
    refused(InstallRefusal::BindingTicketChanged)
}

pub(super) fn unconfirmed(why: BindingProblem) -> Outcome {
    match why {
        BindingProblem::Registered(code) => changed().caused_by(Outcome::new(code)),
        _ => changed(),
    }
}

fn digest<T: serde::Serialize>(value: &T) -> Result<String, BindingProblem> {
    serde_json::to_vec(value)
        .map(|bytes| binding_digest(&bytes))
        .map_err(|_| BindingProblem::EvidenceUnavailable)
}

pub(super) fn complete_selection(
    selected: &RuntimeFactRecord,
    overrides: Option<&RuntimeFactRecord>,
    version: u64,
) -> bool {
    let live = |record: &RuntimeFactRecord| {
        record.scope == RuntimeFactScope::Runtime
            && record.observed_at_unix_ms != 0
            && record.source == actingcommand_contract::OriginModule::Runtime
            && record.ttl_ms.is_none()
    };
    let FactValue::RecordList(rows) = &selected.value else {
        return false;
    };
    let [row] = rows.as_slice() else {
        return false;
    };
    let digest_field = |name: &str| {
        matches!(row.get(name), Some(FactScalar::String(value))
        if value.strip_prefix("sha256:").is_some_and(hex_digest))
    };
    live(selected)
        && version <= i64::MAX as u64
        && digest_field("config_sha256")
        && digest_field("defaults_sha256")
        && row.get("config_generation").is_none_or(
            |number| matches!(number, FactScalar::String(text) if text.parse::<u64>().is_ok()),
        )
        && overrides
            .is_none_or(|record| live(record) && matches!(&record.value, FactValue::RecordList(_)))
}

fn hex_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn ticket_parts(ticket: &str) -> Option<(&str, &str)> {
    let (baseline, usb) = ticket.strip_prefix("b1:")?.split_once(':')?;
    (hex_digest(baseline) && hex_digest(usb)).then_some((baseline, usb))
}

/// Syntax only. Confirm the actual contents with `prepare_binding`.
pub fn binding_ticket_valid(ticket: &str) -> bool {
    ticket_parts(ticket).is_some()
}

impl BindingProof {
    fn snapshot(&self) -> Result<BindingSnapshot, BindingProblem> {
        let matched = match self.view["state"].as_str() {
            Some("matched") => true,
            Some("different") => false,
            _ => return Err(BindingProblem::EvidenceUnavailable),
        };
        Ok(BindingSnapshot {
            owner_epoch: self.status.owner_epoch(),
            config_sha256: self.hash.clone(),
            selection_sha256: digest(&self.selection.record.value)?,
            selection_observed_at_unix_ms: self.selection.record.observed_at_unix_ms,
            config_version: self.selection.version,
            overrides_observed_at_unix_ms: self
                .selection
                .overrides
                .as_ref()
                .map(|record| record.observed_at_unix_ms),
            registry: self
                .status
                .handset_bindings()
                .ok_or(BindingProblem::MissingHandsetBindings)?
                .to_vec(),
            file: file_version(self.file.as_deref()),
            matched,
        })
    }

    /// Keep all versions as typed integers. Neither a status sample time nor a USB handle
    /// participates: they can change between two reads of the same state.
    fn baseline(
        &self,
        root: &Path,
        state: &Path,
        snapshot: &BindingSnapshot,
    ) -> Result<String, BindingProblem> {
        if !snapshot.matched {
            return Err(BindingProblem::BindingInputsChanged);
        }
        let state = fs::canonicalize(state).map_err(|_| {
            BindingProblem::Registered(ActingctlCode::InstallStateRootUnresolved.code())
        })?;
        // A first binding may create the folder. Its projected place must then resolve
        // to the very same directory, not a newly redirected parent of an equal file.
        let folder = private_folder(&state);
        let directory = match fs::symlink_metadata(&folder) {
            Ok(_) => {
                fs::canonicalize(&folder).map_err(|_| BindingProblem::BindingFileUnreadable)?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && self.file.is_none() => {
                folder
            }
            Err(_) => return Err(BindingProblem::BindingFileUnreadable),
        };
        if directory.parent() != Some(state.as_path()) {
            return Err(BindingProblem::BindingInputsChanged);
        }
        digest(&(
            "actingcommand.binding-ticket.v1",
            fs::canonicalize(root).map_err(|_| {
                BindingProblem::Registered(RuntimeContractCode::InstallRootUnavailable.code())
            })?,
            state,
            directory,
            &self.manifest,
            snapshot.owner_epoch,
            &self.selection.record,
            self.selection.version,
            &self.selection.overrides,
            &snapshot.file,
            handset_registry_sha256(&snapshot.registry),
        ))
    }
}

/// Android must have answered device; iOS rows have already passed the same-salt check.
/// Keep occupancy in the baseline, so the already-bound phone is also a possible no-op.
fn ready(devices: &[Value]) -> Result<BTreeSet<(&str, &str)>, BindingProblem> {
    let mut keys = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for row in devices.iter().filter(|row| row["transport"] == USB) {
        let system = match row.get(SYSTEM_MEMBER) {
            Some(value) if value == DeviceSystem::Ios.as_str() => DeviceSystem::Ios,
            None if row["state"] == STATE_DEVICE => DeviceSystem::Android,
            None => continue,
            _ => return Err(BindingProblem::BindingSystemMismatch),
        };
        let key = row[DEVICE_KEY_MEMBER]
            .as_str()
            .filter(|key| device_key_valid(key))
            .ok_or(BindingProblem::DeviceKeyInvalid)?;
        if !seen.insert(key) {
            return Err(BindingProblem::AmbiguousUsbDevice);
        }
        keys.insert((system.as_str(), key));
    }
    Ok(keys)
}

fn choices(baseline: &str, keys: &BTreeSet<(&str, &str)>) -> Result<String, BindingProblem> {
    digest(&("actingcommand.binding-usb.v1", baseline, keys))
}

pub(super) fn ticket(
    root: &Path,
    state: &Path,
    proof: &BindingProof,
    devices: &[Value],
) -> Result<String, BindingProblem> {
    let baseline = proof.baseline(root, state, &proof.snapshot()?)?;
    let usb = choices(&baseline, &ready(devices)?)?;
    Ok(format!("b1:{baseline}:{usb}"))
}

fn read(
    root: &Path,
    state: &Path,
    client: &RuntimeClient,
    enumerate: bool,
) -> Result<BindingRead, Outcome> {
    let installed = crate::locate::program_root()?;
    let enumeration = enumerate.then_some(Enumeration {
        run: &run_adb,
        acib: &run_acib,
    });
    read_bindings(
        &installed,
        root,
        state,
        Connection::Kept(client),
        enumeration,
        ReadFor::Change,
    )
}

pub fn binding_snapshot(
    root: &Path,
    state_root: &Path,
    client: &RuntimeClient,
) -> Result<BindingSnapshot, Outcome> {
    read(root, state_root, client, false)?
        .proof
        .and_then(|proof| proof.snapshot())
        .map_err(unconfirmed)
}

/// The installer's explicit prepare. It owns the installation lock before acquiring `writer`.
/// A bind enumerates once, an unbind not at all. The caller keeps both locks through settlement.
pub fn prepare_binding(
    writer: &BindingWriter,
    root: &Path,
    client: &RuntimeClient,
    alias: &str,
    ticket: &str,
    target: &HandsetBindingTarget,
    ms: u64,
) -> Result<PreparedBinding, Outcome> {
    writer.check()?;
    if !binding_ticket_valid(ticket) {
        return Err(changed());
    }
    let read = read(
        root,
        &writer.state_root,
        client,
        target.device_key().is_some(),
    )?;
    prepare(writer, root, read, alias, ticket, target, ms)
}

pub(super) fn prepare(
    writer: &BindingWriter,
    root: &Path,
    read: BindingRead,
    alias: &str,
    ticket: &str,
    target: &HandsetBindingTarget,
    ms: u64,
) -> Result<PreparedBinding, Outcome> {
    let state = &writer.state_root;
    let (expected_base, expected_usb) = ticket_parts(ticket).ok_or_else(changed)?;
    let proof = read.proof.map_err(unconfirmed)?;
    let snapshot = proof.snapshot().map_err(unconfirmed)?;
    let actual = proof
        .baseline(root, state, &snapshot)
        .map_err(unconfirmed)?;
    if expected_base != actual {
        return Err(changed());
    }
    let source = snapshot
        .registry
        .iter()
        .find(|entry| entry.instance_alias == alias && entry.device_group.is_none())
        .ok_or_else(|| refused(InstallRefusal::BindingSourceInvalid))?;
    let invalid = || refused(InstallRefusal::BindingTargetInvalid);
    let new = match target {
        HandsetBindingTarget::Unbind => {
            if source.device_key.is_none() {
                return Err(refused(InstallRefusal::BindingSourceInvalid));
            }
            None
        }
        HandsetBindingTarget::Bind { device_key } => {
            let keys = ready(&read.discovery.devices).map_err(unconfirmed)?;
            if choices(&actual, &keys).map_err(unconfirmed)? != expected_usb {
                return Err(changed());
            }
            if !keys.contains(&(source.system.as_str(), device_key.as_str()))
                || snapshot.registry.iter().any(|other| {
                    other.instance_alias != alias && other.device_key.as_ref() == Some(device_key)
                })
            {
                return Err(invalid());
            }
            Some(match source.system {
                DeviceSystem::Ios => DeviceBinding::ios(alias, device_key, ms, DeviceBoundVia::Cli),
                DeviceSystem::Android => {
                    let mut selected = None;
                    for row in &read.discovery.android {
                        if row.transport() == USB
                            && read.keyer.device_key(&row.serial)? == *device_key
                        {
                            bindable(row, USB, alias)?;
                            if selected.replace(row).is_some() {
                                return Err(invalid());
                            }
                        }
                    }
                    DeviceBinding::new(
                        alias,
                        &selected.ok_or_else(invalid)?.serial,
                        ms,
                        DeviceBoundVia::Cli,
                    )
                }
            })
        }
    };
    writer.check()?;
    if binding_image(state)? != proof.file {
        return Err(changed());
    }
    let read_sha256 = proof.file.as_deref().map(binding_digest);
    let unchanged = StagedBindings::unchanged(state, read_sha256.clone());
    if target.device_key() == source.device_key.as_deref() {
        return Ok(PreparedBinding {
            staged: unchanged,
            expected: None,
            config_sha256: snapshot.config_sha256,
        });
    }

    // Keep every unrelated row, in place, including its original time and channel.
    let mut rows: Vec<_> = read.bindings.iter().cloned().collect();
    match (rows.iter().position(|row| row.alias == alias), new) {
        (Some(index), Some(row)) => rows[index] = row,
        (None, Some(row)) => rows.push(row),
        (Some(index), None) => {
            rows.remove(index);
        }
        (None, None) => return Err(changed()),
    }
    let bytes = writer.candidate(rows)?;
    let mut expected = HandsetBindingExpectation {
        owner_epoch: snapshot.owner_epoch,
        selection_observed_at_unix_ms: snapshot.selection_observed_at_unix_ms,
        config_version: snapshot.config_version,
        overrides_observed_at_unix_ms: snapshot.overrides_observed_at_unix_ms,
        registry_sha256: handset_registry_sha256(&snapshot.registry),
        source: source.clone(),
        target: target.clone(),
        previous_file: snapshot.file,
        candidate_sha256: binding_digest(&bytes),
        stage_ms: Some(ms),
    };
    if !expected.is_well_formed(true) {
        return Err(invalid());
    }
    let (staged, stage_ms) = stage_bytes(state, &bytes, ms, read_sha256)?;
    expected.stage_ms = Some(stage_ms);
    Ok(PreparedBinding {
        staged,
        expected: Some(expected),
        config_sha256: snapshot.config_sha256,
    })
}
