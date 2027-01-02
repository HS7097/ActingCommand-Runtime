// SPDX-License-Identifier: AGPL-3.0-only

//! A guarded change of one handset's private binding, with the configuration left in
//! place. One private swap is followed by either apply_binding (an ungrouped
//! instance) or apply_group_binding (every member of one named group).
//! Neither may be treated as an ordinary instance edit: the configuration hash is the
//! same on both sides. Only the original prepared request can be sent. Recovery looks
//! up its terminal and checks what the Runtime is actually using.
//!
//! While the owner the request went to answers, only its terminal settles the operation. Once that
//! owner is gone nothing can take the request any more ([`SettledBy`]): a later owner's
//! registration and the file must both be the version before or both the candidate. With no Runtime
//! the change of a recorded success stays, and so does one another Runtime ran on since; any other goes
//! back to the file from before. A file that is neither version is another change's: it stays, and the
//! operation ends superseded.

use super::host::Host;
use super::journal::{self, Journal, Opening, Operation, Previous, StepKind, StepState};
use super::lock::WriterLock;
use super::plan::{self, Loaded};
use super::runtime::{BindingDelivery, BindingSession, epoch_text};
use super::state::{self, CurrentState, OperationKind, Paths};
use super::update::SwapIntent;
use super::{Answer, Face, config_swap, files, instance_add, instance_change, launch};
use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem, InstallLocation, InstallRefusal};
use crate::watchdog::observe::Starts;
use actingcommand_contract::outcome::{CauseRelation, Detail, IoOp, Outcome, OutcomeEnvelope};
use actingcommand_contract::{
    CorrelationId, HandsetBindingFile, HandsetBindingTarget, HandsetGroupMember,
    HandsetGroupSource, InstanceId, MAX_HANDSET_ALIAS_BYTES, OwnerEpoch, RequestId, TerminalEvent,
    device_key_valid, handset_registry_sha256, validate_instance_alias,
};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_lab_ops::devices::{self, BindingSnapshot, BindingWriter};
use actingcommand_lab_ops::diagnose::same_directory;
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_client::HandsetBindingTerminal;
use actingcommand_watchdog::install_state::owes_only_its_end;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

const COMMAND: InstallLocation = InstallLocation::InstanceBinding;
const INPUT: &str = "instance_binding";
const SWAP: usize = 1;
const APPLY: usize = 2;
/// What the answer of a change taken back with no Runtime running says of itself.
const RETURNED_NOTE: &str = "no Runtime ran to say whether the change took effect: the binding file \
                             from before it is in place, which the next start reads. Once a Runtime \
                             answers, compare again and ask for the change anew";
/// What the answer of a change that is not in effect under a later owner says of itself.
const NOT_IN_USE_NOTE: &str = "the Runtime that answers now uses the binding file from before, which is \
                               in place: the change is not in effect. Compare again and ask for it anew";

/// How an operation ended otherwise than by its own owner's answer and checks: the member
/// `settled_by` of its record and its answer, absent from one its own owner settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SettledBy {
    /// A later owner answers, and what it uses and the files agree.
    InUse,
    /// The success recorded of the request, its files still in place.
    Answered,
    /// No Runtime runs and nothing was answered: the files of a removal that was sent stay.
    Kept,
    /// No Runtime runs, and another ran on the files since the one that was asked: they stay. A start
    /// that failed before it was ready is none.
    LaterStart,
    /// No Runtime runs: the files from before the operation are in place.
    Returned,
    /// Another change replaced the file since: that one stays, and whether this one is in effect is
    /// not judged any more.
    Superseded,
}

impl SettledBy {
    /// The member's name.
    pub(crate) const MEMBER: &'static str = "settled_by";
    /// The member beside it with the failure of what could not be read: under a later owner the ledger,
    /// for the request's terminal; with no Runtime the owner journal or the start logs, for a later
    /// Runtime.
    pub(crate) const LOOKUP_FAILED: &'static str = "lookup_failed";
    /// What the answer of a [`Self::LaterStart`] says of itself.
    pub(crate) const LATER_START_NOTE: &'static str = "another Runtime ran on the file of this change \
        after the one it was asked of, and none runs now: the file stays, which the next start reads";
    /// What the answer of a [`Self::Superseded`] says of itself.
    pub(crate) const SUPERSEDED_NOTE: &'static str = "a later change replaced the file while this \
        operation was unfinished, and may hold this change as well. That file stands, nothing was moved, \
        and this operation does not say any more whether its change is in effect: compare again before \
        asking for it anew";
    /// What the [`instance_change::WAY_OUT`] of a recorded success its own owner keeps from ending says.
    const RESTART_NOTE: &'static str = "the success of this change is recorded, and what the Runtime that \
        took it uses has changed since, so the two do not compare. Should op resume keep answering so, a \
        restart goes on beside this operation with its file, and op resume ends it then";

    /// Under the owner that was asked, the way out of an `op resume` that cannot end a recorded success,
    /// in the answer's `members`: a restart goes past it ([`owes_only_its_end`]).
    pub(crate) fn restart_first(members: &mut Map<String, Value>, operation_id: &str) {
        members.insert(
            instance_change::WAY_OUT.to_owned(),
            json!({
                "steps": [["restart"], ["op", "resume", operation_id]],
                "note": Self::RESTART_NOTE,
            }),
        );
    }
}

#[derive(Clone, Copy)]
struct Kind {
    command: InstallLocation,
    input: &'static str,
    step: StepKind,
    revision: u64,
}

const SINGLE: Kind = Kind {
    command: COMMAND,
    input: INPUT,
    step: StepKind::ApplyBinding,
    revision: 51,
};
const GROUP: Kind = Kind {
    command: InstallLocation::InstanceGroupBinding,
    input: "instance_group_binding",
    step: StepKind::ApplyGroupBinding,
    revision: 52,
};

impl Kind {
    fn refused(self, why: InstallRefusal) -> Outcome {
        super::refusal(self.command, why)
    }
    fn changed(self) -> Outcome {
        self.refused(InstallRefusal::BindingTicketChanged)
    }
    fn unconfirmed(self) -> Outcome {
        self.refused(InstallRefusal::BindingOutcomeUnconfirmed)
    }
    fn marked(self, journal: &Journal) -> bool {
        journal.inputs.get(self.input).is_some()
            || journal.steps.iter().any(|step| step.kind == self.step)
    }
}

fn refused(why: InstallRefusal) -> Outcome {
    super::refusal(COMMAND, why)
}

fn changed() -> Outcome {
    refused(InstallRefusal::BindingTicketChanged)
}

/// A damaged record must not fall through to the generic resume or undo either.
pub(crate) fn is_binding(journal: &Journal) -> bool {
    SINGLE.marked(journal) || GROUP.marked(journal)
}

struct Asked {
    alias: String,
    expect: String,
    target: HandsetBindingTarget,
}

impl Asked {
    fn of(params: Params<'_>) -> Result<Self, Outcome> {
        let alias = instance_add::required_text(params, "alias", "<alias>")?;
        if validate_instance_alias(&alias).is_err() {
            return Err(super::unusable("<alias>"));
        }
        let expect = instance_add::required_text(params, "expect", "--expect")?;
        if !devices::binding_ticket_valid(&expect) {
            return Err(super::unusable("--expect"));
        }
        let unbind = match params.get("unbind") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => {
                return Err(cli_line::usage_invalid(
                    Some("--unbind"),
                    ArgumentProblem::WrongType,
                ));
            }
        };
        let target = match (unbind, params.get("device_key")) {
            (true, None) => HandsetBindingTarget::Unbind,
            (true, Some(_)) => {
                return Err(cli_line::usage_invalid(
                    Some("--device-key"),
                    ArgumentProblem::Conflicting,
                ));
            }
            (false, _) => {
                let device_key = instance_add::required_text(params, "device_key", "--device-key")?;
                if !device_key_valid(&device_key) {
                    return Err(super::unusable("--device-key"));
                }
                HandsetBindingTarget::Bind { device_key }
            }
        };
        Ok(Self {
            alias,
            expect,
            target,
        })
    }
}

/// A replayable comparison, not a replayable command. No key, binding row, ticket or
/// request body is stored: op status can show this journal.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    alias: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device_group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    members: Vec<HandsetGroupMember>,
    // On a group journal this is only the command's ledger anchor.
    instance_id: InstanceId,
    owner_epoch: OwnerEpoch,
    request_id: RequestId,
    correlation_id: CorrelationId,
    config_sha256: String,
    config_version: u64,
    selection_sha256: String,
    selection_observed_at_unix_ms: u64,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    overrides_observed_at_unix_ms: Option<u64>,
    registry_sha256: String,
    next_registry_sha256: String,
    previous_file: HandsetBindingFile,
    candidate_sha256: String,
    stage_ms: u64,
    directory_sha256: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Original,
    Installed,
    Applied,
}

impl Intent {
    fn kind(&self) -> Kind {
        if self.device_group.is_some() {
            GROUP
        } else {
            SINGLE
        }
    }

    fn snapshot(&self, session: &dyn BindingSession) -> Result<BindingSnapshot, Outcome> {
        match self.device_group {
            Some(_) => session.group_snapshot(),
            None => session.snapshot(),
        }
    }

    fn valid_identity(&self) -> bool {
        let Some(group) = &self.device_group else {
            return self.members.is_empty() && validate_instance_alias(&self.alias).is_ok();
        };
        let mut ids = BTreeSet::new();
        self.alias.is_empty()
            && valid_group(group)
            && self.old_sha().is_some()
            && self.members.iter().all(|member| {
                member.instance_alias.len() <= MAX_HANDSET_ALIAS_BYTES
                    && validate_instance_alias(&member.instance_alias).is_ok()
                    && ids.insert(member.instance_id)
            })
            && self
                .members
                .windows(2)
                .all(|pair| pair[0].instance_alias < pair[1].instance_alias)
            && ids.first() == Some(&self.instance_id)
    }

    fn identifies(&self, snapshot: &BindingSnapshot) -> bool {
        let Some(group) = &self.device_group else {
            return snapshot.registry.iter().any(|row| {
                row.instance_alias == self.alias
                    && row.instance_id == self.instance_id
                    && row.device_group.is_none()
            });
        };
        let actual = HandsetGroupSource {
            device_group: group.clone(),
            members: snapshot
                .registry
                .iter()
                .filter(|row| row.device_group.as_ref() == Some(group))
                .cloned()
                .collect(),
        };
        actual.is_well_formed()
            && actual.anchor() == Some(self.instance_id)
            && actual.identities() == self.members
    }

    fn compare(&self, snapshot: &BindingSnapshot, state: State) -> Result<(), Outcome> {
        let registry = handset_registry_sha256(&snapshot.registry);
        let expected_file = self.file_of(state);
        let same = snapshot.owner_epoch == self.owner_epoch
            && snapshot.config_sha256 == self.config_sha256
            && snapshot.config_version == self.config_version
            && snapshot.selection_sha256 == self.selection_sha256
            && snapshot.overrides_observed_at_unix_ms == self.overrides_observed_at_unix_ms
            && snapshot.file == expected_file
            && snapshot.matched == (state != State::Installed)
            && self.identifies(snapshot);
        let registration = if state == State::Applied {
            registry == self.next_registry_sha256
                && snapshot.selection_observed_at_unix_ms > self.selection_observed_at_unix_ms
        } else {
            registry == self.registry_sha256
                && snapshot.selection_observed_at_unix_ms == self.selection_observed_at_unix_ms
        };
        if !same || !registration {
            return Err(self.kind().changed());
        }
        Ok(())
    }

    /// The binding file as it is in `state`.
    fn file_of(&self, state: State) -> HandsetBindingFile {
        match state {
            State::Original => self.previous_file.clone(),
            State::Installed | State::Applied => HandsetBindingFile::Present {
                sha256: self.candidate_sha256.clone(),
            },
        }
    }

    /// Whether `file` is neither version of this operation: another change put it there.
    fn is_theirs(&self, file: &HandsetBindingFile) -> bool {
        *file != self.previous_file && *file != self.file_of(State::Applied)
    }

    /// Which version the owner that answers uses, when its registration and the file say the same;
    /// `None` for another change's file that it uses. A later owner's stamps are its own, so the
    /// comparison is of what it holds alone: the configuration, every registered handset and the
    /// file it matches.
    fn in_use(&self, snapshot: &BindingSnapshot) -> Result<Option<State>, Outcome> {
        if !snapshot.matched || snapshot.config_sha256 != self.config_sha256 {
            return Err(self.kind().changed());
        }
        if self.is_theirs(&snapshot.file) {
            return Ok(None);
        }
        let registry = handset_registry_sha256(&snapshot.registry);
        let state = if registry == self.next_registry_sha256
            && snapshot.file == self.file_of(State::Applied)
        {
            State::Applied
        } else if registry == self.registry_sha256 && snapshot.file == self.previous_file {
            State::Original
        } else {
            return Err(self.kind().changed());
        };
        if !self.identifies(snapshot) {
            return Err(self.kind().changed());
        }
        Ok(Some(state))
    }

    fn old_sha(&self) -> Option<&str> {
        match &self.previous_file {
            HandsetBindingFile::Absent => None,
            HandsetBindingFile::Present { sha256 } => Some(sha256),
        }
    }

    fn swap(&self, dst: &Path, ms: u64) -> SwapIntent {
        let part = files::with_suffix(dst, &format!(".new-{}.part", self.stage_ms));
        SwapIntent {
            dst: files::plain(dst),
            part: files::plain(&part),
            old: self
                .old_sha()
                .map(|_| files::plain(&files::with_suffix(dst, &format!(".prev-{ms}")))),
            old_sha256: self.old_sha().map(str::to_owned),
            sha256: self.candidate_sha256.clone(),
        }
    }

    fn answer(&self, id: &str, outcome: Outcome) -> Answer {
        let mut answer = Answer::new(outcome);
        if let Some(group) = &self.device_group {
            answer
                .members
                .insert("device_group".to_owned(), json!(group));
            answer
                .members
                .insert("members".to_owned(), json!(self.members));
        } else {
            answer.members.insert("alias".to_owned(), json!(self.alias));
        }
        answer.members.insert("operation_id".to_owned(), json!(id));
        answer
            .members
            .insert("request_id".to_owned(), json!(self.request_id));
        answer
            .members
            .insert("correlation_id".to_owned(), json!(self.correlation_id));
        answer
            .members
            .insert("restart_required".to_owned(), json!(false));
        answer
    }

    fn interrupted(&self, id: &str, outcome: Outcome) -> Answer {
        let mut answer = self.answer(id, outcome);
        answer
            .members
            .insert("next".to_owned(), json!({"resume": ["op", "resume", id]}));
        answer
    }
}

impl Kind {
    fn directory_sha256(self, state_root: &Path) -> Result<String, Outcome> {
        let directory = devices::private_folder(state_root);
        let canonical = fs::canonicalize(&directory)
            .map_err(|error| files::os_failure(&directory, &error, IoOp::Canonicalize))?;
        Ok(files::sha256_bytes(
            canonical.to_str().ok_or_else(|| self.changed())?.as_bytes(),
        ))
    }

    /// A missing file, an empty file and an unreadable one are three different facts.
    fn matches_file(self, path: &Path, sha: Option<&str>) -> Result<bool, Outcome> {
        let failed = |error: std::io::Error| files::os_failure(path, &error, IoOp::Read);
        let metadata = match fs::symlink_metadata(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(sha.is_none()),
            Err(error) => return Err(failed(error)),
            Ok(metadata) => metadata,
        };
        if !metadata.is_file() {
            return Err(self.refused(InstallRefusal::BindingsChanged));
        }
        let Some(sha) = sha else { return Ok(false) };
        Ok(files::sha256_file(path).map_err(failed)?.0 == sha)
    }

    fn require_file(self, path: &Path, sha: Option<&str>) -> Result<(), Outcome> {
        if self.matches_file(path, sha)? {
            Ok(())
        } else {
            Err(self.refused(InstallRefusal::BindingsChanged).path(path))
        }
    }

    fn check_root(self, paths: &Paths, loaded: &Loaded) -> Result<(), Outcome> {
        if !instance_change::declares(paths, self.revision) {
            return Err(self.refused(InstallRefusal::InterfaceEdge).count(1_u32));
        }
        let (digest, _) = files::sha256_file(&paths.config())
            .map_err(|error| files::os_failure(&paths.config(), &error, IoOp::Read))?;
        if loaded.config_sha256 != format!("sha256:{digest}") {
            return Err(self.refused(InstallRefusal::ConfigBaseChanged));
        }
        Ok(())
    }

    fn lock(
        self,
        paths: &Paths,
        command: InstallLocation,
    ) -> Result<(WriterLock, Loaded), Outcome> {
        let first = plan::load(paths, command)?;
        let lock = WriterLock::take(paths, first.settings.lock_wait_ms, command)?;
        let loaded = plan::load(paths, command)?;
        if first.config_sha256 != loaded.config_sha256 || first.state_root != loaded.state_root {
            return Err(self.changed());
        }
        self.check_root(paths, &loaded)?;
        Ok((lock, loaded))
    }
}

/// All checks below run while the installer writer and then the binding writer are held.
/// Reopen the configuration after taking the first lock; never turn that read into a
/// replacement confirmation.
pub(crate) fn change(
    host: &dyn Host,
    paths: &Paths,
    state_root: &Path,
    initiator: Initiator,
    params: Params<'_>,
) -> Result<Answer, Outcome> {
    let asked = Asked::of(params)?;
    let (_install, loaded) = SINGLE.lock(paths, COMMAND)?;
    journal::refuse_unfinished(COMMAND, paths)?;
    if !same_directory(state_root, &loaded.state_root) {
        return Err(changed());
    }
    let writer = devices::binding_writer(&loaded.state_root)?;
    let mut session = host
        .runtime()
        .binding_session(&paths.root, &loaded.state_root)?;
    let prepared = session.stage(
        &writer,
        &asked.alias,
        &asked.expect,
        &asked.target,
        host.now_unix_ms(),
    )?;
    let before = session.snapshot()?;
    let staged = prepared.staged;
    let live = writer.live();
    let prior = match &before.file {
        HandsetBindingFile::Absent => None,
        HandsetBindingFile::Present { sha256 } => Some(sha256.as_str()),
    };
    if !before.matched
        || prepared.config_sha256 != loaded.config_sha256
        || before.config_sha256 != loaded.config_sha256
        || staged.live != live
        || staged.read_sha256.as_deref() != prior
        || writer.version()? != before.file
    {
        return Err(changed());
    }
    let index = before
        .registry
        .iter()
        .position(|row| row.instance_alias == asked.alias && row.device_group.is_none())
        .ok_or_else(|| refused(InstallRefusal::BindingSourceInvalid))?;
    let source = &before.registry[index];
    if asked.target.device_key().is_some_and(|key| {
        before.registry.iter().any(|row| {
            row.instance_id != source.instance_id && row.device_key.as_deref() == Some(key)
        })
    }) {
        return Err(refused(InstallRefusal::BindingTargetInvalid));
    }
    let Some(mut expected) = prepared.expected else {
        if staged.part.is_some()
            || asked.target.device_key().is_none()
            || source.device_key.as_deref() != asked.target.device_key()
        {
            return Err(changed());
        }
        return Answer::new(super::done(COMMAND).installation_changed(false))
            .with("alias", asked.alias)?
            .with("changed", false)?
            .with("applied", false)?
            .with("restart_required", false);
    };
    let stage_ms = expected.stage_ms.ok_or_else(changed)?;
    let part = files::with_suffix(&live, &format!(".new-{stage_ms}.part"));
    if !expected.is_well_formed(true)
        || staged.part.as_deref() != Some(part.as_path())
        || expected.owner_epoch != before.owner_epoch
        || expected.source != *source
        || expected.target != asked.target
        || expected.previous_file != before.file
        || expected.selection_observed_at_unix_ms != before.selection_observed_at_unix_ms
        || expected.config_version != before.config_version
        || expected.overrides_observed_at_unix_ms != before.overrides_observed_at_unix_ms
        || expected.registry_sha256 != handset_registry_sha256(&before.registry)
    {
        return Err(changed());
    }
    SINGLE.require_file(&part, Some(&expected.candidate_sha256))?;
    // A regular check-config rejects an intentional unbind. The guarded dry run uses
    // the daemon's startup assembly and judges precisely this staged file instead.
    session
        .dry_run(&loaded.config_sha256, expected.clone())
        .map_err(|cause| {
            refused(InstallRefusal::ConfigRefusedByTarget)
                .joined(CauseRelation::CausedBy, cause.codes_only())
        })?;
    expected.stage_ms = None;
    let (request_id, correlation_id) = session.prepare(&loaded.config_sha256, expected.clone())?;
    let mut next = before.registry;
    next[index].device_key = asked.target.device_key().map(str::to_owned);
    let intent = Intent {
        alias: asked.alias,
        device_group: None,
        members: Vec::new(),
        instance_id: expected.source.instance_id,
        owner_epoch: expected.owner_epoch,
        request_id,
        correlation_id,
        config_sha256: prepared.config_sha256,
        config_version: expected.config_version,
        selection_sha256: before.selection_sha256,
        selection_observed_at_unix_ms: expected.selection_observed_at_unix_ms,
        overrides_observed_at_unix_ms: expected.overrides_observed_at_unix_ms,
        registry_sha256: expected.registry_sha256,
        next_registry_sha256: handset_registry_sha256(&next),
        previous_file: expected.previous_file,
        candidate_sha256: expected.candidate_sha256,
        stage_ms,
        directory_sha256: SINGLE.directory_sha256(&loaded.state_root)?,
    };
    open(
        host,
        paths,
        &loaded,
        &writer,
        session.as_mut(),
        initiator,
        &intent,
    )
}

fn valid_group(group: &str) -> bool {
    group.len() <= 64 && validate_instance_alias(group).is_ok()
}

fn group_members(params: Params<'_>) -> Result<Vec<InstanceId>, Outcome> {
    let invalid = |problem| cli_line::usage_invalid(Some("--member"), problem);
    let values = match params.get("member") {
        None => return Err(invalid(ArgumentProblem::Required)),
        Some(Value::Array(values)) if values.is_empty() => {
            return Err(invalid(ArgumentProblem::Required));
        }
        Some(Value::Array(values)) => values,
        Some(_) => return Err(invalid(ArgumentProblem::WrongType)),
    };
    let mut unique = BTreeSet::new();
    values
        .iter()
        .map(|value| {
            if !value.is_string() {
                return Err(invalid(ArgumentProblem::WrongType));
            }
            let id: InstanceId = serde_json::from_value(value.clone())
                .map_err(|_| invalid(ArgumentProblem::Unusable))?;
            if !unique.insert(id) {
                return Err(invalid(ArgumentProblem::Repeated));
            }
            Ok(id)
        })
        .collect()
}

/// The ordered ids are the caller's confirmation of the whole source. Do not
/// sort them here, infer missing members, or issue one request per application.
pub(crate) fn change_group(
    host: &dyn Host,
    paths: &Paths,
    state_root: &Path,
    initiator: Initiator,
    params: Params<'_>,
) -> Result<Answer, Outcome> {
    let group = instance_add::required_text(params, "device_group", "<device_group>")?;
    if !valid_group(&group) {
        return Err(super::unusable("<device_group>"));
    }
    let members = group_members(params)?;
    let ticket = instance_add::required_text(params, "expect", "--expect")?;
    if !devices::group_binding_ticket_valid(&ticket) {
        return Err(super::unusable("--expect"));
    }
    let key = instance_add::required_text(params, "device_key", "--device-key")?;
    if !device_key_valid(&key) {
        return Err(super::unusable("--device-key"));
    }
    let (_install, loaded) = GROUP.lock(paths, GROUP.command)?;
    journal::refuse_unfinished(GROUP.command, paths)?;
    if !same_directory(state_root, &loaded.state_root) {
        return Err(GROUP.changed());
    }
    let writer = devices::binding_writer(&loaded.state_root)?;
    let mut session = host
        .runtime()
        .binding_session(&paths.root, &loaded.state_root)?;
    let ask = devices::GroupBinding {
        device_group: &group,
        members: &members,
        ticket: &ticket,
        device_key: &key,
    };
    let prepared = session.group_stage(&writer, &ask, host.now_unix_ms())?;
    let mut expected = prepared.expected;
    let source_invalid = || GROUP.refused(InstallRefusal::BindingSourceInvalid);
    if expected.source.device_group != group
        || !expected
            .source
            .members
            .iter()
            .map(|row| row.instance_id)
            .eq(members.iter().copied())
        || !expected.source.is_well_formed()
    {
        return Err(source_invalid());
    }
    let instance_id = expected.source.anchor().ok_or_else(source_invalid)?;
    let before = session.group_snapshot()?;
    let HandsetBindingFile::Present { sha256: previous } = &before.file else {
        return Err(source_invalid());
    };
    if expected.target.device_key() != Some(key.as_str())
        || before
            .registry
            .iter()
            .any(|row| row.device_key.as_deref() == Some(key.as_str()))
    {
        return Err(GROUP.refused(InstallRefusal::BindingTargetInvalid));
    }
    let stage_ms = expected.stage_ms.ok_or_else(|| GROUP.changed())?;
    let live = writer.live();
    let part = files::with_suffix(&live, &format!(".new-{stage_ms}.part"));
    if !before.matched
        || !expected.is_well_formed(true)
        || !expected.matches_registry(&before.registry)
        || expected.owner_epoch != before.owner_epoch
        || expected.selection_observed_at_unix_ms != before.selection_observed_at_unix_ms
        || expected.overrides_observed_at_unix_ms != before.overrides_observed_at_unix_ms
        || expected.config_version != before.config_version
        || expected.previous_file != before.file
        || prepared.config_sha256 != loaded.config_sha256
        || before.config_sha256 != loaded.config_sha256
        || prepared.staged.live != live
        || prepared.staged.part.as_deref() != Some(part.as_path())
        || prepared.staged.read_sha256.as_ref() != Some(previous)
        || writer.version()? != before.file
    {
        return Err(GROUP.changed());
    }
    GROUP.require_file(&part, Some(&expected.candidate_sha256))?;
    session
        .group_dry_run(&loaded.config_sha256, expected.clone())
        .map_err(|cause| {
            GROUP
                .refused(InstallRefusal::ConfigRefusedByTarget)
                .joined(CauseRelation::CausedBy, cause.codes_only())
        })?;
    expected.stage_ms = None;
    let (request_id, correlation_id) =
        session.group_prepare(&loaded.config_sha256, expected.clone())?;
    let mut next = before.registry;
    for member in next
        .iter_mut()
        .filter(|row| row.device_group.as_ref() == Some(&group))
    {
        member.device_key = Some(key.clone());
    }
    let intent = Intent {
        alias: String::new(),
        device_group: Some(group),
        members: expected.source.identities(),
        instance_id,
        owner_epoch: expected.owner_epoch,
        request_id,
        correlation_id,
        config_sha256: prepared.config_sha256,
        config_version: expected.config_version,
        selection_sha256: before.selection_sha256,
        selection_observed_at_unix_ms: expected.selection_observed_at_unix_ms,
        overrides_observed_at_unix_ms: expected.overrides_observed_at_unix_ms,
        registry_sha256: expected.registry_sha256,
        next_registry_sha256: handset_registry_sha256(&next),
        previous_file: expected.previous_file,
        candidate_sha256: expected.candidate_sha256,
        stage_ms,
        directory_sha256: GROUP.directory_sha256(&loaded.state_root)?,
    };
    open(
        host,
        paths,
        &loaded,
        &writer,
        session.as_mut(),
        initiator,
        &intent,
    )
}

fn open(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    writer: &BindingWriter,
    session: &mut dyn BindingSession,
    initiator: Initiator,
    intent: &Intent,
) -> Result<Answer, Outcome> {
    let kind = intent.kind();
    if !intent.valid_identity() {
        return Err(kind.refused(InstallRefusal::BindingSourceInvalid));
    }
    let live = writer.live();
    intent.compare(&intent.snapshot(session)?, State::Original)?;
    writer.check()?;
    let opening = Opening {
        kind: OperationKind::ConfigReplace,
        initiator: Some(initiator),
        one_way: false,
        inputs: json!({ (kind.input): intent }),
        plan_id: None,
        plan: None,
        acknowledged: Vec::new(),
        s0: None,
        previous: Previous {
            live: loaded.state.live.as_ref().map(|build| build.commit.clone()),
            state: None,
        },
    };
    let operation = Operation::open(host, paths, opening, |ms| {
        let swap = intent.swap(&live, ms);
        vec![
            (StepKind::SwapFile, swap.dst.clone(), json!(swap)),
            (kind.step, "runtime".to_owned(), json!({"swap": SWAP})),
        ]
    })?;
    transact(
        operation,
        intent,
        loaded,
        writer,
        Some(session),
        None,
        Action::Submit,
    )
}

#[derive(Clone, Copy)]
enum Action {
    Submit,
    Resume,
    /// An undo asked for now.
    Undo(Face),
    /// `op resume` of an undo that began. It goes on with the return, and where the change turns out to
    /// be in effect since, it ends the operation so.
    ResumeUndo(Face),
}

impl Action {
    fn undo(self) -> Option<Face> {
        match self {
            Self::Submit | Self::Resume => None,
            Self::Undo(face) | Self::ResumeUndo(face) => Some(face),
        }
    }
}

/// The connection that prepared the request is not reconstructible from the log. No
/// resume/undo issues an apply, including a stop before the send boundary.
pub(crate) fn recover(original: Operation<'_>, undo: Option<Face>) -> Result<Answer, Outcome> {
    let paths = original.paths();
    let command = if undo.is_some() {
        InstallLocation::Undo
    } else {
        InstallLocation::Resume
    };
    let invalid = || journal::state_invalid(command, paths.journal(original.id()), None);
    let kind = if GROUP.marked(original.journal()) {
        GROUP
    } else {
        SINGLE
    };
    let intent: Intent = serde_json::from_value(
        original
            .journal()
            .inputs
            .get(kind.input)
            .ok_or_else(invalid)?
            .clone(),
    )
    .map_err(|_| invalid())?;
    if kind.step != intent.kind().step || !intent.valid_identity() {
        return Err(invalid());
    }
    let (_install, loaded) = match kind.lock(paths, command) {
        Ok(locked) => locked,
        Err(cause) => {
            return Ok(Progress::load(&original, kind)?.interrupted(&original, &intent, cause));
        }
    };
    let operation = Operation::load(original.host(), paths, original.id(), command)?;
    let log = operation.journal();
    if log.kind != OperationKind::ConfigReplace
        || log.root != paths.plain
        || log.initiator.is_none()
        || log.inputs != json!({ (kind.input): intent })
        || log.s0.is_some()
        || log.rollback.is_some()
        || log.steps.len() != APPLY
        || log.steps[0].n != SWAP
        || log.steps[0].kind != StepKind::SwapFile
        || log.steps[1].n != APPLY
        || log.steps[1].kind != kind.step
        || log.steps[1].target != "runtime"
        || log.steps[1].intent != json!({"swap": SWAP})
        || intent.stage_ms == 0
        || !files::is_sha256_hex(&intent.candidate_sha256)
        || intent
            .old_sha()
            .is_some_and(|old| !files::is_sha256_hex(old) || old == intent.candidate_sha256)
        || !files::is_sha256_hex(&intent.registry_sha256)
        || !files::is_sha256_hex(&intent.next_registry_sha256)
        || !files::is_sha256_hex(&intent.selection_sha256)
        || !files::is_sha256_hex(&intent.directory_sha256)
        || intent.registry_sha256 == intent.next_registry_sha256
    {
        return Err(invalid());
    }
    let progress = Progress::load(&operation, kind)?;
    if operation.ended() && undo.is_some() {
        if progress.verified && intent.device_group.is_some() {
            return Ok(intent.answer(
                operation.id(),
                kind.refused(InstallRefusal::ChangeApplied)
                    .install_operation_id(operation.id()),
            ));
        }
        return if progress.verified {
            Err(refused(InstallRefusal::ChangeApplied)
                .install_operation_id(operation.id())
                .alias(intent.alias))
        } else {
            Err(super::unusable("--operation"))
        };
    }
    let pending = |cause| Ok(progress.interrupted(&operation, &intent, cause));
    match state::read_current(paths) {
        CurrentState::Unfinished(current)
            if current.operation_id == operation.id()
                && current.kind == log.kind
                && current.started_at_unix_ms == operation.ms() => {}
        CurrentState::Unreadable(cause) => return pending(cause),
        _ => return Err(super::unusable("--operation")),
    }
    if intent.config_sha256 != loaded.config_sha256 {
        return pending(kind.changed());
    }
    match kind.directory_sha256(&loaded.state_root) {
        Ok(hash) if hash == intent.directory_sha256 => {}
        Ok(_) => return pending(kind.changed()),
        Err(cause) => return pending(cause),
    }
    let writer = match devices::binding_writer(&loaded.state_root) {
        Ok(writer) => writer,
        Err(cause) => return pending(cause),
    };
    let swap = intent.swap(&writer.live(), operation.ms());
    if log.steps[0].intent != json!(swap) || log.steps[0].target != swap.dst {
        return Err(invalid());
    }
    let action = match (undo, log.undo.is_some()) {
        (Some(face), _) => Action::Undo(face),
        (None, true) => Action::ResumeUndo(Face::of(log)),
        (None, false) => Action::Resume,
    };
    let host = operation.host();
    match launch::answering_epoch(host, paths, &loaded.state_root, command) {
        Ok(Some(_)) => {}
        Ok(None) => {
            return transact(operation, &intent, &loaded, &writer, None, None, action);
        }
        Err(cause) => return pending(cause),
    }
    let mut session = match host
        .runtime()
        .binding_session(&paths.root, &loaded.state_root)
    {
        Ok(session) => session,
        Err(cause) => return pending(cause),
    };
    let owner = match intent.snapshot(session.as_ref()) {
        Ok(snapshot) => snapshot.owner_epoch,
        Err(cause) => return pending(cause),
    };
    let later = (owner != intent.owner_epoch).then_some(owner);
    let live: &mut dyn BindingSession = session.as_mut();
    transact(
        operation,
        &intent,
        &loaded,
        &writer,
        Some(live),
        later,
        action,
    )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proof {
    pub(super) terminal: TerminalEvent,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub(super) rejected: Option<OutcomeEnvelope>,
}

impl Proof {
    fn from_delivery(delivery: BindingDelivery) -> Self {
        Self {
            terminal: delivery.terminal,
            rejected: delivery.rejected.map(|cause| cause.envelope(Detail::Codes)),
        }
    }

    pub(super) fn from_ledger(terminal: HandsetBindingTerminal) -> Self {
        match terminal {
            HandsetBindingTerminal::Applied { sequence, event_id } => Self {
                terminal: TerminalEvent { sequence, event_id },
                rejected: None,
            },
            HandsetBindingTerminal::Rejected {
                sequence,
                event_id,
                cause,
            } => Self {
                terminal: TerminalEvent { sequence, event_id },
                rejected: Some(cause.envelope(Detail::Codes)),
            },
        }
    }

    fn agrees(&self, other: &Self) -> bool {
        // The receipt adds projection values (such as runtime_code) to the host's outcome.
        // The adjustment cannot change the refusal itself: conflicting codes prove no return.
        self.terminal == other.terminal
            && self.rejected.as_ref().map(|cause| cause.outcome().code())
                == other.rejected.as_ref().map(|cause| cause.outcome().code())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Progress {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    receipt: Option<Proof>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    ledger: Option<Proof>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    first_error: Option<OutcomeEnvelope>,
    returning: bool,
    verified: bool,
    not_submitted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settled_by: Option<SettledBy>,
    /// Why a later owner's ledger could not be read for the request's terminal: what that owner uses
    /// and the file decide without it. Or, with no Runtime, why nothing says whether another ran since:
    /// then none counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lookup_failed: Option<OutcomeEnvelope>,
}

impl Progress {
    /// The refusal of the request, received or found in the ledger.
    fn refusal(&self) -> Option<&OutcomeEnvelope> {
        self.receipt
            .iter()
            .chain(&self.ledger)
            .find_map(|proof| proof.rejected.as_ref())
    }

    /// Whether the success of the request is recorded, received or found in the ledger.
    fn succeeded(&self) -> bool {
        (self.receipt.is_some() || self.ledger.is_some()) && self.refusal().is_none()
    }

    fn load(operation: &Operation<'_>, kind: Kind) -> Result<Self, Outcome> {
        let step = operation
            .journal()
            .steps
            .get(APPLY - 1)
            .filter(|step| step.kind == kind.step)
            .ok_or_else(|| operation.interrupted(kind.unconfirmed()))?;
        Ok(step
            .evidence
            .as_ref()
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| operation.interrupted(kind.unconfirmed()))?
            .unwrap_or_default())
    }

    fn save(&self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        operation.progress(
            APPLY,
            serde_json::to_value(self).map_err(|error| files::json_failure(&error))?,
        )
    }

    fn interrupted(&self, operation: &Operation<'_>, intent: &Intent, cause: Outcome) -> Answer {
        let cause = cause.codes_only();
        let mut why = operation.interrupted(intent.kind().unconfirmed());
        if cause != intent.kind().unconfirmed().codes_only() {
            why = why.joined(CauseRelation::CausedBy, cause.clone());
        }
        if let Some(first) = &self.first_error
            && first.outcome() != &cause
        {
            why = why.joined(CauseRelation::Related, first.clone().into_outcome());
        }
        intent.interrupted(operation.id(), why)
    }

    fn pending(
        &mut self,
        operation: &mut Operation<'_>,
        intent: &Intent,
        mut cause: Outcome,
    ) -> Answer {
        if self.first_error.is_none() && !operation.ended() {
            self.first_error = self
                .refusal()
                .cloned()
                .or_else(|| Some(cause.envelope(Detail::Codes)));
            if let Err(failure) = self.save(operation) {
                cause = cause.joined(CauseRelation::Related, failure.codes_only());
            }
        }
        self.interrupted(operation, intent, cause)
    }
}

/// Every recovery recomputes the destination from the selected state root. Journal paths
/// are checked against it before any use. Keep both writers until the operation is closed
/// or its interruption (including the first failure) is durably recorded.
struct Transaction<'a, 's> {
    intent: &'a Intent,
    loaded: &'a Loaded,
    writer: &'a BindingWriter,
    /// `None`: no Runtime runs, which the writer lock held keeps so for the watchdog's start.
    session: Option<&'s mut dyn BindingSession>,
    /// The owner that answers, when it is not the one the request went to.
    later: Option<OwnerEpoch>,
    swap: SwapIntent,
    progress: Progress,
}

enum End {
    Applied,
    Rejected(Outcome),
    NotSubmitted,
    /// Sent, and with no Runtime the file from before in place again without a refusal.
    Returned,
    /// Sent, and a later owner uses the file from before, without a refusal of the request.
    NotInUse,
    /// Another change's file is in place.
    Superseded,
    Undone,
}

impl Transaction<'_, '_> {
    /// The installation, its configuration and the private folder the operation began with.
    fn check_place(&self, operation: &Operation<'_>) -> Result<(), Outcome> {
        self.writer.check()?;
        let kind = self.intent.kind();
        kind.check_root(operation.paths(), self.loaded)?;
        if self.intent.directory_sha256 != kind.directory_sha256(&self.loaded.state_root)? {
            return Err(kind.changed());
        }
        Ok(())
    }

    /// With no Runtime running only the file is left to compare.
    fn check(&self, operation: &Operation<'_>, state: State) -> Result<(), Outcome> {
        self.check_place(operation)?;
        let kind = self.intent.kind();
        if let Some(session) = self.session.as_deref() {
            self.intent
                .compare(&self.intent.snapshot(session)?, state)?;
        }
        self.writer.check()?;
        if self.writer.version()? != self.intent.file_of(state) {
            return Err(kind.refused(InstallRefusal::BindingsChanged));
        }
        Ok(())
    }

    /// Which version the owner `owner` that answers uses, read beside the file as it is now; `None`
    /// for another change's.
    fn in_use(
        &self,
        operation: &Operation<'_>,
        owner: OwnerEpoch,
    ) -> Result<Option<State>, Outcome> {
        self.check_place(operation)?;
        let kind = self.intent.kind();
        let session = self.session.as_deref().ok_or_else(|| kind.unconfirmed())?;
        let snapshot = self.intent.snapshot(session)?;
        if snapshot.owner_epoch != owner {
            return Err(kind.changed());
        }
        let state = self.intent.in_use(&snapshot)?;
        self.writer.check()?;
        if self.writer.version()? != snapshot.file {
            return Err(kind.refused(InstallRefusal::BindingsChanged));
        }
        Ok(state)
    }

    fn check_backup(&self) -> Result<(), Outcome> {
        if let Some(old) = &self.swap.old {
            self.intent
                .kind()
                .require_file(Path::new(old), self.intent.old_sha())?;
        }
        Ok(())
    }

    /// The private file is never renamed away while the Runtime is using it. Keep a
    /// checked, exclusive copy of the old bytes, then replace the live name in one move.
    fn submit(&mut self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        let kind = self.intent.kind();
        self.check(operation, State::Original)?;
        operation.start(SWAP)?;
        if let (Some(old), Some(sha)) = (&self.swap.old, self.intent.old_sha()) {
            if self.intent.device_group.is_some() {
                self.writer.backup_group(Path::new(old), sha)?;
            } else {
                self.writer.backup(Path::new(old), sha)?;
            }
        }
        operation.host().between_renames(operation.id(), SWAP)?;
        self.check_backup()?;
        self.check(operation, State::Original)?;
        kind.require_file(Path::new(&self.swap.part), Some(&self.swap.sha256))?;
        files::rename(Path::new(&self.swap.part), Path::new(&self.swap.dst))?;
        kind.require_file(Path::new(&self.swap.dst), Some(&self.swap.sha256))?;
        operation.done(SWAP, None)?;
        self.check_backup()?;
        kind.require_file(Path::new(&self.swap.part), None)?;
        self.check(operation, State::Installed)?;
        // The only send boundary. A crash before the receipt is written is deliberately
        // indistinguishable from a lost reply. Recovery cannot call this method.
        let session = self
            .session
            .as_deref_mut()
            .ok_or_else(|| kind.unconfirmed())?;
        operation.start(APPLY)?;
        let delivery = session.submit()?;
        self.progress.receipt = Some(Proof::from_delivery(delivery));
        self.progress.save(operation)
    }

    fn lookup(&self) -> Result<Proof, Outcome> {
        self.find()?.ok_or_else(|| self.intent.kind().unconfirmed())
    }

    /// The terminal the ledger holds of the original request, read from the owner that answers
    /// now; `None` when it holds none, or not exactly one.
    fn find(&self) -> Result<Option<Proof>, Outcome> {
        let intent = self.intent;
        let session = self
            .session
            .as_deref()
            .ok_or_else(|| intent.kind().unconfirmed())?;
        let Some(terminal) = session.terminal(
            self.later.unwrap_or(intent.owner_epoch),
            intent.request_id,
            intent.correlation_id,
            intent.instance_id,
        )?
        else {
            return Ok(None);
        };
        let proof = Proof::from_ledger(terminal);
        if proof.terminal.sequence == 0
            || self
                .progress
                .receipt
                .iter()
                .chain(&self.progress.ledger)
                .any(|prior| !prior.agrees(&proof))
        {
            return Err(intent.kind().unconfirmed());
        }
        Ok(Some(proof))
    }

    fn prove(&mut self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        let proof = self.lookup()?;
        if self.progress.ledger.is_none() {
            self.progress.ledger = Some(proof);
            self.progress.save(operation)?;
        }
        Ok(())
    }

    /// Before a return, the old registration, the operation's actual file and its
    /// previous copy must still agree. An earlier return can itself have been interrupted.
    /// With no Runtime running the file from before is the whole of a return, whoever put it there.
    fn restore(&mut self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        let kind = self.intent.kind();
        let current = self.writer.version()?;
        let state = operation.journal().steps[SWAP - 1].state;
        let part = Path::new(&self.swap.part);
        if current == self.intent.previous_file && self.session.is_none() {
            self.check(operation, State::Original)?;
        } else if current == self.intent.previous_file {
            if state == StepState::Done && !self.progress.returning {
                return Err(kind.refused(InstallRefusal::BindingsChanged));
            }
            self.check(operation, State::Original)?;
            kind.require_file(part, Some(&self.swap.sha256))?;
            if let Some(old) = &self.swap.old
                && !kind.matches_file(Path::new(old), None)?
            {
                self.check_backup()?;
            }
        } else {
            if !matches!(state, StepState::Started | StepState::Done) {
                return Err(kind.refused(InstallRefusal::BindingsChanged));
            }
            self.check(operation, State::Installed)?;
            self.check_backup()?;
            if !self.progress.returning {
                kind.require_file(part, None)?;
                self.progress.returning = true;
                self.progress.save(operation)?;
            }
            self.check(operation, State::Installed)?;
            self.check_backup()?;
            if self.swap.old.is_none() || kind.matches_file(part, None)? {
                kind.require_file(part, None)?;
            } else {
                kind.require_file(part, Some(&self.swap.sha256))?;
            }
            config_swap::put_back(operation, SWAP)?;
            self.check(operation, State::Original)?;
        }
        if state != StepState::Undone {
            operation.undone(SWAP, Some(config_swap::put_back_record(false)))?;
            operation.host().after_undone(operation.id(), SWAP)?;
        }
        Ok(())
    }

    /// How an operation ends whose file from before is in place, once its own owner is gone.
    fn end_without_change(&self, operation: &Operation<'_>) -> End {
        if operation.journal().undo.is_some() {
            End::Undone
        } else if let Some(cause) = self.progress.refusal() {
            End::Rejected(cause.clone().into_outcome())
        } else if operation.journal().steps[APPLY - 1].state == StepState::Planned {
            End::NotSubmitted
        } else if self.session.is_some() {
            End::NotInUse
        } else {
            End::Returned
        }
    }

    /// The change is in effect, as `by` says it: its file is in place and stays. What takes it back is
    /// another change, never the file from before: an undo asked for now is refused, and the record of
    /// one that began before a Runtime used the file goes.
    fn end_in_effect(
        &mut self,
        operation: &mut Operation<'_>,
        action: Action,
        by: SettledBy,
    ) -> Result<End, Outcome> {
        if matches!(action, Action::Undo(_)) {
            return Err(self.intent.kind().refused(InstallRefusal::ChangeApplied));
        }
        if operation.journal().undo.is_some() {
            operation.withdraw_undo()?;
        }
        if operation.journal().steps[SWAP - 1].state != StepState::Done {
            operation.done(SWAP, None)?;
        }
        self.progress.settled_by = Some(by);
        self.progress.returning = false;
        self.progress.verified = true;
        Ok(End::Applied)
    }

    /// Another change's file is in place, and nothing of this operation is on its way: that file
    /// stays, whoever asked for it, and nothing is moved. An undo that began undid nothing.
    fn end_superseded(&mut self, operation: &mut Operation<'_>) -> Result<End, Outcome> {
        if operation.journal().undo.is_some() {
            operation.withdraw_undo()?;
        }
        self.progress.settled_by = Some(SettledBy::Superseded);
        Ok(End::Superseded)
    }

    /// Whether another Runtime ran on the file in place since the one the request went to. What cannot
    /// be read says nothing of one: the failure is noted.
    fn ran_since(&mut self, operation: &Operation<'_>) -> bool {
        let starts = launch::starts_since(
            operation.host(),
            operation.paths(),
            &self.loaded.state_root,
            &epoch_text(self.intent.owner_epoch),
        );
        self.progress.lookup_failed = starts
            .as_ref()
            .err()
            .map(|cause| cause.envelope(Detail::Codes));
        matches!(starts, Ok(Starts::Ready))
    }

    /// Whether the owner the request went to uses another change's file by now. Only asked once the
    /// request was never sent, or its terminal is known.
    fn overtaken(&self, operation: &Operation<'_>) -> bool {
        let theirs = self
            .writer
            .version()
            .is_ok_and(|file| self.intent.is_theirs(&file));
        theirs && matches!(self.in_use(operation, self.intent.owner_epoch), Ok(None))
    }

    /// No Runtime runs, so nothing can take the request any more. A recorded success stays with its
    /// file, and so does a change another Runtime ran on since, sent or not and whatever was answered:
    /// either may have been in effect for days. A start on it that failed before it was ready keeps
    /// nothing: the file may be why. A file of neither version is another change's, and so is the one
    /// from before beside a recorded success. Anything else goes back; a return that began goes on.
    fn settle_stopped(
        &mut self,
        operation: &mut Operation<'_>,
        action: Action,
    ) -> Result<End, Outcome> {
        self.check_place(operation)?;
        let file = self.writer.version()?;
        let succeeded = self.progress.succeeded();
        if self.intent.is_theirs(&file) {
            return self.end_superseded(operation);
        }
        if file == self.intent.file_of(State::Applied) {
            if succeeded {
                return self.end_in_effect(operation, action, SettledBy::Answered);
            }
            if self.ran_since(operation) {
                return self.end_in_effect(operation, action, SettledBy::LaterStart);
            }
        } else if succeeded && !self.progress.returning {
            return self.end_superseded(operation);
        }
        self.give_back(operation, action)
    }

    /// Nothing says whether the request was taken, and no Runtime ran on its file since. The file from
    /// before goes back, never "applied" by its presence alone.
    fn give_back(&mut self, operation: &mut Operation<'_>, action: Action) -> Result<End, Outcome> {
        if let Some(face) = action.undo() {
            operation.begin_undo(face.initiator())?;
        }
        self.restore(operation)?;
        self.progress.settled_by = Some(SettledBy::Returned);
        Ok(self.end_without_change(operation))
    }

    /// Another owner answers, so nothing can take the request any more. Its terminal is looked up
    /// and kept, and a ledger that cannot be read is noted: the operation ends only where what this
    /// owner uses and the file agree, and as they say, since a start takes the file whatever the
    /// request was answered. Nothing is moved.
    fn settle_later(
        &mut self,
        operation: &mut Operation<'_>,
        action: Action,
        owner: OwnerEpoch,
    ) -> Result<End, Outcome> {
        if self.progress.ledger.is_none()
            && operation.journal().steps[APPLY - 1].state != StepState::Planned
        {
            let found = self.find();
            self.progress.lookup_failed = found
                .as_ref()
                .err()
                .map(|cause| cause.envelope(Detail::Codes));
            if let Ok(Some(proof)) = found {
                self.progress.ledger = Some(proof);
            }
            self.progress.save(operation)?;
        }
        let Some(state) = self.in_use(operation, owner)? else {
            return self.end_superseded(operation);
        };
        if state == State::Applied {
            return self.end_in_effect(operation, action, SettledBy::InUse);
        }
        if let Some(face) = action.undo() {
            operation.begin_undo(face.initiator())?;
        }
        if operation.journal().steps[SWAP - 1].state != StepState::Undone {
            operation.undone(SWAP, Some(config_swap::put_back_record(false)))?;
            operation.host().after_undone(operation.id(), SWAP)?;
        }
        self.progress.settled_by = Some(SettledBy::InUse);
        Ok(self.end_without_change(operation))
    }

    fn run(&mut self, operation: &mut Operation<'_>, action: Action) -> Result<End, Outcome> {
        let kind = self.intent.kind();
        let unconfirmed = || kind.unconfirmed();
        if matches!(action, Action::Submit) {
            self.submit(operation)?;
        }
        if self.session.is_none() {
            return self.settle_stopped(operation, action);
        }
        if let Some(owner) = self.later {
            return self.settle_later(operation, action, owner);
        }
        match operation.journal().steps[APPLY - 1].state {
            StepState::Planned => {
                // The request belonged to the lost connection. Even if the swap finished,
                // only return the file; never manufacture a second request.
                if self.progress.receipt.is_some() || self.progress.ledger.is_some() {
                    return Err(unconfirmed());
                }
                if self.overtaken(operation) {
                    return self.end_superseded(operation);
                }
                if let Some(face) = action.undo() {
                    operation.begin_undo(face.initiator())?;
                }
                self.restore(operation)?;
                return Ok(if operation.journal().undo.is_some() {
                    End::Undone
                } else {
                    End::NotSubmitted
                });
            }
            StepState::Started if operation.journal().undo.is_none() => {}
            _ => return Err(unconfirmed()),
        }
        self.prove(operation)?;
        if self.overtaken(operation) {
            return self.end_superseded(operation);
        }
        let proof = self.progress.ledger.as_ref().ok_or_else(unconfirmed)?;
        if let Some(rejection) = &proof.rejected {
            let original = self
                .progress
                .receipt
                .as_ref()
                .and_then(|receipt| receipt.rejected.as_ref())
                .unwrap_or(rejection)
                .clone()
                .into_outcome();
            self.restore(operation)?;
            return Ok(End::Rejected(original));
        }
        if self.progress.returning || operation.journal().steps[SWAP - 1].state != StepState::Done {
            return Err(unconfirmed());
        }
        self.check_backup()?;
        kind.require_file(Path::new(&self.swap.part), None)?;
        self.check(operation, State::Applied)?;
        self.progress.verified = true;
        Ok(End::Applied)
    }

    fn settled(&self, operation: &Operation<'_>) -> Result<State, Outcome> {
        let kind = self.intent.kind();
        let unconfirmed = || kind.unconfirmed();
        let log = operation.journal();
        let swap = log.steps[SWAP - 1].state;
        let result: OutcomeEnvelope =
            serde_json::from_value(log.result.clone().ok_or_else(unconfirmed)?)
                .map_err(|_| unconfirmed())?;
        // Another change stands since: nothing of this one is left to compare.
        if log.steps[APPLY - 1].state == StepState::Done
            && self.progress.settled_by == Some(SettledBy::Superseded)
        {
            return Ok(State::Original);
        }
        if log.steps[APPLY - 1].state != StepState::Done
            || result.outcome().is(ActingctlCode::InstallCommandDone)
                != (self.progress.verified || log.undo.is_some())
        {
            return Err(unconfirmed());
        }
        // Once its own owner is gone the end recorded stands: what is left is whether the file,
        // and what a later owner uses, still are what it ended with.
        let ended = if self.progress.verified {
            State::Applied
        } else {
            State::Original
        };
        if self.session.is_none() {
            self.check(operation, ended)?;
            return Ok(ended);
        }
        if let Some(owner) = self.later {
            if self.in_use(operation, owner)? != Some(ended) {
                return Err(kind.changed());
            }
            return Ok(ended);
        }
        let proof = self.progress.ledger.as_ref();
        if self.progress.not_submitted {
            if self.progress.receipt.is_some() || proof.is_some() || self.progress.verified {
                return Err(unconfirmed());
            }
        } else if proof.is_none()
            || log.undo.is_some()
            || self.lookup()?.rejected.is_some() == self.progress.verified
        {
            return Err(unconfirmed());
        }
        let state = if self.progress.verified {
            if swap != StepState::Done || self.progress.returning {
                return Err(unconfirmed());
            }
            self.check_backup()?;
            kind.require_file(Path::new(&self.swap.part), None)?;
            State::Applied
        } else {
            if swap != StepState::Undone {
                return Err(unconfirmed());
            }
            kind.require_file(Path::new(&self.swap.part), Some(&self.swap.sha256))?;
            State::Original
        };
        self.check(operation, state)?;
        Ok(state)
    }
}

fn transact(
    mut operation: Operation<'_>,
    intent: &Intent,
    loaded: &Loaded,
    writer: &BindingWriter,
    session: Option<&mut dyn BindingSession>,
    later: Option<OwnerEpoch>,
    action: Action,
) -> Result<Answer, Outcome> {
    let kind = intent.kind();
    let progress = Progress::load(&operation, kind)?;
    let mut work = Transaction {
        intent,
        loaded,
        writer,
        session,
        later,
        swap: intent.swap(&writer.live(), operation.ms()),
        progress,
    };
    let id = operation.id().to_owned();
    let answer = |outcome: Outcome, applied: bool, progress: &Progress| {
        let mut answer = intent.answer(&id, outcome);
        // Another change's file may hold this one as well: neither yes nor no is said of it.
        let judged = progress.settled_by != Some(SettledBy::Superseded);
        for member in ["changed", "applied"] {
            answer
                .members
                .insert(member.to_owned(), json!(judged.then_some(applied)));
        }
        if let Some(settled_by) = progress.settled_by {
            answer
                .members
                .insert(SettledBy::MEMBER.to_owned(), json!(settled_by));
        }
        let note = match progress.settled_by {
            Some(SettledBy::Returned) => Some(RETURNED_NOTE),
            Some(SettledBy::LaterStart) => Some(SettledBy::LATER_START_NOTE),
            Some(SettledBy::Superseded) => Some(SettledBy::SUPERSEDED_NOTE),
            Some(SettledBy::InUse) if !applied => Some(NOT_IN_USE_NOTE),
            _ => None,
        };
        if let Some(note) = note {
            answer.members.insert("note".to_owned(), json!(note));
        }
        if let Some(failed) = &progress.lookup_failed {
            answer
                .members
                .insert(SettledBy::LOOKUP_FAILED.to_owned(), json!(failed));
        }
        answer
    };
    if operation.ended() {
        // A stop after recording the result but before retiring current.json. The
        // historical result cannot assert that a different owner uses the binding.
        let state = match work.settled(&operation) {
            Ok(state) => state,
            Err(cause) => return Ok(work.progress.interrupted(&operation, intent, cause)),
        };
        let outcome = operation.retire_ended()?;
        return Ok(answer(outcome, state == State::Applied, &work.progress));
    }
    // Only while the owner the request went to answers can an undo cross a request on its way.
    let original = work.session.is_some() && work.later.is_none();
    if work.progress.verified
        || work.progress.not_submitted
        || (original
            && action.undo().is_some()
            && operation.journal().steps[APPLY - 1].state != StepState::Planned)
    {
        return Ok(work
            .progress
            .interrupted(&operation, intent, kind.unconfirmed()));
    }
    let end = match work.run(&mut operation, action) {
        Ok(end) => end,
        Err(cause) => {
            let mut answer = work.progress.pending(&mut operation, intent, cause);
            if original
                && matches!(action, Action::Resume)
                && owes_only_its_end(&operation.paths().root, &id)
            {
                SettledBy::restart_first(&mut answer.members, &id);
            }
            return Ok(answer);
        }
    };
    let applied = matches!(end, End::Applied);
    let undo = matches!(end, End::Undone);
    let mut outcome = match end {
        End::Applied => super::done(kind.command)
            .installation_changed(true)
            .install_operation_id(id.clone()),
        End::Rejected(cause) => kind
            .refused(InstallRefusal::ConfigRefusedByTarget)
            .install_operation_id(id.clone())
            .joined(CauseRelation::CausedBy, cause),
        End::NotSubmitted => kind
            .refused(InstallRefusal::BindingNotSubmitted)
            .install_operation_id(id.clone()),
        End::Returned => kind
            .refused(InstallRefusal::RuntimeNotRunning)
            .path(&loaded.state_root)
            .install_operation_id(id.clone()),
        End::NotInUse => kind
            .refused(InstallRefusal::PostCheckFailed)
            .install_operation_id(id.clone()),
        End::Superseded => kind
            .refused(InstallRefusal::BindingsChanged)
            .path(writer.live())
            .install_operation_id(id.clone()),
        End::Undone => super::done(InstallLocation::Undo)
            .installation_changed(true)
            .install_operation_id(id.clone()),
    };
    if !applied
        && !undo
        && let Some(first) = &work.progress.first_error
    {
        outcome = outcome.joined(CauseRelation::Related, first.clone().into_outcome());
    }
    work.progress.not_submitted = operation.journal().steps[APPLY - 1].state == StepState::Planned;
    let evidence = serde_json::to_value(&work.progress)
        .map_err(|error| operation.interrupted(files::json_failure(&error)))?;
    operation.close_with_end(APPLY, evidence);
    let finished = if undo {
        operation.finish_undo(&outcome)
    } else {
        operation.finish(&outcome)
    };
    if let Err(error) = finished {
        let error = match work.progress.first_error {
            Some(first) => error.joined(CauseRelation::Related, first.into_outcome()),
            None => error,
        };
        return Ok(intent.interrupted(&id, error));
    }
    Ok(answer(outcome, applied, &work.progress))
}
